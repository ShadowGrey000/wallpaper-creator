//! The start screen, the navigation bar and the page shown while a job runs.
use super::*;
use crate::preview::LibraryThumbnail;
use egui::{Rect, Sense, Stroke, pos2};
use std::collections::HashMap;

const LOW_MOTION: &str = "low motion";

#[derive(Default)]
pub(super) struct Gallery {
    thumbnails: HashMap<PathBuf, LibraryThumbnail>,
    low_motion: bool,
}

/// Splits names such as "AURORA (Low Motion)" into the look and whether it is the calm version.
fn look(name: &str) -> (&str, bool) {
    let bare = name.trim_end_matches([')', ' ']);
    let calm = bare
        .len()
        .checked_sub(LOW_MOTION.len())
        .and_then(|at| bare.get(at..).map(|tail| (at, tail)))
        .filter(|(_, tail)| tail.eq_ignore_ascii_case(LOW_MOTION));
    calm.map_or((name, false), |(at, _)| {
        (name[..at].trim_end_matches([' ', '·', '-', '(']), true)
    })
}

/// Presets for the gallery: one tile per look, in the version the toggle asks for.
fn looks(presets: &[Preset], low_motion: bool) -> Vec<&Preset> {
    presets
        .iter()
        .filter(|preset| preset.bundled)
        .filter(|preset| {
            let (base, calm) = look(&preset.name);
            calm == low_motion
                || (!calm
                    && !presets
                        .iter()
                        .any(|other| look(&other.name) == (base, true)))
        })
        .collect()
}

fn placeholder(ui: &Ui, rect: Rect, name: &str) {
    let seed = name
        .bytes()
        .fold(7_u32, |hash, byte| hash.wrapping_mul(31).wrapping_add(byte.into()));
    let color = |shift: u32, value| {
        Color32::from(egui::ecolor::Hsva::new(
            ((seed.wrapping_add(shift)) % 360) as f32 / 360.,
            0.55,
            value,
            1.,
        ))
    };
    let mut mesh = egui::Mesh::default();
    for (corner, tint) in [
        (rect.left_top(), color(0, 0.32)),
        (rect.right_top(), color(30, 0.2)),
        (rect.right_bottom(), color(60, 0.42)),
        (rect.left_bottom(), color(10, 0.16)),
    ] {
        mesh.colored_vertex(corner, tint);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(egui::Shape::mesh(mesh));
}

impl Creator {
    pub(super) fn save_prefs(&mut self) {
        if let Some(path) = &self.prefs_path
            && let Err(error) = serde_json::to_value(&self.prefs)
                .map_err(anyhow::Error::from)
                .and_then(|value| project::write_json(path, &value))
        {
            self.fail(error.context("Could not save app preferences"));
        }
    }

    fn appearance_menu(&mut self, ui: &mut Ui) {
        let mut chosen = None;
        ui.menu_button(t("Theme"), |ui| {
            ui.set_min_width(170.);
            for theme in &theme::THEMES {
                let selected = theme.name == pal().name;
                let (rect, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::click());
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        true,
                        selected,
                        theme.name,
                    )
                });
                if selected || response.hovered() {
                    ui.painter().rect_filled(rect, 6, pal().raised);
                }
                for (index, color) in [theme.background, theme.surface, theme.accent]
                    .into_iter()
                    .enumerate()
                {
                    ui.painter().circle(
                        rect.left_center() + vec2(14. + 11. * index as f32, 0.),
                        7.,
                        color,
                        Stroke::new(1_f32, pal().muted),
                    );
                }
                ui.painter().text(
                    rect.left_center() + vec2(56., 0.),
                    egui::Align2::LEFT_CENTER,
                    theme.name,
                    egui::FontId::proportional(14.),
                    pal().ink,
                );
                if response.clicked() {
                    chosen = Some(theme.name);
                    ui.close_menu();
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(t("Zoom"));
                let zoom = ui.ctx().zoom_factor();
                if ui.small_button("−").on_hover_text(tip("Smaller (Ctrl+-)")).clicked() {
                    ui.ctx().set_zoom_factor((zoom - 0.1).max(0.7));
                }
                if ui
                    .small_button(format!("{:.0}%", zoom * 100.))
                    .on_hover_text(tip("Reset (Ctrl+0)"))
                    .clicked()
                {
                    ui.ctx().set_zoom_factor(1.);
                }
                if ui.small_button("+").on_hover_text(tip("Larger (Ctrl++)")).clicked() {
                    ui.ctx().set_zoom_factor((zoom + 0.1).min(2.));
                }
            });
        })
        .response
        .on_hover_text(tip("App theme and zoom"));
        if let Some(name) = chosen {
            theme::select(ui.ctx(), name);
            self.prefs.theme = name.into();
            self.save_prefs();
        }
    }

    /// Main destinations. Hidden on screens with a Back button and unsaved work.
    pub(super) fn navigation_bar(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            self.appearance_menu(ui);
            self.help_menu(ui);
            if self.settings.is_some()
                || self.workshop.is_some()
                || self.project_tools.is_some()
                || self.extras.is_some()
            {
                return;
            }
            ui.add_enabled_ui(self.job.is_none(), |ui| {
                if ui
                    .selectable_label(self.displays.open, t("Displays"))
                    .clicked()
                {
                    self.displays.open = !self.displays.open;
                }
                if ui
                    .selectable_label(self.weather.open, t("Weather"))
                    .on_hover_text(tip("Live local weather on your wallpapers"))
                    .clicked()
                {
                    self.weather.open = !self.weather.open;
                }
                if ui.selectable_label(self.library.open, t("Library")).clicked() && !self.library.open
                {
                    self.batch.open = false;
                    self.open_library(ctx);
                }
                if ui.selectable_label(self.batch.open, t("Batch")).clicked() && !self.batch.open {
                    self.library.open = false;
                    self.open_batch();
                }
                if ui
                    .selectable_label(!self.library.open && !self.batch.open, t("Create"))
                    .clicked()
                {
                    self.library.open = false;
                    self.batch.open = false;
                }
            });
        });
    }

    pub(super) fn job_page(&self, ui: &mut Ui) {
        let Some(job) = &self.job else { return };
        ui.vertical_centered(|ui| {
            ui.set_max_width(520.);
            ui.add_space((ui.available_height() * 0.5 - 120.).max(20.));
            card(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(8.);
                    title(ui, &job.name);
                    ui.add_space(4.);
                    if self.status == job.name {
                        muted(ui, "Starting…");
                    } else {
                        muted(ui, &self.status);
                    }
                    ui.add_space(12.);
                    let bar = egui::ProgressBar::new(job.fraction.unwrap_or(0.))
                        .desired_height(8.)
                        .fill(pal().accent);
                    if let Some(fraction) = job.fraction {
                        ui.add(bar);
                        ui.label(
                            RichText::new(format!("{:.0}%", fraction * 100.))
                                .size(26.)
                                .family(theme::semibold()),
                        );
                    } else {
                        ui.add(bar.animate(true));
                    }
                    let seconds = job.started.elapsed().as_secs();
                    muted(ui, format!("{}:{:02} elapsed", seconds / 60, seconds % 60));
                    ui.add_space(8.);
                });
            });
        });
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }

    fn project_card(&mut self, ui: &mut Ui, ctx: &egui::Context, project: &BuiltProject) {
        let mut close = false;
        ui.horizontal(|ui| {
            section(ui, &project.title);
            muted(ui, format!("{} × {}", project.width, project.height));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close = ui
                    .small_button(t("Close"))
                    .on_hover_text(tip("Closes the project here. Its files stay where they are."))
                    .clicked();
            });
        });
        if let Some(poster) = &mut self.poster {
            poster.show(ui, &project.preview, 288.0);
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if self.engine.is_some() {
                if primary(ui, "Apply wallpaper") {
                    self.display(false, ctx);
                }
                self.displays.picker(ui, "existing-project-display");
                if ui.button(t("Preview")).clicked() {
                    self.display(true, ctx);
                }
            }
            if ui.button(t("Edit project settings")).clicked() {
                self.open_settings(Some(project.clone()), self.control, "", None);
            }
            if ui
                .button(t("Videos, lyrics and depth"))
                .on_hover_text(tip("Add more videos, synced lyrics or picture depth"))
                .clicked()
            {
                self.open_extras(project);
            }
            if ui.button(t("Open project folder")).clicked()
                && let Some(folder) = project.path.parent()
                && let Err(error) = open::that(folder)
            {
                self.fail(error.into());
            }
            if self
                .editor_root
                .as_ref()
                .is_some_and(|root| !project::in_editor(&project.path, root))
                && ui.button(t("Add to editor")).clicked()
            {
                self.add_to_editor(ctx);
            }
            if ui.button(t("Workshop Manager")).clicked() {
                self.open_workshop(project);
            }
            if ui.button(t("Diagnostics & cleanup")).clicked() {
                self.project_tools = Some(performance::ProjectTools::open(
                    project.path.clone(),
                    project.title.clone(),
                ));
            }
            if ui.button(t("Relink missing assets")).clicked() {
                self.start_relink(project.path.clone(), ctx);
            }
        });
        self.feature_updater(ui, project, ctx);
        if close {
            self.project = None;
            self.project_kit = None;
            self.poster = None;
            self.say("Ready for a video");
        }
    }

    fn gallery(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            section(ui, "Choose a look");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.checkbox(&mut self.gallery.low_motion, t("Low motion"))
                    .on_hover_text(tip("Shows the calmer version of each look where one exists."));
            });
        });
        muted(
            ui,
            "Your next wallpaper starts from this look. Every setting stays editable.",
        );
        ui.add_space(4.);
        let active = self.draft_kits[usize::from(self.control)]
            .as_ref()
            .map_or(&self.kit, |(_, kit)| kit)
            .root
            .clone();
        let entries: Vec<_> = looks(&self.presets, self.gallery.low_motion)
            .into_iter()
            .cloned()
            .collect();
        let gap = 12.;
        let columns = ((ui.available_width() + gap) / (190. + gap)).floor().max(2.);
        let width = (ui.available_width() - gap * (columns - 1.)) / columns;
        let mut picked = None;
        for row in entries.chunks(columns as usize) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for preset in row {
                    let folder = preset.path.parent().unwrap_or(&preset.path);
                    let selected = folder == active || preset.path == active;
                    let image = vec2(width, width * 9. / 16.);
                    let (rect, response) =
                        ui.allocate_exact_size(image + vec2(0., 28.), Sense::click());
                    let name = look(&preset.name).0;
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::SelectableLabel,
                            true,
                            selected,
                            &preset.name,
                        )
                    });
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    let frame = Rect::from_min_size(rect.min, image);
                    if let Some(preview) = &preset.preview {
                        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(frame));
                        self.gallery
                            .thumbnails
                            .entry(preview.clone())
                            .or_default()
                            .show(&mut child, Some(preview), image);
                    } else {
                        placeholder(ui, frame, name);
                    }
                    let edge = if selected {
                        Stroke::new(2.5_f32, pal().accent)
                    } else if response.hovered() || response.has_focus() {
                        Stroke::new(1.5_f32, pal().muted)
                    } else {
                        Stroke::new(1_f32, pal().edge)
                    };
                    ui.painter()
                        .rect_stroke(frame, 4, edge, egui::StrokeKind::Outside);
                    ui.painter().text(
                        pos2(frame.left() + 2., frame.bottom() + 16.),
                        egui::Align2::LEFT_CENTER,
                        name,
                        egui::FontId::new(
                            13.5,
                            if selected {
                                theme::semibold()
                            } else {
                                FontFamily::Proportional
                            },
                        ),
                        if selected { pal().accent } else { pal().ink },
                    );
                    if response
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        picked = Some(preset.path.clone());
                    }
                }
            });
        }
        if entries.is_empty() {
            muted(ui, "No full kit presets were found in the presets folder.");
        }
        if let Some(path) = picked {
            self.selected = Some(path);
            self.load_next_preset(self.control);
        }
    }

    pub(super) fn home(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let hovering = ctx.input(|input| !input.raw.hovered_files.is_empty());
        let wide = ui.available_width() >= 880.;
        self.restore_draft();
        self.update_notice(ui);
        self.ffmpeg_card(ui, ctx);
        let main = |app: &mut Self, ui: &mut Ui| {
            card(ui, |ui| {
                if let Some(project) = app.project.clone() {
                    app.project_card(ui, ctx, &project);
                    ui.separator();
                } else if studio::landscape(ui, hovering).clicked() {
                    app.choose_video(ctx);
                }
                ui.vertical_centered(|ui| {
                    ui.add_space(12.0);
                    ui.heading(if hovering {
                        "Release to open video setup"
                    } else {
                        "Drop a video or picture here"
                    });
                    muted(ui, "MP4, MKV, MOV, WebM, PNG, JPG, GIF and more. Drop several to start a batch.");
                    ui.add_space(6.0);
                    let label = if app.project.is_some() {
                        "Choose another file"
                    } else {
                        "Choose video or picture"
                    };
                    if ui
                        .add(theme::filled(label).min_size(vec2(170., 38.)))
                        .on_hover_text(tip("Ctrl+O"))
                        .clicked()
                    {
                        app.choose_video(ctx);
                    }
                    ui.add_space(4.0);
                    if ui.link(t("Open existing project")).clicked() {
                        app.choose_project();
                    }
                    ui.add_space(8.0);
                });
            });
        };
        let side = |app: &mut Self, ui: &mut Ui| {
            card(ui, |ui| {
                app.creation_picker(ui, None);
                if app.creations.active.is_some() {
                    return;
                }
                ui.separator();
                section(ui, "Next wallpaper");
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut app.control, true, t("Styled"))
                        .on_hover_text(tip("Starts with the look's own colors, widgets and effects."));
                    ui.selectable_value(&mut app.control, false, t("Plain"))
                        .on_hover_text(tip("Same controls, with the optional effects turned off."));
                });
                app.active_kit(ui, app.control);
                ui.horizontal_wrapped(|ui| {
                    if ui.button(t("Edit settings for the next video")).clicked() {
                        app.open_settings(None, app.control, "", None);
                    }
                    if ui.button(t("Open presets folder")).clicked()
                        && let Err(error) = open::that(&app.preset_dir)
                    {
                        app.fail(error.into());
                    }
                });
                ui.separator();
                section(ui, "Save location");
                let output = shown(&app.output);
                ui.add(egui::Label::new(RichText::new(&output).color(pal().muted)).truncate())
                    .on_hover_text(output);
                ui.horizontal_wrapped(|ui| {
                    if ui.button(t("Change folder")).clicked()
                        && let Some(folder) = app.choose_folder(&app.output.clone())
                    {
                        app.output = folder;
                    }
                    ui.add_enabled_ui(app.engine.is_some(), |ui| {
                        ui.checkbox(&mut app.apply_after, t("Apply after building"))
                            .on_disabled_hover_text(tip("Wallpaper Engine was not found."));
                    });
                });
            });
        };
        if wide {
            ui.columns(2, |cols| {
                main(self, &mut cols[0]);
                side(self, &mut cols[1]);
            });
        } else {
            main(self, ui);
            side(self, ui);
        }
        if self.creations.active.is_none() {
            ui.add_space(6.);
            card(ui, |ui| self.gallery(ui));
        }
        ui.add_space(12.);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_shows_one_tile_per_look() {
        let preset = |name: &str| Preset {
            path: PathBuf::from(name),
            name: name.into(),
            bundled: true,
            preview: None,
        };
        let presets = [
            preset("AURORA"),
            preset("AURORA (Low Motion)"),
            preset("CONTROL Resonant 1"),
            preset("Zen Low Motion"),
        ];
        let names = |calm| -> Vec<_> {
            looks(&presets, calm)
                .into_iter()
                .map(|preset| preset.name.as_str())
                .collect()
        };
        assert_eq!(look("AURORA (Low Motion)"), ("AURORA", true));
        assert_eq!(names(false), ["AURORA", "CONTROL Resonant 1"]);
        assert_eq!(
            names(true),
            ["AURORA (Low Motion)", "CONTROL Resonant 1", "Zen Low Motion"]
        );
    }
}
