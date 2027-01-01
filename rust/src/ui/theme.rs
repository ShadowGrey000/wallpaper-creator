//! Color themes, fonts and the small widgets shared by every screen.
use super::*;
use egui::{CornerRadius, Stroke, TextStyle};
use std::sync::atomic::AtomicUsize;

pub(super) struct Palette {
    pub name: &'static str,
    pub dark: bool,
    pub background: Color32,
    pub surface: Color32,
    pub raised: Color32,
    pub hover: Color32,
    pub edge: Color32,
    pub ink: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub danger: Color32,
    pub warning: Color32,
}

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub(super) const THEMES: [Palette; 5] = [
    Palette {
        name: "Midnight",
        dark: true,
        background: hex(0x0C1119),
        surface: hex(0x141B26),
        raised: hex(0x202A39),
        hover: hex(0x2C394C),
        edge: hex(0x283447),
        ink: hex(0xE9EFF8),
        muted: hex(0x9AAABF),
        accent: hex(0x67E2CB),
        on_accent: hex(0x08201C),
        danger: hex(0xFF8A8A),
        warning: hex(0xF5C65C),
    },
    Palette {
        name: "Resonant",
        dark: true,
        background: hex(0x0F0C0D),
        surface: hex(0x1A1516),
        raised: hex(0x2B2325),
        hover: hex(0x3A2F32),
        edge: hex(0x352A2D),
        ink: hex(0xF6EFEF),
        muted: hex(0xB5A5A7),
        accent: hex(0xFF5D55),
        on_accent: hex(0x260504),
        danger: hex(0xFFA08F),
        warning: hex(0xF2C46B),
    },
    Palette {
        name: "Aurora",
        dark: true,
        background: hex(0x0E0F1D),
        surface: hex(0x171930),
        raised: hex(0x252845),
        hover: hex(0x323659),
        edge: hex(0x2C3050),
        ink: hex(0xEEEFFB),
        muted: hex(0xA6A9CC),
        accent: hex(0xAE9BFF),
        on_accent: hex(0x130C36),
        danger: hex(0xFF8FA3),
        warning: hex(0xF3CB72),
    },
    Palette {
        name: "Graphite",
        dark: true,
        background: hex(0x111213),
        surface: hex(0x1A1B1D),
        raised: hex(0x292B2E),
        hover: hex(0x37393D),
        edge: hex(0x323438),
        ink: hex(0xF0F1F2),
        muted: hex(0xA9ACB1),
        accent: hex(0x7CB8FF),
        on_accent: hex(0x061B33),
        danger: hex(0xFF8F86),
        warning: hex(0xEFC468),
    },
    Palette {
        name: "Daylight",
        dark: false,
        background: hex(0xEFF2F6),
        surface: hex(0xFFFFFF),
        raised: hex(0xE4E9F0),
        hover: hex(0xD5DDE8),
        edge: hex(0xCCD5E1),
        ink: hex(0x18212E),
        muted: hex(0x536176),
        accent: hex(0x0B7A69),
        on_accent: hex(0xFFFFFF),
        danger: hex(0xB42318),
        warning: hex(0x8A5A00),
    },
];

static CURRENT: AtomicUsize = AtomicUsize::new(0);

pub(super) fn pal() -> &'static Palette {
    &THEMES[CURRENT.load(Ordering::Relaxed)]
}

/// Tint used behind selected rows and buttons. Solid, so text keeps its contrast.
pub(super) fn selected_fill() -> Color32 {
    let p = pal();
    p.surface.lerp_to_gamma(p.accent, if p.dark { 0.26 } else { 0.24 })
}

pub(super) fn select(context: &egui::Context, name: &str) {
    if let Some(index) = THEMES.iter().position(|theme| theme.name == name) {
        CURRENT.store(index, Ordering::Relaxed);
    }
    apply(context);
}

fn apply(context: &egui::Context) {
    let p = pal();
    let mut visuals = if p.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.panel_fill = p.background;
    visuals.window_fill = p.surface;
    visuals.window_stroke = Stroke::new(1_f32, p.edge);
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.extreme_bg_color = p.background;
    visuals.faint_bg_color = p.raised;
    visuals.code_bg_color = p.raised;
    visuals.hyperlink_color = p.accent;
    visuals.error_fg_color = p.danger;
    visuals.warn_fg_color = p.warning;
    visuals.selection.bg_fill = selected_fill();
    visuals.selection.stroke = Stroke::new(1_f32, if p.dark { p.ink } else { p.accent });
    visuals.slider_trailing_fill = true;
    let widgets = &mut visuals.widgets;
    for (state, fill, stroke, ink) in [
        (&mut widgets.noninteractive, p.surface, p.edge, p.ink),
        (&mut widgets.inactive, p.raised, p.edge, p.ink),
        (&mut widgets.hovered, p.hover, p.muted, p.ink),
        (&mut widgets.active, p.hover, p.accent, p.ink),
        (&mut widgets.open, p.raised, p.accent, p.ink),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1_f32, stroke);
        state.fg_stroke.color = ink;
        state.corner_radius = CornerRadius::same(6);
        state.expansion = 0.;
    }
    context.set_visuals(visuals);
    context.style_mut(|style| {
        style
            .text_styles
            .insert(TextStyle::Body, egui::FontId::proportional(14.5));
        style
            .text_styles
            .insert(TextStyle::Button, egui::FontId::proportional(14.));
        style
            .text_styles
            .insert(TextStyle::Small, egui::FontId::proportional(12.));
        style
            .text_styles
            .insert(TextStyle::Heading, egui::FontId::new(20., semibold()));
        style.spacing.item_spacing = vec2(9., 8.);
        style.spacing.button_padding = vec2(12., 5.);
        // Rows start at button height, so labels line up with the controls beside them.
        style.spacing.interact_size.y = 30.;
        style.spacing.icon_width = 18.;
        style.spacing.icon_width_inner = 11.;
        style.spacing.combo_width = 120.;
        style.spacing.menu_margin = Margin::same(8);
    });
}

thread_local! {
    static FONTS_READY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The regular face until `setup` has registered the bold one, since egui panics on unknown families.
pub(super) fn semibold() -> FontFamily {
    if FONTS_READY.get() {
        FontFamily::Name("semibold".into())
    } else {
        FontFamily::Proportional
    }
}

/// Windows ships these faces, so the app matches the desktop and has every symbol it draws.
pub(super) fn setup(context: &egui::Context, kit: Option<&Kit>) {
    let mut fonts = FontDefinitions::default();
    let mut families = [
        fonts.families[&FontFamily::Proportional].clone(),
        fonts.families[&FontFamily::Proportional].clone(),
    ];
    let system = std::env::var_os("WINDIR")
        .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
        .join("Fonts");
    let arabic =
        kit.and_then(|kit| kit.asset("fonts/resonant_kit/NotoNaskhArabic-Regular.ttf").ok());
    for (family, file, first) in [
        (0, Some(system.join("segoeui.ttf")), true),
        (1, Some(system.join("seguisb.ttf")), true),
        (0, Some(system.join("seguisym.ttf")), false),
        (1, Some(system.join("seguisym.ttf")), false),
        (0, arabic.clone(), false),
        (1, arabic, false),
    ] {
        let Some(file) = file else { continue };
        let name = file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if !fonts.font_data.contains_key(&name) {
            let Ok(data) = std::fs::read(&file) else {
                continue;
            };
            fonts
                .font_data
                .insert(name.clone(), Arc::new(FontData::from_owned(data)));
        }
        if first {
            families[family].insert(0, name);
        } else {
            families[family].push(name);
        }
    }
    let [regular, bold] = families;
    fonts.families.insert(FontFamily::Proportional, regular);
    fonts.families.insert(FontFamily::Name("semibold".into()), bold);
    context.set_fonts(fonts);
    FONTS_READY.set(true);
    apply(context);
}

pub(super) fn filled(label: &str) -> egui::Button<'_> {
    egui::Button::new(
        RichText::new(t(label))
            .family(semibold())
            .color(pal().on_accent),
    )
    .fill(pal().accent)
    .stroke(Stroke::NONE)
}

pub(super) fn primary(ui: &mut Ui, label: &str) -> bool {
    ui.add(filled(label)).clicked()
}

pub(super) fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(pal().surface)
        .stroke(Stroke::new(1.0_f32, pal().edge))
        .corner_radius(12)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            // Columns justify their contents, which stretches wrapped text.
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), add);
        });
}

pub(super) fn muted(ui: &mut Ui, text: impl Into<String>) {
    let text = paragraph(ui, &text.into());
    ui.label(RichText::new(text).color(pal().muted));
}

pub(super) fn danger(ui: &mut Ui, text: impl Into<String>) {
    let text = paragraph(ui, &text.into());
    ui.label(RichText::new(text).color(pal().danger));
}

pub(super) fn title(ui: &mut Ui, name: &str) {
    ui.label(RichText::new(heading(name)).size(21.0).family(semibold()));
}

pub(super) fn field(text: &mut String) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(text).margin(Margin::symmetric(9, 6))
}

/// A card that starts closed, for tools that are not needed on every visit.
pub(super) fn fold(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(pal().surface)
        .stroke(Stroke::new(1.0_f32, pal().edge))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(14, 5))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            egui::CollapsingHeader::new(RichText::new(t(name)).size(15.).family(semibold()))
                .show_unindented(ui, |ui| {
                    add(ui);
                    ui.add_space(6.);
                });
        });
}

pub(super) fn section(ui: &mut Ui, name: &str) {
    ui.label(RichText::new(heading(name)).size(16.0).family(semibold()));
}

/// Paths from `canonicalize` carry a verbatim prefix that means nothing to people.
pub(super) fn shown(path: &Path) -> String {
    let text = path.display().to_string();
    text.strip_prefix(r"\\?\UNC\").map_or_else(
        || text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned(),
        |share| format!(r"\\{share}"),
    )
}

#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq)]
#[serde(default)]
pub(super) struct Preferences {
    pub theme: String,
    pub zoom: f32,
    pub check_updates: bool,
    /// Show only the most useful wallpaper settings.
    pub simple: bool,
    pub arabic: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: THEMES[0].name.into(),
            zoom: 1.,
            check_updates: false,
            simple: true,
            arabic: false,
        }
    }
}

impl Preferences {
    pub fn load(path: &Path) -> Self {
        let mut prefs: Self = project::read_json(path)
            .ok()
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default();
        prefs.zoom = if prefs.zoom.is_finite() {
            prefs.zoom.clamp(0.7, 2.)
        } else {
            1.
        };
        prefs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: Color32) -> f32 {
        let channel = |value: u8| {
            let value = f32::from(value) / 255.;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
    }

    fn contrast(a: Color32, b: Color32) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn every_theme_keeps_text_readable() {
        for p in &THEMES {
            for (name, text, behind) in [
                ("ink", p.ink, p.surface),
                ("ink on buttons", p.ink, p.hover),
                ("muted", p.muted, p.surface),
                ("muted on background", p.muted, p.background),
                ("accent", p.accent, p.surface),
                ("primary button", p.on_accent, p.accent),
                ("danger", p.danger, p.surface),
                ("warning", p.warning, p.surface),
            ] {
                let ratio = contrast(text, behind);
                assert!(ratio >= 4.5, "{} {name}: {ratio:.2}", p.name);
            }
        }
    }

    #[test]
    fn preferences_survive_bad_files_and_paths_read_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("preferences.json");
        assert!(Preferences::load(&file) == Preferences::default());
        std::fs::write(&file, "{ nope").unwrap();
        assert!(Preferences::load(&file) == Preferences::default());
        std::fs::write(&file, r#"{"theme":"Aurora","zoom":90.0}"#).unwrap();
        let prefs = Preferences::load(&file);
        assert_eq!((prefs.theme.as_str(), prefs.zoom), ("Aurora", 2.));
        assert_eq!(shown(Path::new(r"\\?\C:\Wallpapers")), r"C:\Wallpapers");
        assert_eq!(shown(Path::new(r"\\?\UNC\nas\video")), r"\\nas\video");
        assert_eq!(shown(Path::new(r"D:\Clips")), r"D:\Clips");
    }
}
