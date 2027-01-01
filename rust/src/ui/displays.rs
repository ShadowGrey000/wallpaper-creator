use super::*;
use crate::monitors::{self, Aspect, Display, Export, POSITIONS, Target, Variant, WIDGETS};
use egui::{Align2, FontId, Pos2, Rect, Stroke};
use std::collections::BTreeMap;

pub(super) struct Panel {
    pub open: bool,
    target: Target,
    selected: String,
    displays: Vec<Display>,
    error: Option<String>,
    checked: Option<Instant>,
    variants: BTreeMap<String, Variant>,
    settings_path: PathBuf,
    export_root: PathBuf,
    apply_variants: bool,
}

impl Panel {
    pub fn new(base: &Path) -> Self {
        let settings_path = base.join("display-variants.json");
        let (variants, error) = if settings_path.exists() {
            match project::read_json(&settings_path)
                .and_then(|value| Ok(serde_json::from_value(value)?))
            {
                Ok(variants) => (variants, None),
                Err(error) => (BTreeMap::new(), Some(format!("{error:#}"))),
            }
        } else {
            (BTreeMap::new(), None)
        };
        Self {
            open: false,
            target: Target::Legacy,
            selected: String::new(),
            displays: Vec::new(),
            error,
            checked: None,
            variants,
            settings_path,
            export_root: base.join("display-exports"),
            apply_variants: false,
        }
    }

    pub fn refresh(&mut self) {
        if self
            .checked
            .is_some_and(|last| last.elapsed() < Duration::from_secs(2))
        {
            return;
        }
        self.checked = Some(Instant::now());
        self.displays = monitors::detect().unwrap_or_default();
        if self.selected.is_empty()
            && let Some(first) = self.displays.iter().find(|display| display.stable()) {
                self.selected.clone_from(&first.id);
            }
    }

    pub fn assignment(&self) -> engine::Assignment {
        engine::Assignment {
            target: self.target.clone(),
            displays: self.displays.clone(),
        }
    }

    pub fn picker(&mut self, ui: &mut Ui, id: impl std::hash::Hash) {
        let label = match &self.target {
            Target::Legacy => "Wallpaper Engine default".into(),
            Target::All => "All displays".into(),
            Target::One(id) => monitors::resolve(id, &self.displays)
                .map_or_else(|_| "Selected display disconnected".into(), Display::label),
        };
        ComboBox::from_id_salt(id)
            .selected_text(label)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.target, Target::Legacy, t("Wallpaper Engine default"));
                ui.selectable_value(&mut self.target, Target::All, t("All displays"));
                for display in self.displays.iter().filter(|display| display.stable()) {
                    ui.selectable_value(
                        &mut self.target,
                        Target::One(display.id.clone()),
                        display.label(),
                    );
                }
            });
    }

    fn plan(&self, setup: &Setup) -> Result<(PathBuf, Vec<Export>)> {
        let batch = self
            .export_root
            .join(project::safe_name(&setup.options.title));
        anyhow::ensure!(
            !batch.try_exists()?,
            "This export folder already exists. Change the project name to create another export."
        );
        let displays = monitors::requested(&self.target, &self.displays)?;
        let items = displays
            .into_iter()
            .enumerate()
            .map(|(i, display)| {
                anyhow::ensure!(
                    display.stable(),
                    "An independent display identity is unavailable."
                );
                let label = format!(
                    "Display {} - {}",
                    self.displays
                        .iter()
                        .position(|item| item.id == display.id)
                        .unwrap_or(i)
                        + 1,
                    setup.options.title
                );
                let variant = self.variants.get(&display.id).cloned().unwrap_or_default();
                variant
                    .options(&display, &setup.prepared())?
                    .validate(&setup.source)?;
                Ok(Export {
                    variant,
                    display,
                    label,
                })
            })
            .collect::<Result<_>>()?;
        Ok((batch, items))
    }

    fn desktop(&mut self, ui: &mut Ui) {
        if self.displays.is_empty() {
            muted(ui, "No active Windows display layout is available.");
            return;
        }
        let desktop = self
            .displays
            .iter()
            .map(|display| display.bounds)
            .reduce(|a, b| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            })
            .unwrap();
        let (panel, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), 170.0), egui::Sense::hover());
        let viewport = editor::CanvasViewport::new(
            (desktop[2] - desktop[0]) as f32,
            (desktop[3] - desktop[1]) as f32,
            panel.shrink(5.0),
            1.0,
        );
        let at = |x: i32, y: i32| {
            viewport.output_to_preview((x - desktop[0]) as f32, (y - desktop[1]) as f32)
        };
        for (i, display) in self.displays.iter().enumerate() {
            let [l, t, r, b] = display.bounds;
            let rect = Rect::from_min_max(at(l, t), at(r, b));
            let hit = ui.interact(rect, ui.id().with(i), egui::Sense::click());
            if hit.clicked() && display.stable() {
                self.selected.clone_from(&display.id);
            }
            ui.painter().rect_filled(
                rect.shrink(1.0),
                3.0,
                if display.stable() && self.selected == display.id {
                    pal().accent.gamma_multiply(0.35)
                } else {
                    pal().raised
                },
            );
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                i + 1,
                FontId::proportional(18.0),
                pal().ink,
            );
            let [w, h] = display.size();
            let scale = display.dpi.map_or("scale unavailable".into(), |dpi| {
                format!("{:.0}%", dpi as f32 * 100.0 / 96.0)
            });
            let rotation = display
                .rotation
                .map_or(String::new(), |n| format!(" · {n}°"));
            hit.on_hover_text(format!(
                "{} · {w} × {h} at ({l}, {t}) · {scale}{rotation}{}",
                display.label(),
                if display.primary { " · Primary" } else { "" }
            ));
        }
    }
}

impl Creator {
    pub(super) fn display_window(&mut self, ctx: &egui::Context) {
        let mut open = self.displays.open;
        let kit = self
            .setup
            .as_ref()
            .map(|setup| self.next_kit(setup.control).clone())
            .unwrap_or_else(|| self.project_kit.as_ref().unwrap_or(&self.kit).clone());
        let mut build = None;
        egui::Window::new(t("Displays and variants"))
            .open(&mut open)
            .default_width(580.0)
            .vscroll(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    self.displays.picker(ui, "display-window-target");
                    if ui.button(t("Refresh displays")).clicked() {
                        self.displays.checked = None;
                        self.displays.refresh();
                    }
                });
                self.displays.desktop(ui);
                if let Ok(display) =
                    monitors::resolve(&self.displays.selected, &self.displays.displays).cloned()
                {
                    let variant = self
                        .displays
                        .variants
                        .entry(display.id.clone())
                        .or_default();
                    section(ui, &display.label());
                    ComboBox::from_id_salt("variant-aspect")
                        .selected_text(t(variant.aspect.label()))
                        .show_ui(ui, |ui| {
                            for aspect in Aspect::ALL {
                                ui.selectable_value(&mut variant.aspect, aspect, t(aspect.label()));
                            }
                        });
                    select(ui, "variant-fit", "Video fit", &mut variant.fit, |_| true);
                    for ((key, label), position) in WIDGETS.into_iter().zip(&mut variant.positions)
                    {
                        if kit
                            .specs()
                            .contains_key(&format!("resonant_{key}_position"))
                        {
                            ui.horizontal(|ui| {
                                ui.label(label);
                                ComboBox::from_id_salt(key)
                                    .selected_text(
                                        position.as_deref().unwrap_or("Use project setting"),
                                    )
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(position, None, t("Use project setting"));
                                        for choice in POSITIONS {
                                            ui.selectable_value(
                                                position,
                                                Some(choice.into()),
                                                choice,
                                            );
                                        }
                                    });
                            });
                        }
                    }
                    ui.checkbox(&mut variant.safe, t("Keep text inside the desktop work area"));
                    if variant.safe {
                        ui.horizontal_wrapped(|ui| {
                            for (label, value) in ["Left", "Top", "Right", "Bottom"]
                                .into_iter()
                                .zip(&mut variant.margins)
                            {
                                ui.label(label);
                                ui.add(egui::DragValue::new(value).range(0..=2000).suffix(" px"));
                            }
                        });
                    }
                    let mut values = if let Some(setup) = &self.setup {
                        let mut values = kit.defaults(setup.control, &setup.options.title);
                        values.extend(self.drafts[usize::from(setup.control)].clone());
                        values
                    } else if let Some(project) = &self.project {
                        project.specs(&kit).map_or_else(
                            |_| kit.defaults(self.control, &project.title),
                            |s| project::spec_values(&s),
                        )
                    } else {
                        kit.defaults(self.control, "")
                    };
                    if let Ok(overrides) = variant.values(&kit, &values) {
                        values = overrides;
                    }
                    safe_preview(ui, &display, variant, &values);
                    if ui
                        .add_enabled(
                            self.displays.error.is_none(),
                            egui::Button::new(t("Save display overrides")),
                        )
                        .clicked()
                    {
                        if let Err(error) = serde_json::to_value(&self.displays.variants)
                            .map_err(anyhow::Error::from)
                            .and_then(|value| {
                                project::write_json(&self.displays.settings_path, &value)
                            })
                        {
                            self.fail(error);
                        } else {
                            self.say("Display overrides saved.");
                        }
                    }
                }
                if let Some(error) = &self.displays.error {
                    ui.colored_label(
                        pal().danger,
                        format!("Saved display overrides could not be loaded. {error}"),
                    );
                }
                if let Some(setup) = &self.setup {
                    ui.separator();
                    section(ui, "Export for each display");
                    match self.displays.plan(setup) {
                        Err(error) => muted(ui, error.to_string()),
                        Ok((batch, items)) => {
                            for item in &items {
                                let [w, h] = item.variant.aspect.size(item.display.size());
                                muted(
                                    ui,
                                    format!(
                                        "{w} × {h} · {}",
                                        batch
                                            .join(project::safe_name(&item.label))
                                            .join("project.json")
                                            .display()
                                    ),
                                );
                            }
                            if self.engine.is_some() {
                                ui.checkbox(
                                    &mut self.displays.apply_variants,
                                    t("Apply each exported variant to its display"),
                                );
                            }
                            if primary(ui, "Build display variants") {
                                build = Some((
                                    batch,
                                    items,
                                    setup.path.clone(),
                                    setup.control,
                                    setup.prepared(),
                                ));
                            }
                        }
                    }
                }
            });
        self.displays.open = open;
        if let Some((batch, items, source, control, options)) = build {
            let mut values = self.drafts[usize::from(control)].clone();
            if values.get("resonant_title_text").and_then(Value::as_str) == Some("") {
                values.remove("resonant_title_text");
            }
            let assignment = self.displays.assignment();
            let engine = self.engine.clone().filter(|_| self.displays.apply_variants);
            self.spawn(
                "Building display variants",
                move |cancel, sender, ui| {
                    let paths = monitors::export(
                        &batch,
                        &source,
                        &kit,
                        control,
                        &options,
                        &values,
                        &items,
                        cancel,
                        |text, fraction| {
                            let _ = sender.send(Event::Progress(text.into(), fraction));
                            ui.request_repaint();
                        },
                    )?;
                    let saved = format!("Saved {} variants in {}", paths.len(), batch.display());
                    if let Some(engine) = engine {
                        let results = items
                            .iter()
                            .zip(paths)
                            .map(|(item, path)| {
                                let result = BuiltProject::open(path, &kit).and_then(|built| {
                                    assignment.apply_to(&engine, &built, &item.display, cancel)
                                });
                                (item.display.label(), result)
                            })
                            .collect();
                        return match engine::assignment_report(results) {
                            Ok(report) => Ok(Event::Done(format!("{saved}\n{report}"))),
                            Err(error) => Err(error.context(saved)),
                        };
                    }
                    Ok(Event::Done(saved))
                },
                ctx,
            );
        }
    }
}

fn safe_preview(ui: &mut Ui, display: &Display, variant: &Variant, values: &Values) {
    let [w, h] = variant
        .aspect
        .size(display.size())
        .map(|value| value as f32);
    let usable = match if variant.safe {
        variant.insets(display)
    } else {
        Ok([0.0; 4])
    } {
        Ok(insets) => insets,
        Err(error) => {
            ui.colored_label(pal().danger, error.to_string());
            return;
        }
    };
    let (space, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), 195.0), egui::Sense::hover());
    let viewport = editor::CanvasViewport::new(w, h, space.shrink(3.0), 1.0);
    let frame = viewport.preview_rect;
    let rect_for = |[l, t, r, b]: [f32; 4]| {
        Rect::from_min_max(
            viewport.output_to_preview(l * w, t * h),
            viewport.output_to_preview((1.0 - r) * w, (1.0 - b) * h),
        )
    };
    let work = rect_for(variant.taskbar_insets(display));
    let safe = rect_for(usable);
    let painter = ui.painter().with_clip_rect(frame);
    painter.rect_filled(frame, 0.0, pal().edge);
    painter.rect_filled(work, 0.0, pal().background);
    painter.rect_stroke(
        safe,
        0.0,
        Stroke::new(1.0_f32, pal().accent),
        egui::StrokeKind::Inside,
    );
    let mut warnings = Vec::new();
    for (widget, (key, label)) in WIDGETS.into_iter().enumerate() {
        let property = |suffix: &str| values.get(&format!("resonant_{key}_{suffix}"));
        if values
            .get(&format!("resonant_show_{key}"))
            .and_then(Value::as_bool)
            != Some(true)
        {
            continue;
        }
        let pos = property("position")
            .and_then(Value::as_str)
            .unwrap_or("bottomright");
        let text = match key {
            "title" => property("text").and_then(Value::as_str).unwrap_or(label),
            "clock" if property("seconds").and_then(Value::as_bool) == Some(true) => "22:58:43",
            "clock" => "22:58",
            _ => "Wednesday · الأربعاء",
        };
        let number = |name: &str| property(name).and_then(Value::as_f64).unwrap_or(0.0) as f32;
        let anchor = monitors::text_anchor(
            [w, h],
            usable,
            widget,
            variant.safe,
            pos,
            [number("offset_x"), number("offset_y")],
        );
        let at: Pos2 = viewport.output_to_preview(anchor[0], anchor[1]);
        let align = if pos.contains("left") {
            Align2::LEFT_CENTER
        } else if pos.contains("right") {
            Align2::RIGHT_CENTER
        } else {
            Align2::CENTER_CENTER
        };
        let scaled = (number("size").max(9.0) * 5.5 * viewport.pixels_per_output().1).max(5.0);
        let galley = painter.layout_no_wrap(text.into(), FontId::proportional(scaled), pal().ink);
        let bounds = align.anchor_size(at, galley.size());
        if !safe.contains_rect(bounds) {
            warnings.push(format!("{label} may extend beyond the usable area."));
        }
        painter.galley(bounds.min, galley, pal().ink);
    }
    for warning in warnings {
        ui.colored_label(pal().danger, warning);
    }
    muted(
        ui,
        "Text bounds and stacking are estimates. The shaded edges show Windows’ reserved work area.",
    );
}
