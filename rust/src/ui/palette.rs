use super::language::t;
use super::{Settings, paint_value};
use crate::{
    media::{Encode, Source},
    preview::palette::{self, Rgb, Sample},
    project::{self, Values},
};
use anyhow::{Context, Result, ensure};
use eframe::egui::{self, Color32, Rect, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::File,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

const SWATCHES: [&str; 5] = ["Dominant", "Secondary", "Accent", "Highlight", "Shade"];
const TARGET_CONTRAST: f32 = 4.5;
const WHITE: Rgb = [255; 3];
const BLACK: Rgb = [0; 3];

struct Role {
    label: &'static str,
    color: &'static str,
    text: Option<&'static str>,
}

const ROLES: [Role; 8] = [
    Role {
        label: "Clock",
        color: "resonant_clock_color",
        text: Some("clock"),
    },
    Role {
        label: "Date",
        color: "resonant_overlay_color",
        text: Some("date"),
    },
    Role {
        label: "Title",
        color: "resonant_title_color",
        text: Some("title"),
    },
    Role {
        label: "Dust",
        color: "resonant_dust_tint",
        text: None,
    },
    Role {
        label: "Fog",
        color: "resonant_fog_tint",
        text: None,
    },
    Role {
        label: "Fireflies",
        color: "resonant_fireflies_tint",
        text: None,
    },
    Role {
        label: "Embers",
        color: "resonant_embers_tint",
        text: None,
    },
    Role {
        label: "Music particles",
        color: "resonant_music_particle_color",
        text: None,
    },
];

impl Role {
    fn panel(&self) -> Option<(String, String)> {
        self.text.map(|text| {
            (
                format!("resonant_{text}_palette_panel"),
                format!("resonant_{text}_palette_panel_color"),
            )
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Target {
    enabled: bool,
    locked: bool,
    swatch: usize,
    foreground: Option<Rgb>,
    panel: Option<Rgb>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Palette {
    swatches: [Rgb; 5],
    targets: BTreeMap<String, Target>,
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            swatches: [
                [42, 63, 81],
                [75, 96, 116],
                [57, 214, 230],
                [245, 249, 253],
                [17, 21, 28],
            ],
            targets: ROLES
                .iter()
                .map(|role| {
                    (
                        role.color.into(),
                        Target {
                            enabled: role.text.is_some(),
                            swatch: if role.text.is_some() { 3 } else { 2 },
                            ..Default::default()
                        },
                    )
                })
                .collect(),
        }
    }
}

fn read_library(path: &Path) -> Result<BTreeMap<String, Palette>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(err) => return Err(err.into()),
    };
    serde_json::from_reader(file).context("The palette library could not be read.")
}

fn edit_library(
    path: &Path,
    edit: impl FnOnce(&mut BTreeMap<String, Palette>) -> Result<()>,
) -> Result<()> {
    let mut list = read_library(path)?;
    edit(&mut list)?;
    let temp = tempfile::NamedTempFile::new_in(path.parent().context("Missing palette folder.")?)?;
    serde_json::to_writer_pretty(temp.as_file(), &list)?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

enum LibraryEdit<'a> {
    Save(&'a Palette),
    Rename,
    Duplicate,
    Delete,
}

fn update_library(
    path: &Path,
    selected: &str,
    name: &str,
    action: LibraryEdit<'_>,
) -> Result<Option<Palette>> {
    let mut updated = None;
    edit_library(path, |list| {
        if matches!(action, LibraryEdit::Delete) {
            list.remove(selected)
                .context("The saved palette is gone.")?;
            return Ok(());
        }
        ensure!(!name.trim().is_empty(), "Enter a palette name.");
        ensure!(
            !list.contains_key(name) || matches!(action, LibraryEdit::Save(_)) && selected == name,
            "That name is already in use."
        );
        let entry = match action {
            LibraryEdit::Save(palette) => Some(palette.clone()),
            LibraryEdit::Rename => list.remove(selected),
            LibraryEdit::Duplicate => list.get(selected).cloned(),
            LibraryEdit::Delete => unreachable!(),
        }
        .context("The saved palette is gone.")?;
        list.insert(name.into(), entry.clone());
        updated = Some(entry);
        Ok(())
    })?;
    Ok(updated)
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Style {
    #[default]
    Dominant,
    Complementary,
    Cyberpunk,
    Control,
    Nature,
    Arctic,
    Sunset,
}

impl Style {
    const ALL: [Self; 7] = [
        Self::Dominant,
        Self::Complementary,
        Self::Cyberpunk,
        Self::Control,
        Self::Nature,
        Self::Arctic,
        Self::Sunset,
    ];
    fn name(self) -> &'static str {
        match self {
            Self::Dominant => "Dominant",
            Self::Complementary => "Complementary",
            Self::Cyberpunk => "Cyberpunk",
            Self::Control => "CONTROL",
            Self::Nature => "Nature",
            Self::Arctic => "Arctic",
            Self::Sunset => "Sunset",
        }
    }
    fn colors(self, groups: &[(Rgb, f32); 5]) -> [Rgb; 5] {
        let base = groups[0].0;
        let secondary = groups[1].0;
        let hsv = egui::ecolor::Hsva::from_srgb(base);
        let accent = |rgb| {
            if egui::ecolor::Hsva::from_srgb(rgb).s < 0.12 || *rgb.iter().max().unwrap() < 45 {
                [57, 214, 230]
            } else {
                rgb
            }
        };
        let complement = egui::ecolor::Hsva {
            h: (hsv.h + 0.5).fract(),
            s: hsv.s,
            v: hsv.v.max(0.65),
            a: 1.0,
        }
        .to_srgb();
        let mix = |rgb: Rgb, target: Rgb, amount: f32| {
            std::array::from_fn(|i| {
                (f32::from(rgb[i]) * (1.0 - amount) + f32::from(target[i]) * amount).round() as u8
            })
        };
        let (second, accent, light, dark) = match self {
            Self::Dominant => (
                secondary,
                accent(
                    groups[2..]
                        .iter()
                        .find(|(rgb, weight)| {
                            *weight > 0.0 && egui::ecolor::Hsva::from_srgb(*rgb).s >= 0.12
                        })
                        .map_or(base, |group| group.0),
                ),
                WHITE,
                BLACK,
            ),
            Self::Complementary => (
                secondary,
                if hsv.s < 0.12 {
                    [57, 214, 230]
                } else {
                    complement
                },
                WHITE,
                BLACK,
            ),
            Self::Cyberpunk => ([44, 60, 110], [255, 54, 181], [115, 246, 255], [21, 14, 43]),
            Self::Control => ([45, 70, 77], [235, 31, 48], [182, 232, 241], [16, 22, 23]),
            Self::Nature => ([62, 103, 63], [168, 218, 91], [234, 241, 203], [24, 43, 31]),
            Self::Arctic => (
                [53, 108, 155],
                [80, 219, 251],
                [235, 252, 255],
                [14, 35, 65],
            ),
            Self::Sunset => (
                [126, 62, 100],
                [255, 112, 62],
                [255, 220, 159],
                [48, 25, 50],
            ),
        };
        let highlight = if self == Self::Dominant && groups[3].1 > 0.0 {
            groups[3].0
        } else {
            mix(base, light, 0.88)
        };
        let shade = if self == Self::Dominant && groups[4].1 > 0.0 {
            groups[4].0
        } else {
            mix(base, dark, 0.88)
        };
        [base, second, accent, highlight, shade]
    }
}

fn rgb_value(rgb: Rgb) -> Value {
    let [r, g, b] = rgb.map(|channel| f32::from(channel) / 255.0);
    json!(format!("{r:.5} {g:.5} {b:.5}"))
}

fn saved_color(value: Option<&Value>) -> Rgb {
    value.and_then(project::parse_color).map_or(WHITE, |rgb| {
        rgb.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8)
    })
}

fn resolution(draft: &Palette, specs: &Values) -> Values {
    let mut changes = Values::new();
    for role in &ROLES {
        let Some(target) = draft.targets.get(role.color) else {
            continue;
        };
        if !specs.contains_key(role.color) || !target.enabled || target.locked {
            continue;
        }
        let color = target
            .foreground
            .or_else(|| draft.swatches.get(target.swatch).copied());
        if let Some(color) = color {
            changes.insert(role.color.into(), rgb_value(color));
            if let Some((enabled, color)) = role.panel()
                && specs.contains_key(&enabled)
                && specs.contains_key(&color)
            {
                changes.insert(enabled, json!(target.panel.is_some()));
                if let Some(panel) = target.panel {
                    changes.insert(color, rgb_value(panel));
                }
            }
        }
    }
    changes
}

type Undo = Vec<(String, Option<Value>, Value)>;

fn apply(values: &mut Values, changes: Values) -> Undo {
    changes
        .into_iter()
        .filter_map(|(key, value)| {
            if values.get(&key) == Some(&value) {
                return None;
            }
            let previous = values.insert(key.clone(), value.clone());
            Some((key, previous, value))
        })
        .collect()
}

fn undo(values: &mut Values, command: Undo) {
    for (key, previous, applied) in command {
        if values.get(&key) == Some(&applied) {
            if let Some(previous) = previous {
                values.insert(key, previous);
            } else {
                values.remove(&key);
            }
        }
    }
}

fn linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(rgb: Rgb) -> f32 {
    let [r, g, b] = rgb.map(linear);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn interpolate(below: f32, above: f32, opacity: f32) -> f32 {
    below + (above - below) * opacity
}

fn contrast(foreground: Rgb, panel: Option<Rgb>, opacity: f32, background: &[f32]) -> f32 {
    let fg = luminance(foreground);
    let panel = panel.map(luminance);
    background
        .iter()
        .copied()
        .map(|bg| {
            let behind = panel.map_or(bg, |panel| interpolate(bg, panel, opacity));
            let text = interpolate(behind, fg, opacity);
            (text.max(behind) + 0.05) / (text.min(behind) + 0.05)
        })
        .fold(21.0, f32::min)
}

fn recommend(
    colors: &[Rgb; 5],
    background: &[f32],
    opacity: f32,
    allow_panel: bool,
) -> (Rgb, Option<Rgb>) {
    let mut options = colors
        .iter()
        .copied()
        .chain([WHITE, BLACK])
        .map(|rgb| (contrast(rgb, None, opacity, background), rgb, None))
        .collect::<Vec<_>>();
    if allow_panel && options.iter().all(|(score, _, _)| *score < TARGET_CONTRAST) {
        for (rgb, panel) in [(WHITE, BLACK), (BLACK, WHITE)] {
            options.push((
                contrast(rgb, Some(panel), opacity, background),
                rgb,
                Some(panel),
            ));
        }
    }
    let (_, rgb, panel) = options
        .into_iter()
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap();
    (rgb, panel)
}

fn number(values: &Values, key: &str, fallback: f32) -> f32 {
    values
        .get(key)
        .and_then(Value::as_f64)
        .map_or(fallback, |v| v as f32)
}

// Mirror the kit's centered/anchored overlay layout at the output aspect.
// Text extents are estimated because live quotes, fonts and the user's screen can differ.
fn regions(values: &Values, [w, h]: [f32; 2]) -> [Rect; 3] {
    let kinds = ["title", "clock", "date"];
    let sizes = kinds.map(|kind| {
        let height = 5.5
            * number(
                values,
                &format!("resonant_{kind}_size"),
                match kind {
                    "title" => 12.0,
                    "clock" => 26.0,
                    _ => 9.0,
                },
            );
        let (chars, lines) = match kind {
            "title" => {
                let text = values
                    .get("resonant_title_text")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                (
                    text.lines()
                        .map(|line| line.chars().count())
                        .max()
                        .unwrap_or(20)
                        .max(5),
                    text.lines().count().max(1),
                )
            }
            "clock" => (11, 1),
            _ => (20, 1),
        };
        let max_width = if kind == "title" {
            w * number(values, "resonant_title_width", 75.0) / 100.0
        } else {
            w
        };
        let width = (height * 0.52 * chars as f32).clamp(1.0, max_width.max(1.0));
        vec2(
            width,
            (height * lines as f32).clamp(1.0, (h * 0.88).max(1.0)),
        )
    });
    let anchors = kinds.map(|kind| {
        values
            .get(&format!("resonant_{kind}_position"))
            .and_then(Value::as_str)
            .unwrap_or("bottomright")
    });
    let enabled = kinds.map(|kind| {
        values
            .get(&format!("resonant_show_{kind}"))
            .and_then(Value::as_bool)
            == Some(true)
    });
    std::array::from_fn(|i| {
        let anchor = anchors[i];
        let kind = kinds[i];
        let margin = (w * 0.12).min(88.0);
        let mut size = sizes[i];
        let left = anchor.contains("left");
        let right = anchor.contains("right");
        let x = if left {
            margin
        } else if right {
            w - margin
        } else {
            w / 2.0
        };
        let x = (x + number(values, &format!("resonant_{kind}_offset_x"), 0.0))
            .clamp(margin, w - margin);
        let room = if left {
            w - margin / 2.0 - x
        } else if right {
            x - margin / 2.0
        } else {
            2.0 * (x - margin / 2.0).min(w - margin / 2.0 - x)
        };
        size *= (room.max(1.0) / size.x).min(1.0);
        let top = anchor.contains("top");
        let bottom = anchor.contains("bottom");
        let mut y = if top {
            88.0
        } else if bottom {
            h - 270.0
        } else {
            h / 2.0 - 82.0
        };
        let rows: Vec<_> = (0..3)
            .filter(|&j| enabled[j] && anchors[j] == anchor)
            .collect();
        if values
            .get("resonant_stack_overlays")
            .and_then(Value::as_bool)
            == Some(true)
            && rows.len() > 1
            && enabled[i]
        {
            let gap = number(values, "resonant_overlay_gap", 12.0);
            let total =
                rows.iter().map(|&j| sizes[j].y).sum::<f32>() + gap * (rows.len() - 1) as f32;
            let scale = (h * 0.86 / total).min(1.0);
            let before = rows
                .iter()
                .take_while(|&&j| j != i)
                .map(|&j| sizes[j].y + gap)
                .sum::<f32>();
            let inset = (h * 0.07).min(70.0);
            let edge = if top {
                inset
            } else if bottom {
                h - inset - total * scale
            } else {
                (h - total * scale) / 2.0
            };
            y = edge + (before + size.y / 2.0) * scale;
            size *= scale;
        }
        let inset = (h * 0.05).min(36.0) + size.y / 2.0;
        let y =
            (y + number(values, &format!("resonant_{kind}_offset_y"), 0.0)).clamp(inset, h - inset);
        let x = if left {
            x + size.x / 2.0
        } else if right {
            x - size.x / 2.0
        } else {
            x
        };
        Rect::from_center_size(pos2(x / w, y / h), vec2(size.x / w, size.y / h))
    })
}

fn backgrounds(sample: &Sample, region: Rect) -> Vec<f32> {
    let mut result = Vec::new();
    for frame in &sample.frames {
        let bounds = |low: f32, high: f32, n: u32| {
            let lo = ((low * n as f32).floor() as u32).min(n - 1);
            let hi = ((high * n as f32).ceil() as u32).clamp(lo + 1, n);
            lo..hi
        };
        let xs = bounds(region.left(), region.right(), frame.width());
        for y in bounds(region.top(), region.bottom(), frame.height()) {
            for x in xs.clone() {
                result.push(luminance(frame.get_pixel(x, y).0));
            }
        }
    }
    result
}

struct Job {
    cancel: Arc<AtomicBool>,
    receiver: mpsc::Receiver<Result<Sample>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub(super) struct Input {
    pub path: PathBuf,
    pub options: Encode,
    pub source: Option<Source>,
}

pub(super) struct Tool {
    input: Option<Input>,
    time: f64,
    whole: bool,
    style: Style,
    name: String,
    selected: String,
    draft: Palette,
    job: Option<Job>,
    sample: Option<Sample>,
    preview_index: usize,
    preview: Option<egui::TextureHandle>,
    status: Option<Result<String>>,
    undo: Vec<Undo>,
}

impl Tool {
    pub fn new(input: Option<Input>) -> Self {
        let time = input
            .as_ref()
            .and_then(|input| input.options.thumbnail)
            .unwrap_or_default();
        Self {
            input,
            time,
            whole: true,
            style: Style::default(),
            name: String::new(),
            selected: String::new(),
            draft: Palette::default(),
            job: None,
            sample: None,
            preview_index: 0,
            preview: None,
            status: None,
            undo: Vec::new(),
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        let Some(input) = &self.input else { return };
        let (path, options, source) = (
            input.path.clone(),
            input.options.clone(),
            input.source.clone(),
        );
        let time = (!self.whole).then_some(self.time);
        let (sender, receiver) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = sender.send(palette::sample(&path, &options, source, time, &stop));
            ctx.request_repaint();
        });
        self.job = Some(Job { cancel, receiver });
        self.status = None;
    }

    fn poll(&mut self) {
        let Some(job) = &self.job else { return };
        let result = match job.receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(anyhow::anyhow!("Sampling stopped.")),
        };
        let cancelled = job.cancel.load(Ordering::Relaxed);
        self.job = None;
        if cancelled {
            self.status = Some(Ok("Sampling cancelled.".into()));
            return;
        }
        self.status = Some(result.map(|sample| {
            let message = format!("Sampled {} frame(s).", sample.frames.len());
            self.draft.swatches = self.style.colors(&sample.groups);
            self.preview_index = 0;
            self.preview = None;
            self.sample = Some(sample);
            message
        }));
    }

    fn library(&mut self, ui: &mut Ui, path: &Path) {
        let list = match read_library(path) {
            Ok(list) => list,
            Err(err) => {
                ui.colored_label(ui.visuals().error_fg_color, format!("{err:#}"));
                return;
            }
        };
        ui.horizontal_wrapped(|ui| {
            let prior = self.selected.clone();
            egui::ComboBox::from_id_salt("palette-library")
                .selected_text(if self.selected.is_empty() {
                    "Saved palettes"
                } else {
                    &self.selected
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut self.selected,
                        String::new(),
                        t("Choose a saved palette"),
                    );
                    for name in list.keys() {
                        ui.selectable_value(&mut self.selected, name.clone(), name);
                    }
                });
            if (prior != self.selected || ui.button(t("Load")).clicked())
                && let Some(palette) = list.get(&self.selected)
            {
                self.draft = palette.clone();
                self.name = self.selected.clone();
            }
            ui.add(
                super::theme::field(&mut self.name)
                    .hint_text(t("Palette name"))
                    .desired_width(140.0)
                    .char_limit(80),
            );
            let name = self.name.trim().to_owned();
            let selected = list.contains_key(&self.selected);
            let unused = !name.is_empty() && !list.contains_key(&name);
            let save = ui
                .add_enabled(
                    unused || (selected && name == self.selected),
                    egui::Button::new(t("Save palette")),
                )
                .clicked();
            let rename = ui
                .add_enabled(selected && unused, egui::Button::new(t("Rename")))
                .clicked();
            let duplicate = ui
                .add_enabled(selected && unused, egui::Button::new(t("Duplicate")))
                .clicked();
            let delete = ui
                .add_enabled(selected, egui::Button::new(t("Delete")))
                .clicked();
            if save || rename || duplicate || delete {
                let action = if save {
                    LibraryEdit::Save(&self.draft)
                } else if delete {
                    LibraryEdit::Delete
                } else if rename {
                    LibraryEdit::Rename
                } else {
                    LibraryEdit::Duplicate
                };
                self.status = Some(update_library(path, &self.selected, &name, action).map(
                    |entry| {
                        self.selected = if delete { String::new() } else { name };
                        self.name = self.selected.clone();
                        if let Some(entry) = entry {
                            self.draft = entry;
                        }
                        if delete {
                            "Palette deleted."
                        } else {
                            "Palette saved."
                        }
                        .into()
                    },
                ));
            }
        });
    }

    fn show(&mut self, ui: &mut Ui, path: &Path, values: &mut Values, specs: &Values) {
        self.poll();
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.whole, true, t("Whole trim"));
            ui.selectable_value(&mut self.whole, false, t("Current frame"));
            if !self.whole {
                ui.add(
                    egui::DragValue::new(&mut self.time)
                        .speed(0.05)
                        .max_decimals(3)
                        .range(0.0..=f64::MAX)
                        .suffix(" s into trim"),
                );
            }
            if let Some(job) = &self.job {
                ui.spinner();
                if job.cancel.load(Ordering::Relaxed) {
                    ui.weak(t("Cancelling sampling…"));
                } else if ui.button(t("Cancel sampling")).clicked() {
                    job.cancel.store(true, Ordering::Relaxed);
                }
            } else if ui
                .add_enabled(self.input.is_some(), egui::Button::new(t("Sample video")))
                .clicked()
            {
                self.start(ui.ctx());
            }
            let prior = self.style;
            egui::ComboBox::from_id_salt("harmony")
                .selected_text(self.style.name())
                .show_ui(ui, |ui| {
                    for style in Style::ALL {
                        ui.selectable_value(&mut self.style, style, style.name());
                    }
                });
            if self.style != prior
                && let Some(sample) = &self.sample
            {
                self.draft.swatches = self.style.colors(&sample.groups);
            }
        });
        if self.input.is_none() {
            ui.weak(t("Open a video or a wallpaper with its source MP4 to sample colors."));
        }
        ui.horizontal_wrapped(|ui| {
            for (i, label) in SWATCHES.iter().enumerate() {
                ui.push_id(i, |ui| {
                    ui.vertical(|ui| {
                        ui.label(*label);
                        let mut value = rgb_value(self.draft.swatches[i]);
                        let original = value.clone();
                        paint_value(ui, &json!({"type": "color"}), &mut value);
                        if value != original {
                            self.draft.swatches[i] = saved_color(Some(&value));
                        }
                    });
                });
            }
        });
        self.library(ui, path);
        if let Some(sample) = &self.sample {
            sample_preview(
                ui,
                sample,
                values,
                &mut self.preview_index,
                &mut self.preview,
            );
        }
        let bounds = self
            .sample
            .as_ref()
            .map(|sample| regions(values, sample.size));
        for (i, role) in ROLES
            .iter()
            .enumerate()
            .filter(|(_, role)| specs.contains_key(role.color))
        {
            let target = self
                .draft
                .targets
                .entry(role.color.into())
                .or_insert_with(|| Target {
                    swatch: if role.text.is_some() { 3 } else { 2 },
                    ..Default::default()
                });
            ui.push_id(role.color, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut target.enabled, role.label);
                    ui.checkbox(&mut target.locked, t("Lock"));
                    ui.add_enabled_ui(target.enabled && !target.locked, |ui| {
                        let selected = if target.foreground.is_some() {
                            "Readable text"
                        } else {
                            SWATCHES
                                .get(target.swatch)
                                .copied()
                                .unwrap_or("Choose swatch")
                        };
                        egui::ComboBox::from_id_salt("swatch")
                            .selected_text(selected)
                            .show_ui(ui, |ui| {
                                for (i, swatch) in SWATCHES.iter().enumerate() {
                                    if ui
                                        .selectable_label(
                                            target.foreground.is_none() && target.swatch == i,
                                            *swatch,
                                        )
                                        .clicked()
                                    {
                                        target.swatch = i;
                                        target.foreground = None;
                                        target.panel = None;
                                    }
                                }
                            });
                    });
                    if let (Some(kind), Some(sample), Some(bounds)) =
                        (role.text, &self.sample, bounds)
                    {
                        let bounds = bounds[[1, 2, 0][i]];
                        let bg = backgrounds(sample, bounds);
                        let opacity = number(values, &format!("resonant_{kind}_opacity"), 1.0)
                            .clamp(0.0, 1.0);
                        let panel_keys = role.panel().unwrap();
                        let panel_supported =
                            specs.contains_key(&panel_keys.0) && specs.contains_key(&panel_keys.1);
                        let current = saved_color(
                            values
                                .get(role.color)
                                .or_else(|| specs.get(role.color).and_then(|s| s.get("value"))),
                        );
                        let current_panel = (values.get(&panel_keys.0).and_then(Value::as_bool)
                            == Some(true))
                        .then(|| saved_color(values.get(&panel_keys.1)));
                        let changing = target.enabled && !target.locked;
                        let proposed = if changing {
                            target
                                .foreground
                                .or_else(|| self.draft.swatches.get(target.swatch).copied())
                                .unwrap_or(current)
                        } else {
                            current
                        };
                        let panel = if changing && panel_supported {
                            target.panel
                        } else {
                            current_panel
                        };
                        let current_score = contrast(current, current_panel, opacity, &bg);
                        let proposed_score = contrast(proposed, panel, opacity, &bg);
                        let label = format!(
                            "{current_score:.2}:1 current · {proposed_score:.2}:1 proposed"
                        );
                        if current_score.min(proposed_score) < TARGET_CONTRAST {
                            ui.colored_label(
                                ui.visuals().warn_fg_color,
                                format!("Low contrast · {label}"),
                            );
                        } else {
                            ui.label(label);
                        }
                        ui.add_enabled_ui(changing, |ui| {
                            if ui.button(t("Choose readable text")).clicked() {
                                let (fg, _) = recommend(&self.draft.swatches, &bg, opacity, false);
                                target.foreground = Some(fg);
                                target.panel = None;
                            }
                            if panel_supported && ui.button(t("Use panel if needed")).clicked() {
                                let (fg, panel) =
                                    recommend(&self.draft.swatches, &bg, opacity, true);
                                target.foreground = Some(fg);
                                target.panel = panel;
                            }
                        });
                    }
                    if let Some(fg) = target.foreground {
                        ui.colored_label(Color32::from_rgb(fg[0], fg[1], fg[2]), hex(fg));
                    }
                    if let Some(panel) = target.panel {
                        ui.label(format!("Panel {}", hex(panel)));
                    }
                });
            });
        }
        ui.horizontal_wrapped(|ui| {
            let changes = resolution(&self.draft, specs);
            if ui
                .add_enabled(
                    changes
                        .iter()
                        .any(|(key, value)| values.get(key) != Some(value)),
                    egui::Button::new(t("Apply palette")),
                )
                .clicked()
            {
                self.undo.push(apply(values, changes));
                self.status = Some(Ok("Palette applied to wallpaper settings.".into()));
            }
            if ui
                .add_enabled(!self.undo.is_empty(), egui::Button::new(t("Undo palette")))
                .clicked()
                && let Some(command) = self.undo.pop()
            {
                undo(values, command);
                self.status = Some(Ok("Palette changes undone.".into()));
            }
        });
        if let Some(status) = &self.status {
            match status {
                Ok(message) => {
                    ui.label(message);
                }
                Err(error) => {
                    ui.colored_label(ui.visuals().error_fg_color, format!("{error:#}"));
                }
            }
        }
    }
}

fn hex([r, g, b]: Rgb) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn sample_preview(
    ui: &mut Ui,
    sample: &Sample,
    values: &Values,
    index: &mut usize,
    texture: &mut Option<egui::TextureHandle>,
) {
    if sample.frames.len() > 1
        && ui
            .add(
                egui::Slider::new(index, 0..=sample.frames.len() - 1)
                    .custom_formatter(|v, _| (v as usize + 1).to_string())
                    .text("Sample frame"),
            )
            .changed()
    {
        *texture = None;
    }
    ui.horizontal_wrapped(|ui| {
        for &(rgb, weight) in &sample.groups {
            if weight > 0.0 {
                ui.label(
                    egui::RichText::new(format!("{} {:.0}%", hex(rgb), weight * 100.0)).monospace(),
                );
            }
        }
    });
    let texture = texture.get_or_insert_with(|| {
        let frame = &sample.frames[*index];
        ui.ctx().load_texture(
            "palette sample",
            egui::ColorImage::from_rgb(
                [frame.width() as usize, frame.height() as usize],
                frame.as_raw(),
            ),
            egui::TextureOptions::LINEAR,
        )
    });
    let size = texture.size_vec2();
    let fit = (ui.available_width() / size.x).min(160.0 / size.y);
    let image = ui
        .add(egui::Image::new(&*texture).fit_to_exact_size(size * fit))
        .rect;
    for (name, region) in ["Title", "Clock", "Date"]
        .into_iter()
        .zip(regions(values, sample.size))
    {
        let point = |p: egui::Pos2| image.min + vec2(p.x * image.width(), p.y * image.height());
        let rect = Rect::from_min_max(point(region.min), point(region.max)).intersect(image);
        let painter = ui.painter().with_clip_rect(image);
        painter.rect_stroke(
            rect,
            0.0,
            (1.0, Color32::LIGHT_BLUE),
            egui::StrokeKind::Inside,
        );
        painter.text(
            rect.left_top(),
            egui::Align2::LEFT_BOTTOM,
            name,
            egui::FontId::proportional(11.0),
            Color32::LIGHT_BLUE,
        );
    }
    ui.weak(t("Contrast uses the sampled video and estimated text bounds."));
}

pub(super) fn show(ui: &mut Ui, settings: &mut Settings, path: &Path) {
    if ROLES
        .iter()
        .any(|role| settings.specs.contains_key(role.color))
    {
        egui::CollapsingHeader::new(t("Automatic palettes")).show(ui, |ui| {
            settings
                .palette
                .show(ui, path, &mut settings.values, &settings.specs);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        presets,
        project::{BuiltProject, Kit},
    };
    use std::time::{Duration, Instant};

    fn kit() -> Result<Kit> {
        Kit::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1"))
    }

    #[test]
    fn grayscale_styles_and_spatial_contrast() -> Result<()> {
        let scratch = tempfile::tempdir()?;
        let path = palette::tests::clip(scratch.path(), true)?;
        let sample = palette::sample(
            &path,
            &Encode::default(),
            None,
            None,
            &AtomicBool::new(false),
        )?;
        let kit = kit()?;
        let original = project::spec_values(kit.specs());
        for style in Style::ALL {
            let mut draft = Palette {
                swatches: style.colors(&sample.groups),
                ..Default::default()
            };
            let accent = draft.swatches[2];
            assert!(
                accent.iter().max().unwrap() - accent.iter().min().unwrap() > 25,
                "{}",
                style.name()
            );
            assert!(
                draft
                    .swatches
                    .iter()
                    .all(|rgb| u32::from_str_radix(&hex(*rgb)[1..], 16).is_ok())
            );
            draft.targets.get_mut("resonant_dust_tint").unwrap().enabled = true;
            let mut values = original.clone();
            apply(&mut values, resolution(&draft, kit.specs()));
            assert_eq!(values["resonant_dust_tint"], rgb_value(accent));
        }
        let complement = Style::Complementary.colors(&[([255, 0, 0], 1.0); 5])[2];
        assert_eq!(complement, [0, 255, 255]);

        let bg = backgrounds(&sample, regions(&original, sample.size)[1]);
        assert!(bg.iter().any(|&v| v < 0.02) && bg.iter().any(|&v| v > 0.98));
        assert!(contrast(WHITE, None, 1.0, &bg) < 1.1);
        assert!(contrast(BLACK, None, 1.0, &bg) < 1.1);
        assert!((contrast(WHITE, None, 1.0, &[0.0]) - 21.0).abs() < 0.0001);
        let (fg, panel) = recommend(&[WHITE; 5], &bg, 1.0, true);
        assert!(panel.is_some());
        assert!((contrast(fg, panel, 1.0, &bg) - 21.0).abs() < 0.0001);
        assert!(contrast(fg, panel, 0.0, &bg) < TARGET_CONTRAST);

        // A bright patch outside the measured region cannot affect the role's contrast.
        let mut frame = image::RgbImage::from_pixel(100, 100, image::Rgb(WHITE));
        for y in 30..70 {
            for x in 30..70 {
                frame.put_pixel(x, y, image::Rgb(BLACK));
            }
        }
        let spatial = Sample {
            frames: vec![frame],
            groups: sample.groups,
            size: [100.0; 2],
        };
        let center = Rect::from_min_max(pos2(0.35, 0.35), pos2(0.65, 0.65));
        assert!((contrast(WHITE, None, 1.0, &backgrounds(&spatial, center)) - 21.0).abs() < 0.0001);
        Ok(())
    }

    #[test]
    fn cancelled_job_keeps_working_palette() -> Result<()> {
        let scratch = tempfile::tempdir()?;
        let path = palette::tests::clip(scratch.path(), false)?;
        let source = crate::media::probe(&path, &AtomicBool::new(false))?;
        let mut tool = Tool::new(Some(Input {
            path,
            options: Encode::default(),
            source: Some(source),
        }));
        let original = tool.draft.clone();
        tool.start(&egui::Context::default());
        std::thread::sleep(Duration::from_millis(80));
        tool.job
            .as_ref()
            .unwrap()
            .cancel
            .store(true, Ordering::Relaxed);
        let deadline = Instant::now() + Duration::from_secs(8);
        while tool.job.is_some() && Instant::now() < deadline {
            tool.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(tool.job.is_none());
        assert_eq!(tool.draft, original);
        assert!(tool.sample.is_none());
        assert_eq!(tool.status.unwrap()?, "Sampling cancelled.");
        Ok(())
    }

    #[test]
    fn library_project_and_full_kit_round_trip_with_atomic_undo() -> Result<()> {
        let scratch = tempfile::tempdir()?;
        let library = scratch.path().join("palettes.json");
        std::fs::create_dir(scratch.path().join("materials"))?;
        let project_path = project::new_scene(
            scratch.path(),
            "Sample project",
            2560,
            1440,
            "preview.jpg",
            false,
        )?;
        let kit = kit()?;
        project::install_generated(&project_path, &kit, &kit, false)?;
        let project = BuiltProject::open(project_path.clone(), &kit)?;
        let specs = project.specs(&kit)?;
        let manual = json!("0.22 0.33 0.44");
        project::edit(
            &project_path,
            &kit,
            &Values::from_iter([
                ("resonant_clock_color".into(), manual.clone()),
                ("resonant_title_color".into(), json!("0.14 0.24 0.34")),
            ]),
        )?;
        let original = project.settings(&kit)?;
        let mut values = original.clone();

        let mut draft = Palette::default();
        draft
            .targets
            .get_mut("resonant_clock_color")
            .unwrap()
            .locked = true;
        draft
            .targets
            .get_mut("resonant_fireflies_tint")
            .unwrap()
            .enabled = true;
        let title = draft.targets.get_mut("resonant_title_color").unwrap();
        title.foreground = Some(WHITE);
        title.panel = Some(BLACK);
        update_library(&library, "", "Night", LibraryEdit::Save(&draft))?;
        update_library(&library, "Night", "Night Copy", LibraryEdit::Duplicate)?;
        update_library(&library, "Night Copy", "Night Alt", LibraryEdit::Rename)?;
        assert_eq!(read_library(&library)?.get("Night Alt"), Some(&draft));
        assert!(!read_library(&library)?.contains_key("Night Copy"));

        let reloaded = read_library(&library)?.remove("Night").unwrap();
        assert_eq!(reloaded, draft);
        let changes = resolution(&reloaded, &specs);
        assert_eq!(values, original);
        assert!(!changes.contains_key("resonant_clock_color"));
        assert!(!changes.contains_key("resonant_dust_tint"));
        let command = apply(&mut values, changes);
        assert_eq!(values["resonant_clock_color"], manual);
        assert_eq!(values["resonant_title_color"], rgb_value(WHITE));
        assert_eq!(values["resonant_title_palette_panel"], json!(true));
        assert_eq!(
            values["resonant_fireflies_tint"],
            rgb_value(draft.swatches[2])
        );
        project::edit(&project_path, &kit, &values)?;
        let exported = presets::save_new(
            &scratch.path().join("presets"),
            "Palette fixture",
            &values,
            &kit,
        )?;
        update_library(&library, "Night", "", LibraryEdit::Delete)?;
        update_library(&library, "Night Alt", "", LibraryEdit::Delete)?;
        assert!(read_library(&library)?.is_empty());
        assert_eq!(
            BuiltProject::open(project_path.clone(), &kit)?.settings(&kit)?,
            values
        );
        let scene = project::read_json(&scratch.path().join("scene.json"))?;
        let title = scene["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|layer| layer["color"]["user"] == "resonant_title_color")
            .unwrap();
        assert_eq!(title["opaquebackground"]["value"], json!(true));
        assert_eq!(title["backgroundcolor"]["value"], rgb_value(BLACK));
        let reopened_kit = presets::kit(&exported.path)?.unwrap();
        let exported_values = presets::load(&exported.path, reopened_kit.specs())?;
        for key in [
            "resonant_clock_color",
            "resonant_title_color",
            "resonant_title_palette_panel",
            "resonant_fireflies_tint",
        ] {
            assert_eq!(exported_values[key], values[key]);
        }
        undo(&mut values, command);
        assert_eq!(values, original);

        let mut metadata = project::read_json(&project_path)?;
        let legacy_properties = metadata["general"]["properties"].as_object_mut().unwrap();
        legacy_properties.retain(|key, _| !key.contains("_palette_panel"));
        legacy_properties.insert(
            "foreign_setting".into(),
            json!({"type": "bool", "value": true}),
        );
        metadata["workshopid"] = json!("legacy-fixture");
        project::write_json(&project_path, &metadata)?;
        let mut legacy_scene = scene;
        for layer in legacy_scene["objects"].as_array_mut().unwrap() {
            if layer["opaquebackground"]["user"]
                .as_str()
                .is_some_and(|key| key.ends_with("_palette_panel"))
            {
                let object = layer.as_object_mut().unwrap();
                for key in [
                    "opaquebackground",
                    "backgroundcolor",
                    "backgroundbrightness",
                ] {
                    object.remove(key);
                }
            }
        }
        let scene_path = scratch.path().join("scene.json");
        project::write_json(&scene_path, &legacy_scene)?;
        let legacy = BuiltProject::open(project_path.clone(), &kit)?;
        let mut legacy_values = legacy.settings(&kit)?;
        let legacy_specs = legacy.specs(&kit)?;
        let mut legacy_palette = draft.clone();
        legacy_palette
            .targets
            .get_mut("resonant_title_color")
            .unwrap()
            .foreground = Some([31, 60, 120]);
        let changes = resolution(&legacy_palette, &legacy_specs);
        assert!(changes.keys().all(|key| !key.contains("_palette_panel")));
        apply(&mut legacy_values, changes);
        project::edit(&project_path, &kit, &legacy_values)?;
        let reopened = project::read_json(&project_path)?;
        assert_eq!(reopened["workshopid"], json!("legacy-fixture"));
        assert_eq!(
            reopened["general"]["properties"]["foreign_setting"]["value"],
            json!(true)
        );
        assert_eq!(
            reopened["general"]["properties"]["resonant_title_palette_panel"],
            Value::Null
        );
        assert_eq!(
            legacy.settings(&kit)?["resonant_title_color"],
            rgb_value([31, 60, 120])
        );
        assert_eq!(
            project::spec_values(&specs)["resonant_title_palette_panel"],
            json!(false)
        );
        Ok(())
    }
}
