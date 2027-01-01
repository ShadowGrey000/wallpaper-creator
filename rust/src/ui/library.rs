mod recovery;
use super::*;
use crate::{
    preview::LibraryThumbnail,
    project::library::{self, Entry, Library, relink},
};
use std::collections::{BTreeMap, HashMap};

type Discovery = (Vec<Entry>, Vec<String>);

#[derive(Default)]
pub(super) struct Panel {
    pub(super) open: bool,
    path: PathBuf,
    db: Library,
    rows: Vec<Entry>,
    issues: Vec<String>,
    load_error: Option<String>,
    scan: Option<Receiver<Discovery>>,
    thumbnails: HashMap<usize, LibraryThumbnail>,
    query: String,
    favorites: bool,
    recent: bool,
    collection: String,
    collection_name: String,
    selected: Option<PathBuf>,
    versions: Option<recovery::History>,
    bulk: recovery::Bulk,
    repair: Option<Repair>,
    undo: BTreeMap<PathBuf, Vec<relink::Undo>>,
}

struct Repair {
    project: PathBuf,
    missing: Vec<relink::Missing>,
    candidates: BTreeMap<String, Vec<relink::Candidate>>,
    choices: BTreeMap<String, relink::Selection>,
    scan: Option<Receiver<Result<BTreeMap<String, Vec<relink::Candidate>>>>>,
}

impl Panel {
    pub(super) fn load(path: PathBuf) -> Self {
        match Library::load(&path) {
            Ok(db) => Self {
                path,
                db,
                ..Self::default()
            },
            Err(error) => Self {
                path,
                load_error: Some(format!("{error:#}")),
                ..Self::default()
            },
        }
    }

    /// A new library lists the Wallpaper Engine projects folder without any setup.
    pub(super) fn start_with(&mut self, root: &Path) {
        if self.load_error.is_none()
            && !self.path.exists()
            && let Ok(root) = library::canonical(root)
        {
            self.db.roots.insert(root);
        }
    }

    pub(super) fn root_count(&self) -> usize {
        self.db.roots.len()
    }

    fn edit(&mut self, edit: impl FnOnce(&mut Library)) -> Result<()> {
        if let Some(error) = &self.load_error {
            anyhow::bail!("Cannot edit the library database: {error}");
        }
        let mut next = self.db.clone();
        edit(&mut next);
        next.save(&self.path)?;
        self.db = next;
        Ok(())
    }

    pub(super) fn record_open(&mut self, path: &Path) -> Result<()> {
        let mut next = self.db.clone();
        if self.load_error.is_none() && next.opened(path)? {
            next.save(&self.path)?;
            self.db = next;
        }
        Ok(())
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        let roots = self.db.roots.clone();
        let (send, receive) = mpsc::channel();
        self.scan = Some(receive);
        self.rows.clear();
        self.thumbnails.clear();
        self.issues.clear();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = send.send(library::discover(&roots));
            ctx.request_repaint();
        });
    }
}

impl Creator {
    #[cfg(test)]
    pub(super) fn library_add_root(&mut self, root: PathBuf, ctx: &egui::Context) -> Result<()> {
        self.library.edit(|db| {
            db.roots.insert(root);
        })?;
        self.library.refresh(ctx);
        Ok(())
    }

    pub(super) fn open_library(&mut self, ctx: &egui::Context) {
        self.library.open = true;
        self.library.refresh(ctx);
    }

    pub(super) fn open_library_project(&mut self, path: PathBuf) -> Result<()> {
        let project = BuiltProject::open(path, &self.kit)?;
        self.project_kit = Some(self.kit.clone());
        let recorded = self.library.record_open(&project.path);
        self.show_project(project);
        self.library.open = false;
        recorded
    }

    pub(super) fn start_relink(&mut self, path: PathBuf, ctx: &egui::Context) {
        match relink::missing(&path) {
            Ok(missing) => {
                if !self.library.open {
                    self.open_library(ctx);
                }
                self.library.repair = Some(Repair {
                    project: path,
                    missing,
                    candidates: Default::default(),
                    choices: Default::default(),
                    scan: None,
                });
            }
            Err(error) => self.fail(error),
        }
    }

    pub(super) fn library_ui(&mut self, ui: &mut Ui) {
        if let Some(repair) = self.library.repair.take() {
            ScrollArea::vertical()
                .id_salt("asset-relink")
                .show(ui, |ui| self.repair_ui(ui, repair));
            return;
        }
        let panel = &mut self.library;
        let context = ui.ctx().clone();
        let ctx = &context;
        let mut error = None;
        if panel.bulk.show(ui) {
            panel.refresh(ctx);
        }
        if let Some(versions) = &mut panel.versions
            && versions.show(ui)
        {
            panel.versions = None;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Back")).clicked() {
                panel.open = false;
            }
            if ui.button(t("Add folder…")).clicked()
                && let Some(path) = FileDialog::new()
                    .set_title("Choose a project library folder")
                    .pick_folder()
            {
                let result = library::canonical(&path).and_then(|path| {
                    panel.edit(|db| {
                        db.roots.insert(path);
                    })
                });
                match result {
                    Ok(()) => panel.refresh(ctx),
                    Err(err) => error = Some(err),
                }
            }
            if ui.button(t("Refresh")).clicked() {
                panel.refresh(ctx);
            }
            if panel.scan.is_some() {
                ui.spinner();
            }
        });
        if let Some(error) = &panel.load_error {
            ui.colored_label(pal().danger, error);
        }
        for root in panel.db.roots.clone() {
            let mut remove = false;
            ui.horizontal_wrapped(|ui| {
                ui.weak(shown(&root));
                remove = ui.small_button(t("Remove from library")).clicked();
            });
            if remove {
                match panel.edit(|db| {
                    db.roots.remove(&root);
                }) {
                    Ok(()) => panel.refresh(ctx),
                    Err(err) => error = Some(err),
                }
            }
        }
        if let Some(scan) = &panel.scan {
            match scan.try_recv() {
                Ok((rows, issues)) => {
                    panel.rows = rows;
                    panel.issues = issues;
                    panel.scan = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    panel.scan = None;
                    panel.issues.push("Project scan stopped.".into());
                }
                Err(mpsc::TryRecvError::Empty) => (),
            }
        }
        if !panel.issues.is_empty() {
            ui.collapsing(format!("Scan issues ({})", panel.issues.len()), |ui| {
                ScrollArea::vertical().max_height(100.).show(ui, |ui| {
                    for issue in &panel.issues {
                        ui.label(issue);
                    }
                });
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.add(
                theme::field(&mut panel.query)
                    .hint_text(t("Search title, tags, kit version or collection")),
            );
            ui.checkbox(&mut panel.favorites, t("Favorites"));
            ui.checkbox(&mut panel.recent, t("Recent"));
            ComboBox::from_id_salt("library-collection")
                .selected_text(if panel.collection.is_empty() {
                    "All collections"
                } else {
                    &panel.collection
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut panel.collection, String::new(), t("All collections"));
                    for name in panel.db.collections.keys() {
                        ui.selectable_value(&mut panel.collection, name.clone(), name);
                    }
                });
            ui.add(
                theme::field(&mut panel.collection_name)
                    .hint_text(t("New collection"))
                    .desired_width(140.),
            );
            if ui.button(t("Create collection")).clicked() {
                let name = panel.collection_name.trim().to_owned();
                if !name.is_empty() {
                    match panel.edit(|db| {
                        db.collections.entry(name).or_default();
                    }) {
                        Ok(()) => panel.collection_name.clear(),
                        Err(err) => error = Some(err),
                    }
                }
            }
        });
        let mut action = None;
        if let Some(path) = panel.selected.clone()
            && let Some(row) = panel.rows.iter().find(|row| row.path == path)
        {
            let title = row.title.clone();
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.strong(&title);
                if ui.button(t("Open project")).clicked() {
                    action = Some((path.clone(), Action::Open));
                }
                if ui.button(t("Open folder")).clicked() {
                    action = Some((path.clone(), Action::Folder));
                }
                if ui.button(t("Duplicate…")).clicked() {
                    action = Some((path.clone(), Action::Duplicate));
                }
                if ui.button(t("Version history…")).clicked() {
                    match recovery::History::open(path.clone()) {
                        Ok(versions) => panel.versions = Some(versions),
                        Err(err) => error = Some(err),
                    }
                }
                if ui.button(t("Relink assets…")).clicked() {
                    action = Some((path.clone(), Action::Relink));
                }
                if ui.button(t("Diagnostics & cleanup…")).clicked() {
                    action = Some((path.clone(), Action::Diagnostics(title.clone())));
                }
                let mut favorite = panel.db.favorite(&path);
                if ui.checkbox(&mut favorite, t("Favorite")).changed()
                    && let Err(err) = panel.edit(|db| db.set_favorite(path.clone(), favorite))
                {
                    error = Some(err);
                }
                ui.menu_button(t("Collections"), |ui| {
                    for (name, members) in panel.db.collections.clone() {
                        let mut member = members.contains(&path);
                        if ui.checkbox(&mut member, &name).changed()
                            && let Err(err) = panel.edit(|db| {
                                let members = db.collections.get_mut(&name).unwrap();
                                if member {
                                    members.insert(path.clone());
                                } else {
                                    members.remove(&path);
                                }
                            })
                        {
                            error = Some(err);
                        }
                    }
                    if panel.db.collections.is_empty() {
                        ui.weak(t("Create a collection to add this project."));
                    }
                });
            });
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    !panel.bulk.selected.is_empty(),
                    egui::Button::new(format!(
                        "Plan feature updates ({})",
                        panel.bulk.selected.len()
                    )),
                )
                .clicked()
                && let Some(path) = FileDialog::new()
                    .set_title("Choose the update preset kit")
                    .pick_folder()
            {
                match presets::kit(&path) {
                    Ok(Some(kit)) => panel.bulk.start(kit, ctx),
                    Ok(None) => error = Some(anyhow::anyhow!("Choose a full kit preset.")),
                    Err(err) => error = Some(err),
                }
            }
            if !panel.bulk.selected.is_empty() && ui.button(t("Clear update selection")).clicked() {
                panel.bulk.selected.clear();
            }
        });
        ui.separator();
        let visible = panel.db.visible(
            &panel.rows,
            &panel.query,
            panel.favorites,
            panel.recent,
            &panel.collection,
        );
        ui.weak(match visible.len() {
            1 => "1 project".into(),
            count => format!("{count} projects"),
        });
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, 75., visible.len(), |ui, range| {
                let indices = &visible[range];
                if panel.thumbnails.len() > 256 {
                    panel.thumbnails.retain(|index, _| indices.contains(index));
                }
                for (index, thumbnail) in &mut panel.thumbnails {
                    if !indices.contains(index) {
                        thumbnail.clear_hover();
                    }
                }
                for &index in indices {
                    let row = &panel.rows[index];
                    ui.horizontal(|ui| {
                        let mut checked = panel.bulk.selected.contains(&row.path);
                        if ui
                            .checkbox(&mut checked, "")
                            .on_hover_text(tip("Select for bulk feature update"))
                            .changed()
                        {
                            if checked {
                                panel.bulk.selected.insert(row.path.clone());
                            } else {
                                panel.bulk.selected.remove(&row.path);
                            }
                        }
                        panel.thumbnails.entry(index).or_default().show(
                            ui,
                            row.preview.as_deref(),
                            vec2(128., 72.),
                        );
                        ui.vertical(|ui| {
                            let label = if panel.db.favorite(&row.path) {
                                format!("★ {}", row.title)
                            } else {
                                row.title.clone()
                            };
                            let select = ui.selectable_label(
                                panel.selected.as_ref() == Some(&row.path),
                                label,
                            );
                            if select.clicked() {
                                panel.selected = Some(row.path.clone());
                            }
                            if select.double_clicked() {
                                action = Some((row.path.clone(), Action::Open));
                            }
                            if !row.kit_version.is_empty() {
                                ui.weak(format!("Kit {}", row.kit_version));
                            }
                            ui.add(
                                egui::Label::new(RichText::new(shown(row.path.parent().unwrap())).color(pal().muted))
                                    .truncate(),
                            );
                        });
                    });
                }
            });
        if let Some(error) = error {
            self.fail(error);
        }
        if let Some((path, action)) = action {
            let result = match action {
                Action::Open => self.open_library_project(path),
                Action::Folder => open::that(path.parent().unwrap()).map_err(Into::into),
                Action::Duplicate => {
                    if let Some(destination) = FileDialog::new()
                        .set_title("Choose a folder for the duplicate")
                        .pick_folder()
                    {
                        match library::duplicate(&path, &destination) {
                            Ok(copy) => {
                                self.library.refresh(ctx);
                                self.library.selected = Some(copy.clone());
                                match BuiltProject::open(copy.clone(), &self.kit) {
                                    Ok(_) => self.open_library_project(copy),
                                    Err(_) => {
                                        self.say(format!(
                                            "Duplicate saved to {}",
                                            copy.parent().unwrap().display()
                                        ));
                                        Ok(())
                                    }
                                }
                            }
                            Err(error) => Err(error),
                        }
                    } else {
                        Ok(())
                    }
                }
                Action::Relink => {
                    self.start_relink(path, ctx);
                    Ok(())
                }
                Action::Diagnostics(title) => {
                    self.library.open = false;
                    self.project_tools = Some(performance::ProjectTools::open(path, title));
                    Ok(())
                }
            };
            if let Err(error) = result {
                self.fail(error);
            }
        }
    }

    fn repair_ui(&mut self, ui: &mut Ui, mut repair: Repair) {
        ui.heading("Relink missing assets");
        ui.weak(repair.project.display().to_string());
        if ui.button(t("Cancel")).clicked() {
            return;
        }
        let mut refresh = false;
        if let Some(history) = self.library.undo.get_mut(&repair.project)
            && let Some(undo) = history.last_mut()
            && ui.button(t("Undo last relink")).clicked()
        {
            match undo.rollback() {
                Ok(()) => {
                    history.pop();
                    refresh = true;
                    self.say("Relinking rolled back.");
                }
                Err(error) => self.fail(error),
            }
        }
        if !repair.missing.is_empty()
            && ui.button(t("Search a folder for replacements…")).clicked()
            && let Some(root) = FileDialog::new()
                .set_title("Search for replacement assets")
                .pick_folder()
        {
            let (send, receive) = mpsc::channel();
            let missing = repair.missing.clone();
            let ctx = ui.ctx().clone();
            repair.scan = Some(receive);
            thread::spawn(move || {
                let _ = send.send(relink::suggest(&root, &missing));
                ctx.request_repaint();
            });
        }
        if let Some(scan) = &repair.scan {
            match scan.try_recv() {
                Ok(result) => {
                    match result {
                        Ok(candidates) => repair.candidates = candidates,
                        Err(error) => self.fail(error),
                    }
                    repair.scan = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => repair.scan = None,
                Err(mpsc::TryRecvError::Empty) => {
                    ui.spinner();
                }
            }
        }
        if repair.missing.is_empty() {
            ui.label(t("No missing project-relative assets found."));
        }
        for missing in &repair.missing {
            ui.separator();
            ui.strong(&missing.asset);
            ui.weak(
                missing
                    .documents
                    .iter()
                    .map(|doc| doc.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
            );
            if let Some(matches) = repair.candidates.get(&missing.asset) {
                for candidate in matches {
                    let matched = if candidate.hash_match {
                        "Hash match"
                    } else {
                        "Filename match"
                    };
                    if ui
                        .button(format!("{matched} · {}", candidate.path.display()))
                        .clicked()
                    {
                        match relink::Selection::preview(&candidate.path, &missing.asset) {
                            Ok(selection) => {
                                repair.choices.insert(missing.asset.clone(), selection);
                            }
                            Err(error) => self.fail(error),
                        }
                    }
                }
            }
            if ui.small_button(t("Choose replacement…")).clicked()
                && let Some(source) = FileDialog::new()
                    .set_title("Choose replacement asset")
                    .pick_file()
            {
                match relink::Selection::preview(&source, &missing.asset) {
                    Ok(selection) => {
                        repair.choices.insert(missing.asset.clone(), selection);
                    }
                    Err(error) => self.fail(error),
                }
            }
            if let Some(choice) = repair.choices.get(&missing.asset) {
                ui.label(format!("{} → {}", choice.source.display(), missing.asset));
                if ui.small_button(t("Clear selection")).clicked() {
                    repair.choices.remove(&missing.asset);
                }
            }
        }
        if !repair.choices.is_empty()
            && primary(ui, &format!("Apply {} replacements", repair.choices.len()))
        {
            match relink::apply(&repair.project, &repair.choices) {
                Ok(undo) => {
                    self.library
                        .undo
                        .entry(repair.project.clone())
                        .or_default()
                        .push(undo);
                    refresh = true;
                    self.say("Replacements installed. Undo is available in this session.");
                }
                Err(error) => self.fail(error),
            }
        }
        if refresh {
            let path = repair.project;
            if self
                .project
                .as_ref()
                .is_some_and(|project| project::same_folder(&project.path, &path))
            {
                self.poster = Some(Preview::new(None));
            }
            self.library.refresh(ui.ctx());
            self.start_relink(path, ui.ctx());
        } else {
            self.library.repair = Some(repair);
        }
    }
}

enum Action {
    Open,
    Folder,
    Duplicate,
    Relink,
    Diagnostics(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn copied_project_enters_workshop_manager_from_library_open() -> Result<()> {
        let scratch = tempfile::tempdir()?;
        let root = scratch.path();
        let source = root.join("original");
        fs::create_dir(&source)?;
        let metadata = source.join("project.json");
        project::write_json(
            &metadata,
            &json!({
                "title":"Library fixture", "type":"scene", "file":"scene.json", "preview":"preview.jpg",
                "workshopid":"123", "wallpaperCreatorModules":[], "general":{"properties":{}}
            }),
        )?;
        project::write_json(&source.join("scene.json"), &json!({ "objects":[] }))?;
        let copy = library::duplicate(&metadata, root)?;
        let kit = Arc::new(Kit::load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1"),
        )?);
        let mut creator = Creator::with_engine(root.to_owned(), kit, None);
        creator.library.edit(|db| {
            db.roots.insert(library::canonical(root).unwrap());
        })?;
        creator.open_library_project(copy.clone())?;
        let active = creator.project.clone().unwrap();
        assert_eq!(active.path, copy);
        creator.open_workshop(&active);
        let manager = creator
            .workshop
            .take()
            .expect("copy opens in Workshop Manager");
        let ctx = egui::Context::default();
        let mut manager = Some(manager);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                creator.workshop_ui(ui, ctx, manager.take().unwrap());
            });
        });
        assert!(creator.workshop.is_some());
        assert_eq!(project::read_json(&metadata)?["workshopid"], "123");
        Ok(())
    }
}
