use super::*;
use crate::project::modules::{self, Difference, ModulePackage, ModuleUpgrade};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct ModuleTools {
    source: Option<Arc<Kit>>,
    selected: BTreeSet<String>,
    package: Option<ModulePackage>,
    upgrade: Option<ModuleUpgrade>,
    compare: Option<(String, String, Vec<Difference>)>,
}

fn choose_kit() -> Result<Option<Arc<Kit>>> {
    FileDialog::new()
        .set_title("Choose a kit folder")
        .pick_folder()
        .map(|path| {
            presets::kit(&path)?.ok_or_else(|| anyhow::anyhow!("Choose a full kit folder."))
        })
        .transpose()
}

fn label(kit: &Kit) -> String {
    kit.root
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into()
}

fn versions(ui: &mut Ui, kit: &Kit) {
    muted(
        ui,
        format!("Module manifest v{}", kit.composition.manifest.version),
    );
    for reason in kit.composition.issues.values() {
        ui.colored_label(pal().danger, reason);
    }
    for module in &kit.composition.manifest.modules {
        muted(
            ui,
            format!(
                "{} · v{} · Reader v{}+{}",
                module.name,
                module.version,
                module.minimum_reader_version,
                module.capabilities()
            ),
        );
    }
    if let Ok(preset) = project::read_json(&kit.root.join("preset.json"))
        && let Some(version) = preset["version"].as_u64() {
            muted(ui, format!("Full kit preset v{version}"));
        }
}

impl Creator {
    pub(super) fn module_tools(
        &mut self,
        ui: &mut Ui,
        active: &Arc<Kit>,
        project: Option<&BuiltProject>,
    ) {
        let mut tools = std::mem::take(&mut self.module_tools);
        let mut result = Ok(());
        ui.collapsing("Module packages and comparison", |ui| {
            result = (|| {
                ui.horizontal(|ui| -> Result<()> {
                    if ui.button(t("Choose source kit")).clicked()
                        && let Some(source) = choose_kit()?
                    {
                        tools.selected.clear();
                        tools.source = Some(source);
                    }
                    if tools.source.is_some() && ui.button(t("Use active kit")).clicked() {
                        tools.selected.clear();
                        tools.source = None;
                    }
                    Ok(())
                })
                .inner?;
                let source = tools.source.as_ref().unwrap_or(active);
                ui.label(label(source));
                versions(ui, source);
                if source.composition.issues.is_empty() && !source.composition.document.is_null() {
                    ui.collapsing("Choose modules to export", |ui| {
                        for module in &source.composition.manifest.modules {
                            let mut checked = tools.selected.contains(&module.id);
                            if ui.checkbox(&mut checked, &module.name).changed() {
                                if checked {
                                    tools.selected.insert(module.id.clone());
                                } else {
                                    tools.selected.remove(&module.id);
                                }
                            }
                        }
                    });
                    if ui
                        .add_enabled(
                            !tools.selected.is_empty(),
                            egui::Button::new(t("Export module package")),
                        )
                        .clicked()
                        && let Some(target) = FileDialog::new()
                            .set_title("Name the new package folder")
                            .set_file_name("module-package")
                            .save_file()
                    {
                        modules::export_modules(source, tools.selected.clone(), &target)?;
                        self.say(format!("Saved module package to {}", target.display()));
                    }
                }
                if ui.button(t("Compare active and source presets")).clicked() {
                    if let Some(other) = tools.source.clone() {
                        tools.compare = Some((
                            label(active),
                            label(&other),
                            modules::compare_kits(active, &other)?,
                        ));
                    } else if let Some(other) = choose_kit()? {
                        tools.compare = Some((
                            label(active),
                            label(&other),
                            modules::compare_kits(active, &other)?,
                        ));
                    }
                }
                if ui.button(t("Inspect module package")).clicked()
                    && let Some(folder) = FileDialog::new()
                        .set_title("Choose a module package folder")
                        .pick_folder()
                {
                    tools.upgrade = None;
                    tools.package = Some(ModulePackage::inspect(&folder)?);
                }
                if let Some(package) = &tools.package {
                    ui.separator();
                    ui.label(t("Package dry run"));
                    versions(ui, &package.kit);
                    ScrollArea::vertical()
                        .id_salt("package-files")
                        .max_height(140.0)
                        .show(ui, |ui| {
                            for file in &package.files {
                                ui.label(file);
                            }
                        });
                    if package.kit.composition.issues.is_empty() {
                        ui.collapsing("Affected property IDs", |ui| {
                            for key in package.kit.specs().keys() {
                                ui.label(key);
                            }
                        });
                        if active.composition.issues.is_empty()
                            && !active.composition.document.is_null()
                            && ui.button(t("Merge into a copy of the active kit")).clicked()
                            && let Some(target) = FileDialog::new()
                                .set_directory(&self.preset_dir)
                                .set_title("Name the merged kit folder")
                                .set_file_name("merged-kit")
                                .save_file()
                        {
                            package.merge_into(active, &target)?;
                            self.refresh_presets();
                            self.say(format!("Saved merged kit to {}", target.display()));
                        }
                        if ui.button(t("Import as a new kit")).clicked()
                            && let Some(target) = FileDialog::new()
                                .set_directory(&self.preset_dir)
                                .set_title("Name the new kit folder")
                                .set_file_name("imported-modules")
                                .save_file()
                        {
                            package.install_kit(&target)?;
                            self.refresh_presets();
                            self.say(format!("Imported module kit to {}", target.display()));
                        }
                        if let Some(project) = project {
                            for module in package
                                .kit
                                .composition
                                .manifest
                                .modules
                                .iter()
                                .filter(|module| package.requested.contains(&module.id))
                            {
                                if ui
                                    .button(format!("Prepare {} upgrade", module.name))
                                    .clicked()
                                {
                                    tools.upgrade = None;
                                    tools.upgrade = Some(ModuleUpgrade::prepare(
                                        project, active, package, &module.id,
                                    )?);
                                }
                            }
                        }
                    }
                }
                Ok(())
            })();
        });
        if let Some((left, right, changes)) = &tools.compare {
            let mut close = false;
            egui::Modal::new(Id::new("module-comparison")).show(ui.ctx(), |ui| {
                ui.set_width(690.0);
                ui.heading("Preset differences");
                ui.columns(2, |cols| {
                    cols[0].strong(left);
                    cols[1].strong(right);
                });
                if changes.is_empty() {
                    ui.label(t("No differences."));
                }
                ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                    for (group, overrides) in [
                        ("Kit defaults and contents", false),
                        ("Local overrides", true),
                    ] {
                        let group_changes = changes.iter().filter(|change| {
                            change.path.starts_with("Local overrides / ") == overrides
                        });
                        if group_changes.clone().count() == 0 {
                            continue;
                        }
                        ui.strong(group);
                        for change in group_changes {
                            ui.label(
                                change
                                    .path
                                    .strip_prefix("Local overrides / ")
                                    .unwrap_or(&change.path),
                            );
                            ui.columns(2, |cols| {
                                for (col, value) in
                                    cols.iter_mut().zip([&change.before, &change.after])
                                {
                                    let text = value
                                        .as_ref()
                                        .map(Value::to_string)
                                        .unwrap_or_else(|| "—".into());
                                    let short: String = text.chars().take(240).collect();
                                    col.label(if short.len() < text.len() {
                                        format!("{short}…")
                                    } else {
                                        short
                                    })
                                    .on_hover_text(text);
                                }
                            });
                        }
                    }
                });
                close = ui.button(t("Close")).clicked();
            });
            if close {
                tools.compare = None;
            }
        }
        if let Some(upgrade) = &tools.upgrade {
            let mut apply = false;
            let mut close = false;
            egui::Modal::new(Id::new("module-upgrade")).show(ui.ctx(), |ui| {
                ui.heading("Module upgrade dry run");
                ui.label(t("Close Wallpaper Engine’s editor before installing."));
                ScrollArea::vertical().max_height(340.0).show(ui, |ui| {
                    for line in &upgrade.summary {
                        ui.label(line);
                    }
                });
                ui.horizontal(|ui| {
                    close = ui.button(t("Cancel")).clicked();
                    apply = ui.button(t("Install upgrade")).clicked();
                });
            });
            if apply {
                match tools.upgrade.take().unwrap().install() {
                    Ok(Some(backup)) => self.say(format!(
                        "Module upgraded. Backup saved to {}",
                        backup.display()
                    )),
                    Ok(None) => self.say("Module is already current."),
                    Err(error) => self.fail(error),
                }
            } else if close {
                tools.upgrade = None;
            }
        }
        self.module_tools = tools;
        if let Err(error) = result {
            self.fail(error);
        }
    }
}
