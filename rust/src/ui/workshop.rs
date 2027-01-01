use super::*;
use crate::workshop::{Draft, Fitted, VISIBILITY, fit, handoff, validate_image};
mod preparation;
pub(super) use preparation::ZipReview;

pub(super) struct Manager {
    tools: preparation::Tools,
    draft: Draft,
    preview: Preview,
    fitted: Option<Fitted>,
    image_check: Result<&'static str>,
    confirmed: bool,
    discard: bool,
    pub(super) watching: bool,
}

impl Manager {
    fn unsaved(&self) -> bool {
        self.draft.dirty() || self.tools.prep.dirty()
    }

    pub(super) fn ask_before_closing(&mut self) -> bool {
        let ask = self.unsaved() && !self.discard;
        self.discard |= ask;
        ask
    }
}

impl Manager {
    pub(super) fn use_fitted(&mut self, image: Fitted) {
        self.replace(Some(image.path.clone()));
        self.fitted = Some(image);
    }
    fn replace(&mut self, path: Option<PathBuf>) {
        self.tools.report = None;
        self.fitted = None;
        self.draft.replacement = path;
        self.image_check = validate_image(self.draft.image());
        self.preview = Preview::new(None);
        self.confirmed = false;
    }

    fn notes_actions(&self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if !self.draft.details.notes.is_empty() && ui.button(t("Copy change notes")).clicked() {
                ui.ctx().copy_text(self.draft.details.notes.clone());
            }
            if let Some(id) = self.draft.id() {
                ui.hyperlink_to(
                    "Steam change notes",
                    format!("https://steamcommunity.com/sharedfiles/filedetails/changelog/{id}"),
                );
            }
        });
    }

    pub(super) fn instructions(&self, ui: &mut Ui) {
        card(ui, |ui| {
            section(ui, "Continue in Wallpaper Editor");
            ui.label(format!(
                "{}   ·   Workshop #{}",
                crate::workshop::privacy::masked(&self.draft.details.title),
                self.draft.id().unwrap_or_default()
            ));
            if ui.button(t("Copy project title")).clicked() {
                ui.ctx().copy_text(self.draft.details.title.clone());
            }
            ui.separator();
            ui.label(paragraph(ui, "1. In Wallpaper Engine, choose Wallpaper Editor and open the saved project. Reload it if it was already open."));
            ui.label(paragraph(ui, "2. Choose Workshop → Share Wallpaper on Workshop if the dialog doesn’t open automatically."));
            ui.label(paragraph(ui, "3. Verify the listing and visibility. Only confirm Publish update when you’re ready."));
            ui.colored_label(
                pal().accent,
                t("If the button says Publish, close the dialog to avoid creating a duplicate."),
            );
            ui.separator();
            self.handoff_preview(ui);
            self.notes_actions(ui);
            muted(
                ui,
                "The status bar follows the English editor when Windows can read its controls. Otherwise, check progress in the editor. Stopping monitoring leaves Wallpaper Engine running.",
            );
        });
    }
}

impl Creator {
    pub(super) fn open_workshop(&mut self, project: &BuiltProject) {
        match Draft::open(project, self.creation_path.parent().unwrap()) {
            Ok(draft) => {
                let tools = match preparation::Tools::open(
                    project,
                    &draft,
                    self.creation_path.parent().unwrap(),
                ) {
                    Ok(tools) => tools,
                    Err(_) => {
                        self.fail(anyhow::anyhow!("Could not open release drafts. Check local notes, project and credit files."));
                        return;
                    }
                };
                self.workshop = Some(Manager {
                    tools,
                    image_check: validate_image(draft.image()),
                    draft,
                    fitted: None,
                    preview: Preview::new(None),
                    confirmed: false,
                    discard: false,
                    watching: false,
                });
                self.say("Close this project in Wallpaper Editor before saving local changes.");
            }
            Err(error) => self.fail(error),
        }
    }

    pub(super) fn workshop_ui(&mut self, ui: &mut Ui, ctx: &egui::Context, mut manager: Manager) {
        manager.watching = false;
        let mut close = false;
        let id = manager.draft.id();
        let path = self.project.as_ref().unwrap().path.clone();
        let installed = self
            .editor_root
            .as_ref()
            .is_some_and(|root| project::in_editor(&path, root));
        ui.horizontal_wrapped(|ui|{
            if ui.button(t("Back")).clicked(){
                manager.discard=manager.unsaved();
                close=!manager.discard;
            }
            if manager.discard {
                ui.label(t("Discard unsaved changes?"));
                if ui.button(t("Discard")).clicked(){close=true;}
                if ui.button(t("Keep editing")).clicked(){manager.discard=false;}
            }else if let Some(id)=id {
                ui.colored_label(pal().accent,format!("Workshop #{id}"));
                ui.hyperlink_to("View listing",format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}"));
            }else{
                muted(ui,"Not linked to a Workshop item yet. Publish it once from Wallpaper Editor, or open the original published project to update it.");
            }
        });
        if close {
            self.say("Workshop Manager closed.");
            return;
        }
        muted(ui, "Local Workshop drafts · No upload during preparation");
        ui.add_space(6.);
        ui.columns(2, |cols| {
            card(&mut cols[0],|ui|{
                section(ui,"Listing details");
                let details=&mut manager.draft.details;
                ui.label(t("Title"));
                if ui.add(theme::field(&mut details.title).desired_width(f32::INFINITY).char_limit(128)).changed() {manager.tools.report=None;}
                ui.label(t("Description"));
                if ui.add(TextEdit::multiline(&mut details.description).desired_rows(5).desired_width(f32::INFINITY)).changed() {manager.tools.report=None;}
                ui.label(t("Visibility"));
                ui.horizontal_wrapped(|ui|{
                    for (key,label) in VISIBILITY{
                        ui.selectable_value(&mut details.visibility,key.into(),label);
                    }
                });
                {
                    ui.separator();
                    section(ui,"Change notes");
                    if ui.add(TextEdit::multiline(&mut details.notes).desired_rows(3).desired_width(f32::INFINITY).hint_text(t("What changed for subscribers?"))).changed() {manager.tools.report=None;}
                    manager.notes_actions(ui);
                    muted(ui,"Saved beside Creator. Copy these to Steam separately after the update.");
                }
            });
            card(&mut cols[1],|ui|{
                section(ui,"Workshop thumbnail");
                manager.preview.show(ui,manager.draft.image(),185.);
                if let Err(error)=&manager.image_check {
                    ui.colored_label(pal().warning,error.to_string());
                }else if let Ok(meta)=manager.draft.image().metadata(){
                    muted(ui, format!("{} KB  ·  Ready for Workshop",meta.len().div_ceil(1024)));
                }
                ui.horizontal_wrapped(|ui|{
                    if ui.button(t("Choose image")).clicked() && let Some(file)=FileDialog::new()
                        .add_filter("Thumbnail",&["jpg","jpeg","png","gif"]).pick_file(){
                        manager.replace(Some(file));
                    }
                    if ui.button(t("Fit for Workshop")).on_hover_text(tip("Center crop a copy and resize to 256 × 256 or smaller. GIFs may lose frames and colors.")).clicked(){
                        let input=manager.draft.image().to_path_buf();
                        self.spawn("Fitting a copy of the thumbnail…",move |cancel,_,_|Ok(Event::Fitted(fit(&input,cancel)?)),ctx);
                    }
                    if manager.draft.replacement.is_some() && ui.button(t("Reset")).clicked(){manager.replace(None);}
                });
                muted(ui,"Square JPEG or GIF, up to 256 × 256 and 1 MB. Fit for Workshop crops a copy.");
                ui.separator();
                if let Err(error)=manager.draft.validate(){
                    ui.colored_label(pal().danger,error.to_string());
                }
                let save_ok=manager.draft.dirty() && manager.draft.validate().is_ok() && (manager.draft.replacement.is_none() || manager.image_check.is_ok());
                if ui.add_enabled(save_ok,egui::Button::new(t("Save locally"))).clicked(){
                    match manager.draft.save(){
                        Ok(backup)=>{
                            let project=self.project.as_mut().unwrap();
                            project.title=manager.draft.details.title.clone();
                            project.preview=manager.draft.preview.clone();
                            manager.fitted=None;
                            manager.tools.report=None;
                            manager.discard=false;
                            manager.confirmed=false;
                            self.poster=Some(Preview::new(None));
                            self.say(match backup{
                                Some(path)=>format!("Saved locally. Previous project.json backed up in {}",path.display()),
                                None=>"Saved change notes locally.".to_owned(),
                            });
                        }
                        Err(e)=>self.fail(e),
                    }
                }
                muted(ui,"Close the project in Wallpaper Editor before saving. Local changes won’t reach subscribers until published.");
            });
        });
        ui.add_space(8.);
        manager.preparation(ui);
        card(ui, |ui| {
            section(ui, "Update existing item");
            ui.collapsing("Handoff preview", |ui| manager.handoff_preview(ui));
            if manager.draft.dirty() {
                manager.confirmed = false;
            }
            if id.is_none() {
                muted(
                    ui,
                    "Updates require a linked project. First-time publishing is available in Wallpaper Editor.",
                );
            } else if !installed {
                muted(
                    ui,
                    "Open the project from Wallpaper Engine’s editor folder. For external projects, use Add to editor on the home screen first.",
                );
            } else if manager.draft.dirty() {
                muted(ui, "Save locally before continuing to Wallpaper Editor.");
            } else {
                ui.checkbox(
                    &mut manager.confirmed,
                    t("I checked the linked listing and closed this project in Wallpaper Editor."),
                );
            }
            let enabled = installed
                && id.is_some()
                && manager.confirmed
                && !manager.draft.dirty()
                && manager.image_check.is_ok()
                && manager.draft.validate().is_ok();
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled_ui(enabled, |ui| primary(ui, "Publish update…"))
                    .inner
                {
                    match manager.draft.ready() {
                        Err(e) => self.fail(e),
                        Ok(_) => {
                            let root = self.engine.clone().unwrap();
                            let title = manager.draft.details.title.clone();
                            manager.confirmed = false;
                            manager.watching = true;
                            self.spawn(
                                "Opening Wallpaper Engine for review…",
                                move |cancel, tx, ctx| {
                                    handoff(&root, &title, cancel, |message, fraction| {
                                        let _ = tx.send(Event::EditorStatus(
                                            message.to_owned(),
                                            fraction,
                                        ));
                                        ctx.request_repaint();
                                    })
                                    .map(Event::Done)
                                },
                                ctx,
                            );
                        }
                    }
                }
                muted(
                    ui,
                    "Opens Wallpaper Engine for review. You confirm the upload in the editor.",
                );
            });
        });
        self.workshop = Some(manager);
    }
}
