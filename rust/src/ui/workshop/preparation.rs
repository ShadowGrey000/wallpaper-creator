use super::*;
use crate::workshop::{
    credits::{Credits, GENERATED, Records},
    privacy::{self, Report, masked},
    release::{Preparation, Snapshot, local_file, save_local},
};

pub(in crate::ui) struct ZipReview {
    package: presets::Package,
    file: PathBuf,
    name: String,
    selected: usize,
    message: String,
    saved: Records,
    discard: bool,
    quotes: bool,
}

impl ZipReview {
    pub(in crate::ui) fn open(preset: &Preset, quotes: bool, app: &Path) -> Result<Self> {
        let mut package = presets::Package::prepare(&preset.path, quotes)?;
        let file = local_file(app, &preset.path, None, "-credits.json");
        if file.try_exists()? {
            let saved: Records = serde_json::from_value(project::read_json(&file)?)?;
            package.credits.apply(&saved);
            package.scan();
        }
        Ok(Self {
            saved: package.credits.entries.clone(),
            package,
            file,
            name: project::safe_name(masked(&preset.name)),
            selected: 0,
            message: String::new(),
            discard: false,
            quotes,
        })
    }

    fn save_credits(&mut self) -> Result<()> {
        let mut records: Records = if self.file.try_exists()? {
            serde_json::from_value(project::read_json(&self.file)?)?
        } else {
            Records::new()
        };
        records.extend(self.package.credits.entries.clone());
        save_local(&self.file, &records)?;
        self.saved = self.package.credits.entries.clone();
        self.discard = false;
        Ok(())
    }

    pub(in crate::ui) fn show(&mut self, ui: &mut Ui) -> bool {
        if ui.button(t("Back to preset")).clicked() {
            if self.saved == self.package.credits.entries {
                return true;
            }
            self.discard = true;
        }
        if self.discard {
            ui.label(t("Discard unsaved credit edits?"));
            if ui.button(t("Discard")).clicked() {
                return true;
            }
            if ui.button(t("Keep editing")).clicked() {
                self.discard = false;
            }
        }
        card(ui, |ui| {
            section(ui, "Portable ZIP · Review before export");
            ui.label(format!(
                "{} · {}",
                self.name,
                if self.quotes {
                    "Public quotes selected"
                } else {
                    "Kit only"
                }
            ));
            muted(
                ui,
                "This is a local snapshot. Exclusions affect only this copy. Return to the preset to stage new source changes.",
            );
            if self.quotes
                && let Some(mut selection) = self.package.quote_selection().cloned()
                && let Some(preview) = self.package.quote_preview().cloned()
            {
                ui.separator();
                section(ui, "Selective quote export");
                let mut changed = false;
                ui.horizontal_wrapped(|ui| {
                    for source in crate::quotes::PUBLIC_SOURCES {
                        let mut checked = selection.sources.contains(source);
                        if ui.checkbox(&mut checked, source).changed() {
                            if checked {
                                selection.sources.insert(source.to_owned());
                            } else {
                                selection.sources.remove(source);
                            }
                            changed = true;
                        }
                    }
                    if ui
                        .checkbox(&mut selection.include_imported, t("Include imported"))
                        .changed()
                    {
                        changed = true;
                    }
                });
                if !preview.available_collections.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("Collections:"));
                        for col in &preview.available_collections {
                            let mut checked = selection.collections.contains(col);
                            if ui.checkbox(&mut checked, col).changed() {
                                if checked {
                                    selection.collections.insert(col.clone());
                                } else {
                                    selection.collections.remove(col);
                                }
                                changed = true;
                            }
                        }
                    });
                }
                if changed {
                    self.package.set_quote_selection(selection);
                    self.message.clear();
                }
                if let Some(current) = self.package.quote_preview() {
                    ui.label(
                        RichText::new(format!(
                            "{} selected · {} paired · {} missing Arabic · {} missing English · {} private/imported omitted",
                            current.total_count,
                            current.paired_count,
                            current.missing_ar_count,
                            current.missing_en_count,
                            current.omitted_private_count
                        ))
                        .color(pal().accent),
                    );
                    for sample in current.quotes.iter().take(3) {
                        let text = if !sample.en.is_empty() {
                            &sample.en
                        } else {
                            &sample.ar
                        };
                        muted(ui, format!("• [{}/{}] {}", sample.source, sample.category, text));
                    }
                }
            }
            if credit_editor(ui, &mut self.package.credits, &mut self.selected) {
                self.message.clear();
                self.package.scan();
            }
            if ui.button(t("Save credits beside Creator")).clicked() {
                self.message = if self.save_credits().is_ok() {
                    "Attributions saved locally."
                } else {
                    "Could not save local attributions."
                }
                .into();
            }
            ui.separator();
            section(ui, "Privacy review");
            findings(ui, &self.package.report);
            muted(
                ui,
                "Rebuild removes flagged fields, personal quote rows and private lines in plain text, and renames flagged assets. Scripts and required notices need source edits if flagged.",
            );
            if ui.button(t("Exclude findings and recheck")).clicked() {
                self.message = if self.package.rebuild().is_ok() {
                    "Reviewed copy ready. Original preset unchanged."
                } else {
                    "This copy could not pass review or kit validation. Check protected text, attribution and required fields, then stage again."
                }.into();
            }
            if ui
                .add_enabled(
                    self.package.ready(),
                    egui::Button::new(t("Save reviewed ZIP…")),
                )
                .clicked()
                && let Some(target) = FileDialog::new()
                    .add_filter("Portable ZIP", &["zip"])
                    .set_file_name(format!("{}.zip", self.name))
                    .save_file()
            {
                self.message = if self.package.write(&target).is_ok() {
                    "Reviewed ZIP saved locally."
                } else {
                    "Cannot save ZIP. Choose a new filename in a writable folder."
                }
                .into();
            }
            ui.label(&self.message);
        });
        false
    }
}

fn findings(ui: &mut Ui, report: &Report) {
    if report.0.is_empty() {
        ui.colored_label(pal().accent, t("No matches in scanned text, metadata or filenames."));
    }
    for ((area, kind), n) in &report.0 {
        ui.colored_label(pal().warning, format!("{area} · {kind} · {n} redacted"));
    }
    muted(
        ui,
        "Pattern checks can miss private data. Check media and attribution manually.",
    );
}

fn credit_editor(ui: &mut Ui, credits: &mut Credits, selected: &mut usize) -> bool {
    let mut changed = false;
    section(ui, "Credits and licenses");
    if !credits.additional.is_empty() {
        let mut add = None;
        ComboBox::from_id_salt("track-additional")
            .selected_text("Track another asset…")
            .show_ui(ui, |ui| {
                for (index, name) in credits.additional.iter().enumerate() {
                    let label = if privacy::filename(name) {
                        "[redacted]"
                    } else {
                        name
                    };
                    if ui
                        .selectable_label(false, format!("{} · {label}", index + 1))
                        .clicked()
                    {
                        add = Some(name.clone());
                    }
                }
            });
        if let Some(name) = add {
            credits.additional.remove(&name);
            credits.entries.entry(name.clone()).or_default();
            *selected = credits.entries.keys().position(|key| key == &name).unwrap();
            changed = true;
        }
    }
    if credits.unknown() > 0 {
        ui.colored_label(
            pal().warning,
            format!(
                "{} assets need source, creator or license review.",
                credits.unknown()
            ),
        );
    }
    if credits.entries.is_empty() {
        muted(ui, "No tracked media in this package.");
    } else {
        *selected = (*selected).min(credits.entries.len() - 1);
        let label = |index: usize, name: &str, unknown: bool| {
            format!(
                "{} · {}{}",
                index + 1,
                if privacy::filename(name) {
                    "[redacted]"
                } else {
                    name
                },
                if unknown { " · Review" } else { "" }
            )
        };
        let (name, entry) = credits.entries.iter().nth(*selected).unwrap();
        ComboBox::from_id_salt("asset-rights")
            .selected_text(label(*selected, name, entry.unknown()))
            .show_ui(ui, |ui| {
                for (index, (name, entry)) in credits.entries.iter().enumerate() {
                    ui.selectable_value(selected, index, label(index, name, entry.unknown()));
                }
            });
        let entry = credits.entries.values_mut().nth(*selected).unwrap();
        ui.push_id(*selected, |ui| {
            for (field, value) in [
                ("Source or URL", &mut entry.source),
                ("Creator", &mut entry.creator),
                ("License", &mut entry.license),
            ] {
                ui.label(field);
                let secret = privacy::sensitive(value);
                changed |= ui
                    .add(
                        theme::field(value)
                            .desired_width(f32::INFINITY)
                            .password(secret),
                    )
                    .changed();
            }
            ui.label(t("Required notice"));
            if privacy::sensitive(&entry.notice) {
                ui.label(t("[redacted]"));
                if ui.button(t("Clear private notice draft")).clicked() {
                    entry.notice.clear();
                    changed = true;
                }
            } else {
                changed |= ui
                    .add(
                        TextEdit::multiline(&mut entry.notice)
                            .desired_rows(2)
                            .desired_width(f32::INFINITY),
                    )
                    .changed();
            }
        });
    }
    ui.collapsing("Credits file preview", |ui| {
        ui.label(credits.preview());
    });
    changed
}

pub(super) struct Tools {
    pub prep: Preparation,
    selected: usize,
    message: String,
    pub(super) report: Option<Report>,
    confirm: Option<(bool, String, String)>,
}

impl Tools {
    pub fn open(project: &BuiltProject, draft: &Draft, app: &Path) -> Result<Self> {
        Ok(Self {
            prep: Preparation::open(project, draft, app)?,
            selected: 0,
            message: String::new(),
            report: None,
            confirm: None,
        })
    }

    fn propose(&mut self, notes: bool, current: &mut String, proposal: String) {
        if current == &proposal || proposal.trim().is_empty() {
            return;
        }
        if current.trim().is_empty() {
            *current = proposal;
            self.report = None;
            self.confirm = None;
        } else {
            self.confirm = Some((notes, current.clone(), proposal));
        }
    }

    fn accept(&mut self, draft: &mut Draft) {
        if let Some((notes, old, new)) = self.confirm.take() {
            let current = if notes {
                &mut draft.details.notes
            } else {
                &mut draft.details.description
            };
            if *current == old {
                *current = new;
                self.report = None;
            } else {
                self.message = "The draft changed. Review the preview again.".into();
            }
        }
    }
}

impl Manager {
    fn handoff_text(&self) -> String {
        let details = &self.draft.details;
        format!(
            "{} · {}\n\nDescription\n{}\n\nChange notes · copy separately\n{}\n\nCredits · local file preview\n{}",
            masked(&details.title),
            masked(&details.visibility),
            masked(&details.description),
            masked(&details.notes),
            self.tools.prep.credits.preview()
        )
    }

    pub(super) fn handoff_preview(&self, ui: &mut Ui) {
        ui.label(self.handoff_text());
    }

    pub(super) fn preparation(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            section(ui, "Release preparation");
            let tools = &mut self.tools;
            let details = &mut self.draft.details;
            ui.collapsing("Description template", |ui| {
                muted(
                    ui,
                    "{title}  {resolution}  {language}  {features}  {credits}",
                );
                ui.add(
                    TextEdit::multiline(&mut tools.prep.local.template)
                        .desired_width(f32::INFINITY)
                        .desired_rows(3),
                );
                let rendered = tools.prep.render(&details.title);
                for name in &rendered.unknown {
                    ui.colored_label(pal().warning, format!("Unknown token · {name}"));
                }
                ui.label(t("Rendered preview"));
                ui.label(masked(&rendered.text));
                if rendered.redacted {
                    ui.colored_label(
                        pal().warning,
                        t("Review private text or asset names before using this description."),
                    );
                }
                if ui
                    .add_enabled(
                        rendered.unknown.is_empty()
                            && !rendered.text.trim().is_empty()
                            && !rendered.redacted,
                        egui::Button::new(t("Use description")),
                    )
                    .clicked()
                {
                    tools.propose(false, &mut details.description, rendered.text);
                }
            });
            ui.collapsing("Automatic changelog", |ui| {
                muted(ui, "Compare saved controls and named layers. Save preparation to remember the release.");
                ui.horizontal_wrapped(|ui| {
                    let path = if ui.button(t("Select release project.json…")).clicked() {
                        FileDialog::new().add_filter("Released project", &["json"]).pick_file()
                    } else if ui.button(t("Mark current as release")).clicked() {
                        Some(self.draft.path().to_owned())
                    } else {
                        None
                    };
                    if let Some(path) = path {
                        match Snapshot::from_file(&path) {
                            Ok(snapshot) => {
                                tools.prep.local.baseline = Some(snapshot);
                                tools.message = "Release selected locally.".into();
                            }
                            Err(_) => tools.message = "Choose a saved release project.json.".into(),
                        }
                    }
                });
                if let Some(previous) = &tools.prep.local.baseline {
                    let changes = tools.prep.current.changes(previous);
                    if changes.is_empty() {
                        muted(ui, "No user-facing changes since the selected release.");
                    } else {
                        ui.label(&changes);
                        if ui.button(t("Use change notes")).clicked() {
                            tools.propose(true, &mut self.draft.details.notes, changes);
                        }
                    }
                }
            });
            if let Some((notes, _, proposal)) = &tools.confirm {
                ui.colored_label(
                    pal().warning,
                    if *notes {
                        "Replace existing change notes?"
                    } else {
                        "Replace existing description?"
                    },
                );
                ui.label(masked(proposal));
                if ui.button(t("Replace edited text")).clicked() {
                    tools.accept(&mut self.draft);
                }
                if ui.button(t("Keep my edits")).clicked() {
                    tools.confirm = None;
                }
            }
            ui.collapsing("Asset rights and credits file", |ui| {
                if credit_editor(ui, &mut tools.prep.credits, &mut tools.selected) {
                    tools.report = None;
                }
                if ui.button(t("Save credits file…")).clicked()
                    && let Some(path) = FileDialog::new()
                        .add_filter("Text", &["txt"])
                        .set_file_name(GENERATED)
                        .save_file()
                {
                    tools.message = if tools.prep.credits.save_copy(&path).is_ok() {
                        "Credits saved locally."
                    } else {
                        "Check for private fields and choose a new filename."
                    }
                    .into();
                }
            });
            if ui
                .add_enabled(
                    tools.prep.dirty(),
                    egui::Button::new(t("Save preparation locally")),
                )
                .clicked()
            {
                tools.message = if tools.prep.save().is_ok() {
                    "Saved template, snapshot and credits beside Creator."
                } else {
                    "Could not save. Check for changes to local drafts or missing write access."
                }
                .into();
            }
            muted(
                ui,
                "Save locally above writes listing details and change notes. Preparation stays outside the project.",
            );
            ui.separator();
            if ui.button(t("Review project privacy")).clicked() {
                tools.report =
                    privacy::project_report(&self.draft, &tools.prep.credits.render()).ok();
                tools.message = if tools.report.is_none() {
                    "Review incomplete. Check for unreadable files."
                } else {
                    ""
                }
                .into();
            }
            if let Some(report) = &tools.report {
                findings(ui, report);
                let draft = &mut self.draft.details;
                let has_private_lines = [&draft.description, &draft.notes]
                    .iter()
                    .any(|s| privacy::sensitive(s));
                if has_private_lines
                    && ui
                        .button(t("Remove flagged description and note lines from draft and recheck"))
                        .clicked()
                {
                    for field in [&mut draft.description, &mut draft.notes] {
                        *field = field
                            .split_inclusive('\n')
                            .filter(|line| !privacy::sensitive(line))
                            .collect();
                    }
                    tools.confirm = None;
                    tools.report =
                        privacy::project_report(&self.draft, &tools.prep.credits.render()).ok();
                    tools.message = if tools.report.is_none() {
                        "Review incomplete. Check for unreadable files."
                    } else {
                        "Draft updated. Project files unchanged."
                    }
                    .into();
                }
                muted(
                    ui,
                    "Review covers the current draft and project files. Edit the listing and recheck. For staged exclusions, use Export portable ZIP in Preset library.",
                );
            }
            ui.label(&tools.message);
        });
    }
}

#[cfg(test)]
fn click(ctx: &egui::Context, label: &str, mut show: impl FnMut(&mut Ui)) {
    let mut draw = |events| {
        ctx.run(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| show(ui));
            },
        )
    };
    let _ = draw(vec![]);
    let frame = draw(vec![]);
    let pos = frame
        .shapes
        .iter()
        .find_map(|item| match &item.shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("Missing control {label}"));
    for pressed in [true, false] {
        let _ = draw(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workshop::{
        credits::Credit,
        privacy::{ACCOUNT, EVENTS, PATH, SECRET},
    };
    use std::fs;

    fn scratch(root: &Path) -> Result<(Creator, BuiltProject)> {
        let kit = Arc::new(Kit::load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1"),
        )?);
        let folder = root.join("sample");
        fs::create_dir_all(folder.join("materials"))?;
        let path = project::new_scene(
            &folder,
            "Synthetic landscape",
            1920,
            1080,
            "preview.jpg",
            false,
        )?;
        image::RgbImage::new(128, 128).save(folder.join("preview.jpg"))?;
        let mut metadata = project::read_json(&path)?;
        metadata["workshopid"] = json!("98765432");
        metadata["description"] = json!("Hand edited");
        metadata["custom"] = json!({"retained":true});
        metadata["wallpaperCreatorModules"] = json!(["core", "music", "weather"]);
        metadata["general"]["properties"] = json!({
            "resonant_music_panel":{"type":"bool","value":true,"text":"Music panel"},
            "resonant_quote_language":{"type":"combo","value":"en","options":[{"value":"en","label":"English"}],"text":"Language"},
            "resonant_show_clock":{"type":"bool","value":true,"text":"Clock"},
            "resonant_rain_enabled":{"type":"bool","value":false,"text":"Rain"},
            "resonant_local_events_rows":{"type":"textinput","value":"","text":"Private"}
        });
        project::write_json(&path, &metadata)?;
        let project = BuiltProject::open(path, &kit)?;
        let creator = Creator::with_engine(root.to_owned(), kit, None);
        Ok((creator, project))
    }

    #[test]
    fn workshop_controls_confirm_edits_and_recheck_draft_privacy() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (mut creator, project) = scratch(temp.path())?;
        creator.open_workshop(&project);
        let mut manager = creator.workshop.take().unwrap();
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.);
        manager.tools.prep.local.template = "{title} · {language}".into();
        for label in ["Description template", "Use description", "Keep my edits"] {
            click(&ctx, label, |ui| manager.preparation(ui));
        }
        assert_eq!(manager.draft.details.description, "Hand edited");
        for label in [
            "Use description",
            "Replace edited text",
            "Automatic changelog",
            "Mark current as release",
            "Save preparation locally",
        ] {
            click(&ctx, label, |ui| manager.preparation(ui));
        }
        assert_eq!(
            manager.draft.details.description,
            "Synthetic landscape · English"
        );
        assert!(manager.tools.prep.local.baseline.is_some() && !manager.tools.prep.dirty());
        manager.draft.details.notes = "Public note\nsecret=synthetic_12345".into();
        for label in [
            "Review project privacy",
            "Remove flagged description and note lines from draft and recheck",
        ] {
            click(&ctx, label, |ui| manager.preparation(ui));
        }
        assert!(manager.tools.report.as_ref().unwrap().0.is_empty());
        assert!(manager.draft.details.notes == "Public note\n");
        assert_eq!(
            project::read_json(&project.path)?["description"],
            "Hand edited"
        );
        Ok(())
    }

    #[test]
    fn workshop_edits_snapshot_reopen_and_handoff_preview() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let (mut creator, project) = scratch(root)?;
        creator.project = Some(project.clone());
        creator.open_workshop(&project);
        let mut manager = creator.workshop.take().unwrap();
        let tools = &mut manager.tools;
        tools.prep.local.template =
            "{title} / {resolution} / {language} / {features}\n{credits} {oops}".into();
        let first = tools.prep.render("New listing");
        assert!(first.unknown.contains("{oops}"));
        assert!(first.text.contains("Music panel") && !first.text.contains("Rain"));
        tools.prep.local.template = tools.prep.local.template.replace(" {oops}", "");
        tools.prep.local.baseline = Some(Snapshot::from_file(&project.path)?);
        tools.prep.credits.entries.insert(
            "preview.jpg".into(),
            Credit {
                source: "Studio".into(),
                creator: "Fixture artist".into(),
                license: "Fixture license".into(),
                notice: "Required line".into(),
            },
        );
        assert!(tools.prep.dirty());
        tools.prep.save()?;
        assert!(!tools.prep.dirty());
        let mut meta = project::read_json(&project.path)?;
        fs::write(&project.path, serde_json::to_vec(&meta)?)?;
        let baseline = tools.prep.local.baseline.as_ref().unwrap();
        assert_eq!(Snapshot::from_file(&project.path)?.changes(baseline), "");
        meta["wallpaperCreatorModules"] = json!(["core", "weather"]);
        let controls = &mut meta["general"]["properties"];
        controls["resonant_show_clock"]["text"] = json!("Digital clock");
        controls["resonant_rain_enabled"]["value"] = json!(true);
        controls["resonant_secret_id"] = json!({"text":"Z:\\Fixture\\blocked", "value":"ignored"});
        project::write_json(&project.path, &meta)?;
        creator.open_workshop(&project);
        let mut manager = creator.workshop.take().unwrap();
        let tools = &mut manager.tools;
        let draft = &mut manager.draft;
        let rendered = tools.prep.render(&draft.details.title);
        assert!(rendered.unknown.is_empty());
        for text in [
            "Synthetic landscape",
            "1920 × 1080",
            "English",
            "Digital clock",
            "Rain",
            "Required line",
        ] {
            assert!(rendered.text.contains(text));
        }
        assert!(!rendered.text.contains("Music"));
        let changes = tools
            .prep
            .current
            .changes(tools.prep.local.baseline.as_ref().unwrap());
        assert_eq!(changes.matches("Digital clock").count(), 1);
        assert_eq!(changes.matches("Rain").count(), 1);
        assert!(changes.contains("Removed Music panel"));
        assert!(!changes.contains("resonant") && !changes.contains("blocked"));
        tools.propose(false, &mut draft.details.description, rendered.text.clone());
        assert_eq!(draft.details.description, "Hand edited");
        assert!(tools.confirm.is_some());
        draft.details.description.push('!');
        tools.accept(draft);
        assert_eq!(draft.details.description, "Hand edited!");
        tools.propose(false, &mut draft.details.description, rendered.text.clone());
        tools.accept(draft);
        tools.propose(true, &mut draft.details.notes, changes.clone());
        draft.details.notes.push_str("\nManual note");
        tools.propose(true, &mut draft.details.notes, changes.clone());
        tools.confirm = None;
        draft.save()?;
        assert_eq!(draft.ready()?, 98765432);
        let saved = project::read_json(&project.path)?;
        for key in [
            "workshopid",
            "custom",
            "general",
            "wallpaperCreatorModules",
            "tags",
            "visibility",
        ] {
            assert!(saved[key] == meta[key]);
        }
        assert_eq!(saved["description"], rendered.text);
        assert!(!saved.to_string().contains("Manual note"));
        creator.open_workshop(&project);
        let manager = creator.workshop.take().unwrap();
        let handoff = manager.handoff_text();
        for value in [
            changes.as_str(),
            "Manual note",
            "Fixture artist",
            "Required line",
            "1920 × 1080",
        ] {
            assert!(handoff.contains(value));
        }
        let ctx = egui::Context::default();
        let mut manager = Some(manager);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                manager.as_ref().unwrap().handoff_preview(ui);
                creator.workshop_ui(ui, ctx, manager.take().unwrap());
            });
        });
        assert!(creator.workshop.is_some() && creator.job.is_none());
        Ok(())
    }

    #[test]
    fn privacy_review_masks_draft_scene_and_filename_without_mutating_sources() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (mut creator, project) = scratch(temp.path())?;
        let mut meta = project::read_json(&project.path)?;
        meta["general"]["properties"]["resonant_local_events_rows"]["value"] =
            json!("09-27|Fixture|#112233");
        meta["userName"] = json!("SyntheticUser");
        project::write_json(&project.path, &meta)?;
        fs::write(
            project.path.with_file_name("user-fixture.txt"),
            "Token=demo_12345",
        )?;
        creator.open_workshop(&project);
        let mut manager = creator.workshop.take().unwrap();
        manager.draft.details.description = "Local C:\\Users\\SyntheticUser\\example".into();
        manager.draft.details.notes = "api_key=synthetic-notes".into();
        let report = privacy::project_report(&manager.draft, "")?;
        for key in [
            ("Listing", ACCOUNT),
            ("Listing", PATH),
            ("Listing", EVENTS),
            ("Change notes", SECRET),
            ("Filename", ACCOUNT),
            ("Asset", SECRET),
        ] {
            assert!(report.0.contains_key(&key), "{key:?}");
        }
        for output in [format!("{report:?}"), manager.handoff_text()] {
            for private in [
                "SyntheticUser",
                "demo_12345",
                "synthetic-notes",
                "user-fixture",
            ] {
                assert!(!output.contains(private));
            }
        }
        assert!(project::read_json(&project.path)? == meta);
        Ok(())
    }
}

#[cfg(test)]
mod package_tests {
    use super::*;
    use crate::workshop::{
        credits::{Credit, RECORDS},
        privacy::{ACCOUNT, EVENTS, PATH, QUOTES, SECRET},
    };
    use std::fs;

    #[test]
    fn reviewed_zip_excludes_private_data_and_preserves_shared_font_rights() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let kit =
            Kit::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1"))?;
        let preset = presets::save_new(
            root,
            "Review fixture",
            &kit.defaults(false, "Fixture"),
            &kit,
        )?;
        let folder = preset.path.parent().unwrap();
        let mut data = project::read_json(&preset.path)?;
        data["custom"] = json!({"apiKey":"test_private_123","userName":"DemoUser","source":"C:\\Users\\DemoUser\\demo.png","retained":"Keep this"});
        data["settings"]["resonant_local_events_rows"] = json!("10-10|Secret event|#223344");
        project::write_json(&preset.path, &data)?;
        let settings_path = folder.join("settings.json");
        let mut settings = project::read_json(&settings_path)?;
        settings["assets"]
            .as_array_mut()
            .unwrap()
            .push(json!("extra/user-DemoUser.txt"));
        fs::create_dir_all(folder.join("assets/extra"))?;
        fs::write(
            folder.join("assets/extra/user-DemoUser.txt"),
            "Public line\napi_key=synthetic_123\nPath /home/DemoUser/local.txt\n",
        )?;
        project::write_json(&settings_path, &settings)?;
        project::write_json(
            &folder.join("quotes.json"),
            &json!([
                {"en":"Public line","source":"original"},
                {"en":"Private fixture line","source":"imported"},
                {"en":"Personal fixture line","source":"original","private":true}
            ]),
        )?;
        let notice = b"License fixture\nPreserve this entire text.\n";
        let license = "fonts/resonant_kit/Noto-Arabic-OFL.txt";
        fs::write(folder.join("assets").join(license), notice)?;
        fs::write(folder.join("QUOTE-CREDITS.txt"), "Quote notice fixture")?;
        fs::write(folder.join("CREDITS.txt"), "Manual credits survive")?;
        let before = fs::read(&preset.path)?;
        let mut review = ZipReview::open(&preset, true, root)?;
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                assert!(!review.show(ui));
            });
        });
        let package = &mut review.package;
        let archive = root.join("reviewed.zip");
        assert!(!package.ready() && package.write(&archive).is_err() && !archive.exists());
        for kind in [SECRET, PATH, EVENTS, QUOTES, ACCOUNT] {
            assert!(package.report.0.keys().any(|(_, k)| *k == kind), "{kind}");
        }
        assert!(package.report.0.contains_key(&("Filename", ACCOUNT)));
        let private = [
            "test_private_123",
            "DemoUser",
            "Secret event",
            "synthetic_123",
            "Private fixture line",
            "Personal fixture line",
        ];
        for value in private {
            assert!(!format!("{:?}", package.report).contains(value));
        }
        let fonts = [
            "fonts/resonant_kit/NotoKufiArabic-Regular.ttf",
            "fonts/resonant_kit/NotoSansArabic-Regular.ttf",
        ];
        assert!(package.credits.unknown() > 0);
        for font in fonts {
            let item = package.credits.entries.get_mut(font).unwrap();
            assert!(item.notice.contains(license));
            *item = Credit {
                creator: "Fixture artist".into(),
                source: "Fixture foundry".into(),
                license: "Shared license".into(),
                notice: format!("Required attribution line\nSee {license}"),
            };
        }
        click(&ctx, "Save credits beside Creator", |ui| {
            review.show(ui);
        });
        let mut review = ZipReview::open(&preset, true, root)?;
        click(&ctx, "Exclude findings and recheck", |ui| {
            review.show(ui);
        });
        let package = &mut review.package;
        assert_eq!(package.credits.entries[fonts[0]].creator, "Fixture artist");
        assert!(package.ready() && package.report.0.is_empty());
        package.write(&archive)?;
        assert!(package.write(&archive).is_err());
        package
            .credits
            .entries
            .get_mut(fonts[0])
            .unwrap()
            .creator
            .push('!');
        assert!(!package.ready());
        let imported = presets::import_zip(&archive, &root.join("imported"))?;
        let opened = presets::kit(&imported.path)?.unwrap();
        let dest = &opened.root;
        project::library::walk(dest, |path, meta| {
            if meta.is_file() {
                let content = fs::read_to_string(path).unwrap_or_default();
                for s in private {
                    assert!(
                        !path.strip_prefix(dest)?.to_string_lossy().contains(s)
                            && !content.contains(s)
                    );
                }
            }
            Ok(())
        })?;
        let saved = project::read_json(&imported.path)?;
        assert_eq!(saved["custom"]["retained"], "Keep this");
        assert_eq!(
            fs::read_to_string(dest.join("assets/extra/shared-1.txt"))?,
            "Public line\n"
        );
        assert_eq!(crate::quotes::read(&opened)?.len(), 1);
        assert_eq!(fs::read(dest.join("assets").join(license))?, notice);
        assert_eq!(
            fs::read_to_string(dest.join("CREDITS.txt"))?,
            "Manual credits survive"
        );
        assert_eq!(
            fs::read_to_string(dest.join("QUOTE-CREDITS.txt"))?,
            "Quote notice fixture"
        );
        let contents = fs::read_to_string(dest.join(GENERATED))?;
        for font in fonts {
            assert_eq!(contents.matches(font).count(), 1);
        }
        assert_eq!(contents.matches("Required attribution line").count(), 2);
        assert_eq!(contents.matches("Shared license").count(), 2);
        assert!(dest.join(RECORDS).exists());
        assert_eq!(fs::read(&preset.path)?, before);
        assert!(!folder.join(GENERATED).exists());
        let built = root.join("new-project");
        fs::create_dir_all(built.join("materials"))?;
        let path = project::new_scene(&built, "Fixture", 1280, 720, "preview.jpg", false)?;
        project::install_generated(&path, &opened, &opened, false)?;
        assert_eq!(fs::read_to_string(built.join(GENERATED))?, contents);
        assert_eq!(fs::read(built.join(license))?, notice);
        assert!(
            fs::read_to_string(built.join("QUOTE-CREDITS.txt"))?.contains("Quote notice fixture")
        );
        let scene = BuiltProject::open(path, &opened)?;
        let draft = Draft::open(&scene, root)?;
        let prep = Preparation::open(&scene, &draft, root)?;
        assert!(prep.render("Sample").text.contains("Fixture artist"));
        let mut kit_only = presets::Package::prepare(&imported.path, false)?;
        kit_only.rebuild()?;
        let bare = root.join("kit-only.zip");
        kit_only.write(&bare)?;
        let kit_only = presets::import_zip(&bare, &root.join("imported"))?;
        assert!(!kit_only.path.with_file_name("quotes.json").exists());
        assert!(kit_only.path.with_file_name("QUOTE-CREDITS.txt").exists());
        Ok(())
    }
}
