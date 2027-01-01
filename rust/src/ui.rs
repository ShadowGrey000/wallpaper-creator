mod assist;
mod batch;
mod extras;
mod home;
mod language;
mod live_weather;
mod library;
mod delivery;
mod editor;
mod displays;
mod module_tools;
mod palette;
mod performance;
mod picture;
mod studio;
mod theme;
#[cfg(test)]
mod tour;
mod workshop;
use crate::{
    creation, engine,
    keyframes::KeyframeTimeline,
    media::{self, Audio, Choice, Codec, Device, Encode, Hardware, Rate, Source, ThumbnailMode},
    presets::{self, Preset},
    preview::Preview,
    project::{self, BuiltProject, Kit, Values},
};
use anyhow::Result;
use language::{heading, paragraph, t, tip};
use theme::{card, danger, fold, muted, pal, primary, section, shown, title};
use eframe::egui::{
    self, Align, Color32, ComboBox, FontData, FontDefinitions, FontFamily, Frame, Grid, Id, Layout,
    Margin, RichText, ScrollArea, TextEdit, Ui, Vec2, vec2,
};
use rfd::FileDialog;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

/// Opens the window, optionally with files dropped on the app's icon.
pub fn launch(base: PathBuf, kit: Arc<Kit>, files: Vec<PathBuf>) -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 850.0])
            .with_min_inner_size([760.0, 530.0])
            .with_icon(Arc::new(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
                    .expect("The bundled icon is a valid PNG"),
            ))
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "Wallpaper Creator",
        options,
        Box::new(move |cc| {
            theme::setup(&cc.egui_ctx, Some(&kit));
            let mut app = Creator::new(base, kit);
            theme::select(&cc.egui_ctx, &app.prefs.theme);
            cc.egui_ctx.set_zoom_factor(app.prefs.zoom);
            app.accept_drop(files, &cc.egui_ctx);
            Ok(Box::new(app))
        }),
    )
    .map_err(|error| anyhow::anyhow!("{error}"))
}

const VIDEOS: [&str; 10] =
    ["mp4", "mkv", "webm", "mov", "m4v", "avi", "wmv", "mpeg", "mpg", "ts"];

fn source_dialog(title: &str) -> FileDialog {
    let pictures = media::stills::EXTENSIONS;
    FileDialog::new()
        .set_title(title)
        .add_filter("Videos and pictures", &[VIDEOS.as_slice(), &pictures].concat())
        .add_filter("Video", &VIDEOS)
        .add_filter("Picture", &pictures)
}

enum Event {
    BatchIntake(Vec<creation::batch::Intake>, Hardware),
    BatchHardware(Hardware),
    BatchProgress(u64, String, f32, Instant),
    BatchResult(u64, std::result::Result<PathBuf, String>),
    Fitted(crate::workshop::Fitted),
    EditorStatus(String, Option<f32>),
    Ready(PathBuf, Source, Hardware, Result<(), String>),
    Compression(Box<crate::preview::CompressionPlayback>),
    Progress(String, f32),
    Built(BuiltProject, Arc<Kit>),
    BuiltApplied(BuiltProject, Arc<Kit>, Result<String>),
    Updated(BuiltProject, Arc<Kit>, Option<PathBuf>),
    Benchmark(String),
    Compatibility(std::result::Result<project::performance::Compatibility, String>),
    Retry(Box<Setup>, String),
    Done(String),
    ExtrasSaved(String),
    Diagnostics(String),
    FfmpegReady,
    Upscaled(PathBuf, Box<Source>),
    Failed(String),
}

struct Job {
    name: String,
    started: Instant,
    events: Receiver<Event>,
    cancel: Arc<AtomicBool>,
    fraction: Option<f32>,
}

struct Setup {
    path: PathBuf,
    source: Source,
    options: Encode,
    preview: Option<Preview>,
    comparison: picture::Comparison,
    looping: picture::LoopControls,
    framing: picture::FramingControls,
    perf: performance::SetupState,
    previous_codec: Codec,
    page: studio::Page,
    folder: PathBuf,
    control: bool,
    apply: bool,
}

impl Setup {
    fn prepared(&self) -> Encode {
        self.options.prepared()
    }
}


struct Settings {
    package: Option<workshop::ZipReview>,
    project: Option<BuiltProject>,
    kit: Arc<Kit>,
    bundle: Option<String>,
    module_removal: Option<String>,
    specs: Values,
    values: Values,
    saved: Values,
    saved_kit: Arc<Kit>,
    discard: bool,
    defaults: Values,
    control: bool,
    query: String,
    category: Option<String>,
    visual: bool,
    editor: editor::VisualEditor,
    video_path: Option<PathBuf>,
    palette: palette::Tool,
}

impl Settings {
    /// Rows fill in a missing value when they are drawn, which is not an edit.
    fn dirty(&self) -> bool {
        self.editor.history.is_dirty()
            || self.kit.root != self.saved_kit.root
            || self.kit.composition.selected != self.saved_kit.composition.selected
            || self.values.iter().any(|(key, value)| match self.saved.get(key) {
                Some(saved) => saved != value,
                None => self.specs.get(key).is_none_or(|spec| spec["value"] != *value),
            })
    }
}

#[derive(Default)]
struct QuoteBrowser {
    root: PathBuf,
    rows: Vec<crate::quotes::Quote>,
    prefs: crate::quotes::QuotePrefs,
    new_collection: String,
    error: Option<String>,
    save_error: Option<String>,
    search: String,
    excluded: bool,
    filter: (String, String, String, String, bool, String, bool),
    counted: (usize, usize),
    results: Vec<usize>,
    available: usize,
    page: usize,
}

const QUOTE_PAGE: usize = 4;

impl QuoteBrowser {
    fn sync_prefs(&mut self, settings: &mut Settings) {
        self.save_error = crate::quotes::write_prefs(&settings.kit, &self.prefs)
            .err()
            .map(|error| format!("Quote choices could not be saved: {error:#}"));
        settings.values.insert(
            "resonant_quote_favorites".into(),
            Value::String(crate::quotes::format_id_list(&self.prefs.favorites)),
        );
        settings.values.insert(
            "resonant_quote_exclusions".into(),
            Value::String(crate::quotes::format_id_list(&self.prefs.exclusions)),
        );
        settings.values.insert(
            "resonant_quote_collections".into(),
            Value::String(crate::quotes::format_collections(&self.prefs.collections)),
        );
    }

    fn show(&mut self, ui: &mut Ui, settings: &mut Settings) {
        if self.root != settings.kit.root {
            *self = Self {
                root: settings.kit.root.clone(),
                ..Default::default()
            };
            match crate::quotes::read(&settings.kit) {
                Ok(data) => {
                    self.rows = data;
                    self.prefs = crate::quotes::read_prefs(&settings.kit);
                }
                Err(err) => self.error = Some(format!("{err:#}")),
            }
        }
        if let Some(message) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, message);
            return;
        }
        if let Some(message) = &self.save_error {
            danger(ui, message);
        }
        let string = |key: &str| {
            settings
                .values
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("all")
                .to_owned()
        };
        let source = string("resonant_quote_source");
        let category = string("resonant_quote_category");
        let language = string("resonant_quote_language");
        let dual_fallback = string("resonant_quote_dual_fallback");
        let favorites_only = settings
            .values
            .get("resonant_quote_favorites_only")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let arabic = language == "arabic";
        let dual = language == "dual";
        ui.horizontal_wrapped(|ui| {
            ui.add(
                theme::field(&mut self.search)
                    .hint_text(t("Find text or author in preview"))
                    .desired_width(240.0),
            );
            if !self.search.is_empty() && ui.button(t("Clear")).clicked() {
                self.search.clear();
            }
            ui.add(
                theme::field(&mut self.new_collection)
                    .hint_text(t("Collection tag (for +Tag)"))
                    .desired_width(160.0),
            );
            ui.checkbox(&mut self.excluded, t("Show excluded"))
                .on_hover_text(tip("Lists the quotes you excluded, so you can restore them."));
        });
        let filter = (
            source,
            category,
            language.clone(),
            self.search.trim().to_lowercase(),
            favorites_only,
            dual_fallback.clone(),
            self.excluded,
        );
        let counted = (self.prefs.favorites.len(), self.prefs.exclusions.len());
        if self.filter != filter || self.counted != counted {
            // Starring or excluding a quote keeps your place in the list.
            if self.filter != filter {
                self.page = 0;
            }
            self.filter = filter;
            self.counted = counted;
            self.available = 0;
            self.results.clear();
            let (source, category, _, query, fav_only, fallback, excluded) = &self.filter;
            for (i, q) in self.rows.iter().enumerate() {
                if self.prefs.exclusions.contains(&q.id) != *excluded {
                    continue;
                }
                if *fav_only && !*excluded && !self.prefs.favorites.contains(&q.id) {
                    continue;
                }
                if category != "all" && q.category != *category {
                    continue;
                }
                if source == "bilingual" {
                    if q.en.is_empty() || q.ar.is_empty() {
                        continue;
                    }
                } else if source != "all" && q.source != *source {
                    continue;
                }
                let lang_ok = if dual {
                    if fallback == "paired-only" {
                        !q.en.is_empty() && !q.ar.is_empty()
                    } else {
                        !q.en.is_empty() || !q.ar.is_empty()
                    }
                } else if arabic {
                    !q.ar.is_empty()
                } else {
                    !q.en.is_empty()
                };
                if !lang_ok {
                    continue;
                }
                self.available += 1;
                if query.is_empty()
                    || [&q.en, &q.ar, &q.author, &q.id]
                        .iter()
                        .any(|s| s.to_lowercase().contains(query))
                {
                    self.results.push(i);
                }
            }
            self.page = self.page.min(self.results.len().saturating_sub(1) / QUOTE_PAGE);
        }
        ui.label(
            RichText::new(format!(
                "{} offline  ·  {} eligible  ·  {} favorites  ·  {} excluded  ·  {} preview matches",
                self.rows.len(),
                self.available,
                self.prefs.favorites.len(),
                self.prefs.exclusions.len(),
                self.results.len()
            ))
            .color(pal().accent),
        );
        if self.available == 0 && self.excluded {
            muted(ui, "No excluded quotes match this selection.");
        } else if self.available == 0 {
            ui.colored_label(pal().danger, t("No quotes for this selection. The title will stay visible. Try All or another language."));
        } else if !self.results.is_empty() {
            let pages = self.results.len().div_ceil(QUOTE_PAGE);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(self.page > 0, egui::Button::new(t("Previous")))
                    .clicked()
                {
                    self.page -= 1;
                }
                ui.label(format!("Page {} of {pages}", self.page + 1));
                if ui
                    .add_enabled(self.page + 1 < pages, egui::Button::new(t("Next")))
                    .clicked()
                {
                    self.page += 1;
                }
            });
            let mut prefs_dirty = false;
            let page_indices: Vec<usize> = self
                .results
                .iter()
                .skip(self.page * QUOTE_PAGE)
                .take(QUOTE_PAGE)
                .copied()
                .collect();
            for i in page_indices {
                let q = &self.rows[i];
                let id = q.id.clone();
                ui.separator();
                let quote = if arabic || q.en.is_empty() { &q.ar } else { &q.en };
                ui.label(paragraph(ui, quote));
                if !q.ar.is_empty() && !q.en.is_empty() {
                    muted(ui, if arabic { &q.en } else { &q.ar });
                }
                ui.horizontal_wrapped(|ui| {
                    muted(
                        ui,
                        format!(
                            "{}  ·  {}  ·  {}  ·  {}",
                            if q.author.is_empty() {
                                "Uncredited"
                            } else {
                                &q.author
                            },
                            q.category,
                            q.source,
                            id
                        ),
                    );
                    let is_fav = self.prefs.favorites.contains(&id);
                    if ui.small_button(t(if is_fav { "★ Fav" } else { "☆ Fav" })).clicked() {
                        if is_fav {
                            self.prefs.favorites.remove(&id);
                        } else {
                            self.prefs.favorites.insert(id.clone());
                        }
                        prefs_dirty = true;
                    }
                    let is_exc = self.prefs.exclusions.contains(&id);
                    if ui.small_button(t(if is_exc { "Restore" } else { "Exclude" })).clicked() {
                        if is_exc {
                            self.prefs.exclusions.remove(&id);
                        } else {
                            self.prefs.exclusions.insert(id.clone());
                        }
                        prefs_dirty = true;
                    }
                    let tag = self.new_collection.trim().to_owned();
                    if !tag.is_empty() && ui.small_button(format!("+{tag}")).clicked() {
                        self.prefs
                            .collections
                            .entry(tag)
                            .or_default()
                            .insert(id.clone());
                        prefs_dirty = true;
                    }
                });
            }
            if prefs_dirty {
                self.sync_prefs(settings);
            }
        }
    }
}

struct Creator {
    prefs: theme::Preferences,
    prefs_path: Option<PathBuf>,
    gallery: home::Gallery,
    displays: displays::Panel,
    batch: batch::Panel,
    library: library::Panel,
    creations: creation::Library,
    creation_path: PathBuf,
    creation_name: String,
    creation_error: Option<String>,
    previous_draft: Option<(usize, Values, Option<(String, Arc<Kit>)>)>,
    feature_source: Option<PathBuf>,
    module_tools: module_tools::ModuleTools,
    quote_browser: QuoteBrowser,
    kit: Arc<Kit>,
    engine: Option<PathBuf>,
    editor_root: Option<PathBuf>,
    output: PathBuf,
    preset_dir: PathBuf,
    presets: Vec<Preset>,
    selected: Option<PathBuf>,
    preset_name: String,
    scanned: Instant,
    drafts: [Values; 2],
    draft_kits: [Option<(String, Arc<Kit>)>; 2],
    draft_keyframes: [KeyframeTimeline; 2],
    project: Option<BuiltProject>,
    project_kit: Option<Arc<Kit>>,
    poster: Option<Preview>,
    setup: Option<Setup>,
    settings: Option<Settings>,
    workshop: Option<workshop::Manager>,
    project_tools: Option<performance::ProjectTools>,
    extras: Option<extras::Extras>,
    picture: Option<assist::PictureSetup>,
    updates: assist::Updates,
    weather: live_weather::Panel,
    ffmpeg_missing: bool,
    check_on_start: bool,
    copy_text: Option<String>,
    detail: crate::ai::Detail,
    hardware: Hardware,
    device: Device,
    control: bool,
    apply_after: bool,
    job: Option<Job>,
    status: String,
    error: bool,
}

impl Creator {
    fn new(base: PathBuf, kit: Arc<Kit>) -> Self {
        let engine = engine::find(&base);
        let queue_root = std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("XDG_DATA_HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| base.clone())
            .join("Wallpaper Creator");
        let mut app = Self::with_engine(base, kit, engine);
        app.batch = batch::Panel::load(queue_root.join("batch-queue.json"), &app.preset_dir);
        app.library = library::Panel::load(queue_root.join("project-library.json"));
        if let Some(root) = &app.editor_root {
            app.library.start_with(root);
        }
        let prefs = queue_root.join("preferences.json");
        app.prefs = theme::Preferences::load(&prefs);
        app.prefs_path = Some(prefs);
        app.ffmpeg_missing = !media::ffmpeg_ready();
        language::use_arabic(app.prefs.arabic);
        app.check_on_start = app.prefs.check_updates;
        if app.batch.open {
            app.open_batch();
        }
        app
    }

    fn with_engine(base: PathBuf, kit: Arc<Kit>, engine: Option<PathBuf>) -> Self {
        let editor_root = engine.as_ref().map(|root| root.join("projects/myprojects"));
        let output = editor_root.clone().unwrap_or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(|home| PathBuf::from(home).join("Documents"))
                .filter(|dir| dir.is_dir())
                .unwrap_or_else(|| base.clone())
        });
        let creation_path = base.join("creation-presets.json");
        let (creations, creation_error) = match creation::Library::load(&creation_path) {
            Ok(lib) => (lib, None),
            Err(err) => (
                Default::default(),
                Some(format!("Cannot load creation-presets.json: {err:#}")),
            ),
        };
        let mut app = Self {
            prefs: Default::default(),
            prefs_path: None,
            gallery: Default::default(),
            displays: displays::Panel::new(&base),
            #[cfg(test)]
            library: library::Panel::load(base.join("project-library.json")),
            #[cfg(not(test))]
            library: Default::default(),
            #[cfg(test)]
            batch: batch::Panel::load(base.join("batch-queue.json"), &base.join("presets")),
            #[cfg(not(test))]
            batch: Default::default(),
            creation_name: creations.active.clone().unwrap_or_default(),
            creations,
            creation_path,
            creation_error,
            previous_draft: None,
            feature_source: None,
            module_tools: Default::default(),
            quote_browser: Default::default(),
            kit,
            engine,
            editor_root,
            output,
            preset_dir: base.join("presets"),
            presets: Vec::new(),
            selected: None,
            preset_name: String::new(),
            scanned: Instant::now(),
            drafts: [Values::new(), Values::new()],
            draft_kits: [None, None],
            draft_keyframes: Default::default(),
            project: None,
            project_kit: None,
            poster: None,
            setup: None,
            settings: None,
            workshop: None,
            project_tools: None,
            extras: None,
            picture: None,
            updates: Default::default(),
            weather: Default::default(),
            ffmpeg_missing: false,
            check_on_start: false,
            copy_text: None,
            detail: Default::default(),
            hardware: Hardware::new(),
            device: Device::Cpu,
            control: true,
            apply_after: false,
            job: None,
            status: "Ready for a video".into(),
            error: false,
        };
        app.refresh_presets();
        app.feature_source = app
            .presets
            .iter()
            .find(|p| p.bundled && p.path.parent() == Some(app.kit.root.as_path()))
            .map(|p| p.path.clone());
        app
    }

    fn say(&mut self, message: impl Into<String>) {
        self.status = message.into();
        self.error = false;
    }

    fn fail(&mut self, error: anyhow::Error) {
        self.status = format!("{error:#}");
        self.error = true;
        crate::support::log("ERROR", &self.status);
    }

    fn refresh_presets(&mut self) {
        self.scanned = Instant::now();
        match presets::list(&self.preset_dir) {
            Ok(entries) => {
                if self.feature_source.as_ref().is_some_and(|path| {
                    !entries
                        .iter()
                        .any(|entry| entry.bundled && entry.path == *path)
                }) {
                    self.feature_source = None;
                }
                if self
                    .selected
                    .as_ref()
                    .is_some_and(|path| !entries.iter().any(|entry| entry.path == *path))
                {
                    self.selected = None;
                }
                self.presets = entries;
            }
            Err(error) => self.fail(error),
        }
    }

    fn spawn(
        &mut self,
        message: &str,
        task: impl FnOnce(&AtomicBool, &Sender<Event>, &egui::Context) -> Result<Event> + Send + 'static,
        ctx: &egui::Context,
    ) {
        let (sender, events) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.job = Some(Job {
            name: message.into(),
            started: Instant::now(),
            events,
            cancel: cancel.clone(),
            fraction: None,
        });
        self.say(message);
        let ctx = ctx.clone();
        thread::spawn(move || {
            let outcome = task(&cancel, &sender, &ctx)
                .unwrap_or_else(|error| Event::Failed(format!("{error:#}")));
            let _ = sender.send(outcome);
            ctx.request_repaint();
        });
    }

    fn choose_video(&mut self, ctx: &egui::Context) {
        if let Some(file) = source_dialog("Choose a wallpaper video or picture").pick_file() {
            self.open_source(file, ctx);
        }
    }

    /// Shows the open screen's discard prompt. Returns false when nothing would be
    /// lost or the prompt is already up, so closing twice always works.
    fn ask_before_closing(&mut self) -> bool {
        if let Some(settings) = &mut self.settings {
            let ask = settings.dirty() && !settings.discard;
            settings.discard |= ask;
            ask
        } else if let Some(extras) = &mut self.extras {
            extras.ask_before_closing()
        } else {
            self.workshop.as_mut().is_some_and(workshop::Manager::ask_before_closing)
        }
    }

    fn probe(&mut self, file: PathBuf, ctx: &egui::Context) {
        self.spawn(
            "Reading source video and checking encoders",
            move |cancel, _, _| assist::read_source(file, cancel),
            ctx,
        );
    }

    fn poll(&mut self) {
        let Some(job) = &self.job else {
            return;
        };
        let events: Vec<_> = job.events.try_iter().collect();
        for event in events {
            match event {
                Event::BatchIntake(items, hardware) => {
                    self.job = None;
                    self.hardware = hardware;
                    self.batch.hardware_checked = true;
                    self.batch.receive(items);
                    self.batch.persist();
                    self.say("Review the batch before exporting.");
                }
                Event::BatchHardware(hardware) => {
                    self.job = None;
                    self.hardware = hardware;
                    self.batch.hardware_checked = true;
                    self.dispatch_batch();
                }
                Event::BatchProgress(id, stage, fraction, at) => {
                    if let Some(job) = &mut self.job {
                        job.fraction = Some(job.fraction.unwrap_or(0.0).max(fraction.clamp(0.0, 0.99)));
                    }
                    self.batch.progress(id, stage.clone(), fraction, at);
                    self.say(stage);
                }
                Event::BatchResult(id, result) => self.finish_batch(id, result),
                Event::Fitted(image) => {
                    self.job = None;
                    if let Some(manager) = &mut self.workshop {
                        manager.use_fitted(image);
                        self.say("Review the cropped thumbnail before saving.");
                    }
                }
                Event::EditorStatus(message, fraction) => {
                    if let Some(job) = &mut self.job {
                        job.fraction = fraction;
                        self.say(message);
                    }
                }
                Event::Progress(message, fraction) => {
                    if let Some(job) = &mut self.job
                        && !job.cancel.load(Ordering::Relaxed) {
                            job.fraction = Some(fraction);
                            self.say(message);
                        }
                }
                Event::Ready(path, source, hardware, stabilization) => {
                    self.job = None;
                    self.hardware = hardware;
                    let name = path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .chars()
                        .take(120)
                        .collect();
                    let device =
                        if media::is_supported(&self.hardware, self.device, Codec::Auto, false) {
                            self.device
                        } else {
                            Device::Cpu
                        };
                    let mut setup = Setup {
                        path,
                        source,
                        options: Encode {
                            title: name,
                            device,
                            ..Default::default()
                        },
                        preview: None,
                        comparison: Default::default(),
                        looping: Default::default(),
                        framing: Default::default(),
                        perf: Default::default(),
                        previous_codec: Codec::Auto,
                        page: Default::default(),
                        folder: self.output.clone(),
                        control: self.control,
                        apply: self.apply_after,
                    };
                    setup.perf.stabilization = stabilization.err();
                    self.say("Choose how to build this wallpaper.");
                    if let Err(e) = self.apply_creation(&mut setup) {
                        self.fail(e);
                    }
                    self.setup = Some(setup);
                }
                Event::Updated(project, kit, backup) => {
                    self.job = None;
                    self.project_kit = Some(kit);
                    self.show_project(project);
                    if let Some(path) = backup {
                        self.say(format!(
                            "Features updated. Reload the wallpaper. Backup: {}",
                            path.display()
                        ));
                    } else {
                        self.say("Project features are already current.");
                    }
                }
                Event::Built(project, kit) => {
                    self.job = None;
                    self.project_kit = Some(kit);
                    self.show_project(project);
                }
                Event::BuiltApplied(project, kit, result) => {
                    self.job = None;
                    self.project_kit = Some(kit);
                    self.show_project(project);
                    match result {
                        Ok(message) => self.say(message),
                        Err(error) => self.fail(error.context("The project was saved. Display assignment failed.")),
                    }
                }
                Event::Done(message) => {
                    self.job = None;
                    self.say(message);
                }
                Event::ExtrasSaved(message) => {
                    self.job = None;
                    self.say(message);
                    self.reload_extras();
                }
                Event::Diagnostics(text) => {
                    self.job = None;
                    self.copy_text = Some(text);
                    self.say("Diagnostics copied. Read them before you share them.");
                }
                Event::Upscaled(path, source) => {
                    self.job = None;
                    if let Some(setup) = &mut self.setup {
                        setup.path = path;
                        setup.source = *source;
                        setup.preview = None;
                        setup.comparison = Default::default();
                        setup.framing = Default::default();
                        setup.looping = Default::default();
                        self.say("Using the upscaled video. Your own file is unchanged.");
                    }
                }
                Event::FfmpegReady => {
                    self.job = None;
                    self.ffmpeg_missing = false;
                    self.say("FFmpeg is ready.");
                }
                Event::Compression(result) => {
                    let canceled = self.job.as_ref().is_some_and(|job| job.cancel.load(Ordering::Relaxed));
                    self.job = None;
                    if !canceled && let Some(setup) = &mut self.setup {
                        setup.perf.compression.result = Some(*result);
                        self.say("Compression samples ready.");
                    }
                }
                Event::Benchmark(report) => {
                    self.job = None;
                    if let Some(setup) = &mut self.setup {
                        setup.perf.benchmark = Some(report);
                    }
                    self.say("Preview benchmark finished.");
                }
                Event::Compatibility(result) => {
                    self.job = None;
                    if let Some(setup) = &mut self.setup {
                        match result {
                            Ok(report) => {
                                setup.perf.media_check = Some(report);
                                setup.perf.media_check_error = None;
                                self.say("Compatibility check finished.");
                            }
                            Err(err) => {
                                setup.perf.media_check_error = Some(err.clone());
                                self.fail(anyhow::anyhow!(err));
                            }
                        }
                    }
                }
                Event::Retry(setup, error) => {
                    self.job = None;
                    self.setup = Some(*setup);
                    self.fail(anyhow::anyhow!("{error}"));
                }
                Event::Failed(error) => {
                    self.job = None;
                    if error == "Canceled." {
                        self.say("Canceled.");
                    } else {
                        self.fail(anyhow::anyhow!("{error}"));
                    }
                }
            }
        }
    }

    fn show_project(&mut self, project: BuiltProject) {
        self.poster = Some(Preview::new(None));
        let message = if self
            .editor_root
            .as_ref()
            .is_some_and(|root| project::in_editor(&project.path, root))
        {
            "Ready in Wallpaper Engine’s Open Wallpaper list. Reopen the list if it’s already open."
        } else {
            "Wallpaper project ready."
        };
        self.project = Some(project);
        self.say(message);
    }

    fn choose_project(&mut self) {
        let path = FileDialog::new()
            .set_title("Open a Wallpaper Engine project")
            .set_directory(&self.output)
            .add_filter("Scene project", &["json"])
            .pick_file();
        if let Some(path) = path
            && let Err(error) = self.open_library_project(path) {
                self.fail(error);
            }
    }

    fn build(&mut self, input: Setup, ctx: &egui::Context) {
        let options = input.options.clone();
        let kit = self.next_kit(input.control).clone();
        let mut values = self.drafts[usize::from(input.control)].clone();
        if values.get("resonant_title_text").and_then(Value::as_str) == Some("") {
            values.remove("resonant_title_text");
        }
        let keyframes = self.draft_keyframes[usize::from(input.control)].clone();
        let engine = self.engine.clone();
        let assignment = self.displays.assignment();
        if self.creations.active.is_none() {
            self.output = input.folder.clone();
            self.device = options.device;
            self.apply_after = input.apply;
            self.control = input.control;
        }
        self.spawn(
            "Preparing to build",
            move |cancel, sender, ui| match media::build(
                &input.path,
                &input.folder,
                &kit,
                input.control,
                &options,
                &values,
                cancel,
                |text, fraction| {
                    let _ = sender.send(Event::Progress(text.into(), fraction));
                    ui.request_repaint();
                },
            ) {
                Ok(built) => {
                    if !keyframes.is_empty() {
                        project::save_keyframes(&built.path, &keyframes)?;
                    }
                    if input.apply
                        && let Some(engine) = engine
                    {
                        let _ = sender.send(Event::Progress("Applying wallpaper".into(), 1.0));
                        ui.request_repaint();
                        let result = assignment.apply(&engine, &built, cancel)
                            .and_then(engine::assignment_report);
                        return Ok(Event::BuiltApplied(built, kit, result));
                    }
                    Ok(Event::Built(built, kit))
                }
                Err(error) => {
                    if cancel.load(Ordering::Relaxed) {
                        Err(error)
                    } else {
                        Ok(Event::Retry(Box::new(input), format!("{error:#}")))
                    }
                }
            },
            ctx,
        );
    }

    fn add_to_editor(&mut self, ctx: &egui::Context) {
        let (Some(project), Some(root)) = (self.project.clone(), self.editor_root.clone()) else {
            return;
        };
        let kit = self.project_kit.as_ref().unwrap_or(&self.kit).clone();
        self.spawn(
            "Copying the project into Wallpaper Engine",
            move |_, _, _| {
                Ok(Event::Built(
                    project::add_to_editor(&project, &root, &kit)?,
                    kit,
                ))
            },
            ctx,
        );
    }

    fn display(&mut self, preview: bool, ctx: &egui::Context) {
        let (Some(project), Some(engine)) = (self.project.clone(), self.engine.clone()) else {
            return;
        };
        let assignment = self.displays.assignment();
        self.spawn(
            if preview {
                "Opening the preview"
            } else {
                "Applying wallpaper"
            },
            move |cancel, _, _| {
                let message = if preview {
                    engine::display(&engine, &project, true, cancel)?;
                    "Preview opened in Wallpaper Engine.".into()
                } else {
                    engine::assignment_report(assignment.apply(&engine, &project, cancel)?)?
                };
                Ok(Event::Done(message))
            },
            ctx,
        );
    }

    fn open_settings(&mut self, project: Option<BuiltProject>, control: bool, clip_title: &str, setup: Option<&Setup>) {
        let kit = if project.is_some() {
            self.project_kit.as_ref().unwrap_or(&self.kit)
        } else {
            self.next_kit(control)
        }
        .clone();
        let result = (|| -> Result<Settings> {
            let defaults = kit.defaults(
                control,
                project
                    .as_ref()
                    .map_or(clip_title, |project| project.title.as_str()),
            );
            let (specs, values) = if let Some(project) = &project {
                (project.specs(&kit)?, project.settings(&kit)?)
            } else {
                let specs = kit.specs().clone();
                let mut values = defaults.clone();
                values.extend(self.drafts[usize::from(control)].clone());
                (specs, values)
            };
            let (out_size, duration, video_path) = if let Some(project) = &project {
                let candidate = project
                    .path
                    .parent()
                    .map(|p| p.join("materials/wallpaper_video.mp4"))
                    .filter(|p| p.is_file());
                (
                    [project.width as f32, project.height as f32],
                    candidate
                        .as_ref()
                        .and_then(|video| media::probe(video, &AtomicBool::new(false)).ok())
                        .and_then(|source| source.seconds)
                        .unwrap_or(30.0),
                    candidate,
                )
            } else if let Some(setup) = setup {
                let (w, h) = setup.source.video.display_size();
                (
                    [w.max(1) as f32, h.max(1) as f32],
                    setup.source.seconds.unwrap_or(10.0),
                    Some(setup.path.clone()),
                )
            } else {
                ([2560.0, 1440.0], 10.0, None)
            };
            let mut editor = editor::VisualEditor::new(
                project.as_ref().map(|p| p.path.as_path()),
                &kit,
                out_size,
                duration,
            );
            if project.is_none() {
                editor.load_keyframes(self.draft_keyframes[usize::from(control)].clone());
            }
            let palette = palette::Tool::new(video_path.clone().map(|path| palette::Input {
                path,
                options: setup.map_or_else(Encode::default, Setup::prepared),
                source: setup.map(|setup| setup.source.clone()),
            }));
            Ok(Settings {
                package: None,
                project,
                saved_kit: kit.clone(),
                kit,
                bundle: self.draft_kits[usize::from(control)]
                    .as_ref()
                    .map(|(name, _)| name.clone()),
                module_removal: None,
                specs,
                saved: values.clone(),
                discard: false,
                values,
                defaults,
                control,
                query: String::new(),
                category: None,
                visual: false,
                editor,
                video_path,
                palette,
            })
        })();
        match result {
            Ok(settings) => self.settings = Some(settings),
            Err(error) => self.fail(error),
        }
    }

    fn choose_folder(&mut self, initial: &Path) -> Option<PathBuf> {
        let picked = FileDialog::new()
            .set_title("Choose where to save wallpapers")
            .set_directory(initial)
            .pick_folder()?;
        let folder = project::editor_root(&picked, self.editor_root.as_deref());
        if folder != picked {
            self.say("Save folder set to myprojects so the editor can find your new Scene.");
        }
        Some(folder)
    }

    fn preset_picker(&mut self, ui: &mut Ui, id: &str, existing: bool) -> bool {
        let active = self
            .presets
            .iter()
            .find(|entry| Some(&entry.path) == self.selected.as_ref())
            .map(|entry| entry.name.clone());
        let mut apply = false;
        ui.horizontal_wrapped(|ui| {
            ComboBox::from_id_salt(id)
                .width(230.0)
                .selected_text(active.as_deref().unwrap_or("Select a preset"))
                .show_ui(ui, |ui| {
                    for entry in &self.presets {
                        ui.selectable_value(
                            &mut self.selected,
                            Some(entry.path.clone()),
                            if entry.bundled {
                                entry.name.clone()
                            } else {
                                format!("{} · Settings only", entry.name)
                            },
                        );
                    }
                });
            apply = ui
                .add_enabled(
                    self.selected.is_some(),
                    egui::Button::new(t(if existing {
                        "Load settings into project"
                    } else {
                        "Load preset"
                    })),
                )
                .clicked();
            if ui.button(t("Open presets folder")).clicked()
                && let Err(error) = open::that(&self.preset_dir)
            {
                self.fail(error.into());
            }
            if ui.button(t("Refresh")).clicked() {
                self.refresh_presets();
            }
        });
        apply
    }

    fn next_kit(&self, control: bool) -> &Arc<Kit> {
        self.draft_kits[usize::from(control)]
            .as_ref()
            .map(|(_, kit)| kit)
            .unwrap_or(&self.kit)
    }

    fn load_next_preset(&mut self, control: bool) {
        let Some(file) = &self.selected else {
            return;
        };
        let index = usize::from(control);
        let result = presets::kit(file).and_then(|bundle| {
            let values = presets::load(
                file,
                bundle
                    .as_ref()
                    .unwrap_or_else(|| self.next_kit(control))
                    .specs(),
            )?;
            Ok((bundle, values))
        });
        match result {
            Ok((Some(kit), values)) => {
                let name = self
                    .presets
                    .iter()
                    .find(|entry| entry.path == *file)
                    .map(|entry| entry.name.clone())
                    .unwrap_or_else(|| "Full kit preset".into());
                self.draft_kits[index] = Some((name.clone(), kit));
                self.drafts[index] = values;
                self.say(format!("Loaded the full {name} kit for the next build."));
            }
            Ok((None, values)) => {
                self.drafts[index].extend(values);
                self.say("Loaded settings into the active kit.");
            }
            Err(error) => self.fail(error),
        }
    }

    fn active_kit(&mut self, ui: &mut Ui, control: bool) {
        let index = usize::from(control);
        if let Some((name, _)) = &self.draft_kits[index] {
            let reset = ui
                .horizontal_wrapped(|ui| {
                    muted(ui, format!("Active kit · {name}"));
                    ui.button(t("Use default kit")).clicked()
                })
                .inner;
            if reset {
                self.draft_kits[index] = None;
                self.drafts[index].clear();
                self.draft_keyframes[index] = KeyframeTimeline::default();
            }
        }
    }

    fn module_checklist(ui: &mut Ui, settings: &mut Settings) {
        let composition = &settings.kit.composition;
        let mut selection = composition.selected.clone();
        let mut pending = settings.module_removal.take();
        ui.collapsing("Wallpaper features", |ui| {
            for module in &composition.manifest.modules {
                let mut selected = selection.contains(&module.id);
                let mut reason: Vec<_> = composition
                    .requiring(&module.id)
                    .iter()
                    .map(|m| m.name.as_str())
                    .collect();
                reason.sort_unstable();
                let required = composition.required(&module.id);
                let label = if reason.is_empty() {
                    module.name.clone()
                } else {
                    format!("{} · Required by {}", module.name, reason.join(", "))
                };
                if ui
                    .add_enabled(
                        !required && pending.is_none(),
                        egui::Checkbox::new(&mut selected, label),
                    )
                    .changed()
                {
                    if selected {
                        selection.insert(module.id.clone());
                    } else {
                        pending = Some(module.id.clone());
                    }
                }
            }
        });
        if let Some(id) = pending.clone() {
            let removed = composition.removal(&id);
            let names: Vec<_> = composition
                .manifest
                .modules
                .iter()
                .filter(|m| removed.contains(&m.id))
                .map(|m| m.name.as_str())
                .collect();
            egui::Modal::new(egui::Id::new("remove-wallpaper-feature")).show(ui.ctx(), |ui| {
                ui.label(format!("Remove these features? {}", names.join(", ")));
                ui.horizontal(|ui| {
                    if ui.button(t("Cancel")).clicked() {
                        selection = composition.without(&id, false);
                        pending = None;
                    }
                    if ui.button(t("Remove features")).clicked() {
                        selection = composition.without(&id, true);
                        pending = None;
                    }
                });
            });
        }
        if selection != composition.selected {
            Arc::make_mut(&mut settings.kit)
                .composition
                .select(selection)
                .expect("Checklist only selects known modules");
        }
        settings.module_removal = pending;
    }

    fn load_preset(&mut self, specs: &Values) -> Option<Values> {
        let file = self.selected.as_ref()?;
        match presets::load(file, specs) {
            Ok(values) => {
                self.say(format!("Loaded {} wallpaper settings.", values.len()));
                Some(values)
            }
            Err(error) => {
                self.fail(error);
                None
            }
        }
    }

    fn load_into_editor(&mut self, settings: &mut Settings) {
        let Some(file) = &self.selected else {
            return;
        };
        if settings.project.is_some() {
            if let Some(values) = self.load_preset(&settings.specs) {
                settings.values.extend(values);
            }
            return;
        }
        let result = (|| -> Result<_> {
            let kit = presets::kit(file)?;
            let values = if kit.as_ref().is_some_and(|kit| !kit.composition.issues.is_empty()) {
                Values::new()
            } else {
                presets::load(file, kit.as_ref().unwrap_or(&settings.kit).specs())?
            };
            Ok((kit, values))
        })();
        match result {
            Ok((Some(kit), values)) => {
                let clip_title = settings
                    .defaults
                    .get("resonant_title_text")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                settings.defaults = kit.defaults(settings.control, clip_title);
                settings.specs = kit.specs().clone();
                settings.values = settings.defaults.clone();
                settings.values.extend(values);
                settings.kit = kit;
                settings.module_removal = None;
                settings.category = None;
                settings.bundle = self
                    .presets
                    .iter()
                    .find(|entry| entry.path == *file)
                    .map(|entry| entry.name.clone());
                self.say("Loaded the full kit preset.");
            }
            Ok((None, values)) => {
                settings.values.extend(values);
                self.say("Loaded settings into the active kit.");
            }
            Err(error) => self.fail(error),
        }
    }

    fn external_preset(&mut self, kit: &Kit) -> bool {
        let file = FileDialog::new()
            .set_title("Import a portable ZIP or JSON preset")
            .add_filter("Presets", &["zip", "json"])
            .pick_file();
        let Some(file) = file else {
            return false;
        };
        let result = if file.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip")) {
            presets::import_zip(&file, &self.preset_dir)
        } else {
            presets::import(&file, &self.preset_dir, kit, None)
        };
        match result {
            Ok(entry) => {
                self.refresh_presets();
                self.selected = Some(entry.path);
                self.say("Imported a full kit preset.");
                true
            }
            Err(error) => {
                self.fail(error);
                false
            }
        }
    }

    fn restore_draft(&mut self) {
        if let Some((index, draft, kit)) = self.previous_draft.take() {
            self.drafts[index] = draft;
            self.draft_kits[index] = kit;
        }
    }

    fn apply_creation(&mut self, setup: &mut Setup) -> Result<()> {
        self.restore_draft();
        let Some(name) = self.creations.active.clone() else {
            return Ok(());
        };
        let mut recipe = self.creations.entries[&name].clone();
        let kit = Arc::new(recipe.kit_for(&self.preset_dir)?);
        let mut notes = recipe.adapt(&setup.source, &self.hardware, setup.options.title.clone());
        let index = usize::from(recipe.control);
        let old_len = recipe.settings.len();
        recipe.settings.retain(|key, value| {
            kit.specs()
                .get(key)
                .is_some_and(|s| project::valid(s, value))
        });
        if recipe.settings.len() != old_len {
            notes.push("incompatible settings skipped");
        }
        let kit_name = self
            .presets
            .iter()
            .find(|p| p.path.parent() == Some(kit.root.as_path()) || p.path == kit.root)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| kit.root.display().to_string());
        self.previous_draft = Some((
            index,
            std::mem::replace(&mut self.drafts[index], recipe.settings),
            self.draft_kits[index].replace((kit_name, kit)),
        ));
        setup.control = recipe.control;
        setup.options = recipe.video;
        setup.previous_codec = Codec::Auto;
        setup.comparison = Default::default();
        setup.preview = None;
        setup.apply = recipe.apply && self.engine.is_some();
        if recipe.folder.is_dir() {
            setup.folder = project::editor_root(&recipe.folder, self.editor_root.as_deref());
        } else {
            notes.push("saved folder unavailable, check destination");
        }
        self.creation_name = name.clone();
        if notes.is_empty() {
            self.say(format!(
                "Loaded {name}. Review the settings before building."
            ));
        } else {
            self.say(format!("Loaded {name} with changes: {}", notes.join(", ")));
        }
        Ok(())
    }

    fn save_creation(&mut self, setup: &Setup) -> Result<()> {
        let name = self.creation_name.trim().to_owned();
        let video = setup.prepared();
        video.validate(&setup.source)?;
        let kit = self.next_kit(setup.control);
        let mut settings = kit.defaults(setup.control, "");
        settings.extend(self.drafts[usize::from(setup.control)].clone());
        if settings.get("resonant_title_text").and_then(Value::as_str) == Some("") {
            settings.remove("resonant_title_text");
        }
        let recipe = creation::Creation {
            kit: kit
                .root
                .strip_prefix(&self.preset_dir)
                .unwrap_or(&kit.root)
                .to_owned(),
            control: setup.control,
            modules: (!kit.composition.document.is_null())
                .then(|| kit.composition.selected.clone()),
            settings,
            video,
            folder: setup.folder.clone(),
            apply: setup.apply,
        };
        self.creations
            .change(&self.creation_path, Some(name.clone()), Some(recipe))?;
        self.say(format!(
            "Saved {name}. New videos will use it automatically."
        ));
        Ok(())
    }

    fn creation_picker(&mut self, ui: &mut Ui, mut setup: Option<&mut Setup>) {
        section(ui, "Creation preset");
        if let Some(message) = &self.creation_error {
            ui.colored_label(pal().danger, message);
            return;
        }
        let mut next = self.creations.active.clone();
        ui.horizontal_wrapped(|ui| {
            ComboBox::from_id_salt("creation-picker")
                .width(208.0)
                .selected_text(next.as_deref().unwrap_or("Manual setup"))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut next, None, t("Manual setup"));
                    for name in self.creations.entries.keys() {
                        ui.selectable_value(&mut next, Some(name.clone()), name);
                    }
                });
            if next != self.creations.active {
                match self.creations.change(&self.creation_path, next, None) {
                    Err(err) => self.fail(err),
                    Ok(()) => {
                        self.creation_name = self.creations.active.clone().unwrap_or_default();
                        self.restore_draft();
                        if let Some(input) = setup.as_deref_mut() {
                            if self.creations.active.is_none() {
                                input.options = Encode {
                                    title: input.options.title.clone(),
                                    ..Default::default()
                                };
                                input.control = self.control;
                                input.apply = self.apply_after;
                                input.folder = self.output.clone();
                                input.preview = None;
                                input.comparison = Default::default();
                                self.say("Manual setup selected.");
                            } else if let Err(e) = self.apply_creation(input) {
                                self.fail(e);
                            }
                        }
                    }
                }
            }
            if let Some(input) = setup.as_deref() {
                ui.add(
                    theme::field(&mut self.creation_name)
                        .hint_text(t("Creation preset name"))
                        .desired_width(185.0)
                        .char_limit(80),
                );
                let name = self.creation_name.trim();
                let label = if self.creations.entries.contains_key(name) {
                    "Update creation preset"
                } else {
                    "Save creation preset"
                };
                if ui
                    .add_enabled(!name.is_empty(), egui::Button::new(label))
                    .clicked()
                    && let Err(error) = self.save_creation(input)
                {
                    self.fail(error);
                }
            }
        });
        if setup.is_some() {
            muted(
                ui,
                "Saves video, thumbnail, audio, folder, apply option and wallpaper settings. The next video supplies its own name.",
            );
        } else if let Some(name) = &self.creations.active {
            let recipe = &self.creations.entries[name];
            muted(ui, "Applies automatically to your next video.");
            ui.separator();
            let video = &recipe.video;
            let size = match (video.upscale, video.width.zip(video.height)) {
                (Some(n), _) => format!("{n}× upscale"),
                (_, Some((w, h))) => format!("{w} × {h}"),
                _ => "Native".into(),
            };
            for (key, value) in [
                ("Video", video.codec.label()),
                (
                    "Encoder",
                    if video.codec == Codec::Copy {
                        "Native"
                    } else {
                        video.device.label()
                    },
                ),
                ("Resolution", &size),
                ("Thumbnail", video.thumbnail_mode.label()),
                ("Audio", video.audio.label()),
            ] {
                labeled(ui, key, |ui| {
                    ui.label(value);
                });
            }
            ui.separator();
            section(ui, "Save location");
            let path = recipe.folder.display().to_string();
            ui.add(egui::Label::new(RichText::new(&path).color(pal().muted)).truncate())
                .on_hover_text(path);
        } else {
            muted(
                ui,
                "Save a creation preset in Video setup to reuse your choices on every drop.",
            );
        }
    }

    fn feature_updater(&mut self, ui: &mut Ui, project: &BuiltProject, ctx: &egui::Context) {
        let active = self.project_kit.as_ref().unwrap_or(&self.kit).clone();
        self.module_tools(ui, &active, Some(project));
        egui::CollapsingHeader::new(t("Feature updater")).show(ui,|ui|{
            muted(ui,format!("Target: {}",project.path.display()));
            let label=self.presets.iter().find(|p|Some(&p.path)==self.feature_source.as_ref() && p.bundled).map(|p|p.name.as_str()).unwrap_or("Choose a full kit");
            ComboBox::from_id_salt("feature-source").width(245.0).selected_text(label).show_ui(ui,|ui|{
                for p in self.presets.iter().filter(|p|p.bundled){
                    ui.selectable_value(&mut self.feature_source,Some(p.path.clone()),&p.name);
                }
            });
            muted(ui,"Close the wallpaper editor first. This replaces kit layers, scripts, quotes and assets.");
            muted(ui,"Compatible settings are kept. Replaced files are backed up beside the project.");
            if ui.add_enabled(self.feature_source.is_some(),egui::Button::new(t("Update project features"))).clicked()
                && let Some(source)=self.feature_source.clone(){
                    let project=project.clone();
                    self.spawn("Checking project features",move |cancel,sender,ui|{
                        let kit=presets::kit(&source)?.ok_or_else(||anyhow::anyhow!("Choose a full kit preset."))?;
                        let backup=project::update_features(&project,&kit,cancel,|text,percent|{
                            let _=sender.send(Event::Progress(text.into(),percent));
                            ui.request_repaint();
                        })?;
                        Ok(Event::Updated(project,kit,backup))
                    },ctx);
            }
        });
    }
    fn video_setup(&mut self, ui: &mut Ui, ctx: &egui::Context, mut setup: Setup) {
        let action = self.workspace(ui, ctx, &mut setup);
        match action {
            Some(true) => {
                let prepared = setup.prepared();
                match prepared.validate(&setup.source) {
                    Ok(_) => {
                        setup.preview = None;
                        setup.comparison = Default::default();
                        setup.options = prepared;
                        self.build(setup, ctx);
                    }
                    Err(error) => {
                        self.fail(error);
                        self.setup = Some(setup);
                    }
                }
            }
            Some(false) => self.say("Video setup closed."),
            None => self.setup = Some(setup),
        }
    }

    fn edit_settings(&mut self, ui: &mut Ui, ctx: &egui::Context, mut settings: Settings) {
        if let Some(review) = &mut settings.package {
            if review.show(ui) { settings.package = None; }
            self.settings = Some(settings);
            return;
        }
        let mut finished = false;
        let existing = settings.project.is_some();
        let writable = settings.kit.composition.issues.is_empty();
        let invalid_dynamic: Vec<_> = settings.specs.iter()
            .filter(|(_, spec)| spec.get("creatorFormat").is_some())
            .filter(|(key, spec)| settings.values.get(*key).is_some_and(|value| !project::valid(spec, value)))
            .map(|(key, spec)| spec["text"].as_str().unwrap_or(key).to_owned())
            .collect();
        let can_save = writable && invalid_dynamic.is_empty();
        let shortcut = |key| {
            ui.ctx().input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, key))
        };
        let save_key = shortcut(egui::Key::S) && can_save;
        ui.horizontal_wrapped(|ui| {
            if settings.discard {
                ui.label(t("Discard unsaved changes?"));
                if ui.button(t("Discard")).clicked() {
                    finished = true;
                }
                if ui.button(t("Keep editing")).clicked() {
                    settings.discard = false;
                }
            } else if ui.button(t("Back")).clicked() {
                settings.discard = settings.dirty();
                finished = !settings.discard;
            }
            let save = save_key | ui.add_enabled_ui(can_save, |ui| primary(
                ui,
                if existing {
                    "Save to project"
                } else {
                    "Use for next video"
                },
            )).inner;
            let preview =
                can_save && existing && self.engine.is_some() && ui.button(t("Save and preview")).clicked();
            let toggle_label = if settings.visual {
                "Settings list"
            } else {
                "Visual editor"
            };
            if ui.button(t(toggle_label)).clicked() {
                settings.visual = !settings.visual;
            }
            if settings.dirty() {
                ui.label(RichText::new(t("Unsaved changes")).color(pal().accent));
            }
            if save || preview {
                if let Some(project) = &settings.project {
                    let result = settings.editor.save_project(
                        &project.path,
                        &settings.kit,
                        &settings.values,
                    );
                    match result {
                        Ok(_) => {
                            settings.editor.history.mark_saved();
                            settings.editor.layer_order_dirty = false;
                            self.say("Wallpaper settings saved.");
                            finished = true;
                            if preview {
                                self.display(true, ctx);
                            }
                        }
                        Err(error) => self.fail(error),
                    }
                } else {
                    self.draft_kits[usize::from(settings.control)] = settings
                        .bundle
                        .clone()
                        .or_else(|| {
                            (!Arc::ptr_eq(&settings.kit, &self.kit)).then(|| "Default kit".into())
                        })
                        .map(|name| (name, settings.kit.clone()));
                    self.draft_keyframes[usize::from(settings.control)] =
                        settings.editor.keyframes.clone();
                    let draft = &mut self.drafts[usize::from(settings.control)];
                    *draft = settings
                        .values
                        .iter()
                        .filter(|(key, value)| {
                            settings.defaults.get(*key) != Some(*value)
                                || draft.get(*key) == Some(*value)
                        })
                        .map(|(key, value)| (key.clone(), value.clone()))
                        .collect();
                    if draft.get("resonant_title_text").and_then(Value::as_str) == Some("") {
                        draft.remove("resonant_title_text");
                    }
                    self.say("Settings are ready for the next video.");
                    finished = true;
                }
            }
        });
        if !invalid_dynamic.is_empty() {
            ui.colored_label(pal().danger, format!("Check the format for {}.", invalid_dynamic.join(", ")));
        }
        let missing = project::dynamic::missing_styles(&settings.values);
        if !missing.is_empty() {
            ui.colored_label(pal().warning, format!(
                "Missing styles: {}. Scheduled slots use the saved base grade and random selection skips missing styles.",
                missing.into_iter().collect::<Vec<_>>().join(", ")
            ));
        }
        ui.separator();
        if !existing && !(settings.visual && writable) {
            self.module_tools(ui, &settings.kit, None);
            if writable {
                Self::module_checklist(ui, &mut settings);
            } else {
                for reason in settings.kit.composition.issues.values() {
                    ui.colored_label(pal().danger, reason);
                }
            }
        }
        if !writable {
            if !finished { self.settings = Some(settings); }
            return;
        }
        if settings.visual {
            settings.editor.show(
                ui,
                ctx,
                &mut settings.values,
                &settings.specs,
                settings.video_path.as_deref(),
            );
            if !finished {
                self.settings = Some(settings);
            }
            return;
        }
        palette::show(ui, &mut settings, &self.creation_path.with_file_name("palettes.json"));
        if settings.specs.contains_key("resonant_lut_enabled") {
            fold(ui, "Cinematic LUT (.cube)", |ui| {
                let active_name = settings
                    .values
                    .get("resonant_lut_name")
                    .and_then(Value::as_str)
                    .unwrap_or("Identity (17x17x17)")
                    .to_owned();
                muted(ui, format!("Active LUT: {active_name}"));
                muted(ui, if existing { "Changes are saved in this project right away." } else { "Changes are saved in this kit right away, for every wallpaper built from it." });
                let target_root = settings
                    .project
                    .as_ref()
                    .and_then(|p| p.path.parent().map(Path::to_path_buf))
                    .unwrap_or_else(|| settings.kit.root.clone());
                ui.horizontal_wrapped(|ui| {
                    if ui.button(t("Import .cube LUT")).clicked()
                        && let Some(cube) = FileDialog::new()
                            .set_title("Import 3D .cube LUT (sRGB / Rec.709)")
                            .add_filter("3D LUT", &["cube"])
                            .pick_file()
                    {
                        match crate::lut::import_cube(&cube, &target_root) {
                            Ok(lut) => {
                                settings
                                    .values
                                    .insert("resonant_lut_name".into(), json!(lut.title));
                                self.say(format!(
                                    "Imported LUT ({}x{}x{}).",
                                    lut.size, lut.size, lut.size
                                ));
                            }
                            Err(error) => self.fail(error),
                        }
                    }
                    if ui.button(t("Reset to Identity LUT")).clicked() {
                        match crate::lut::write_identity(&target_root, crate::lut::DEFAULT_LUT_SIZE)
                        {
                            Ok(lut) => {
                                settings
                                    .values
                                    .insert("resonant_lut_name".into(), json!(lut.title));
                                self.say("Reset LUT to identity (17x17x17).");
                            }
                            Err(error) => self.fail(error),
                        }
                    }
                });
            });
            ui.add_space(6.0);
        }
        if settings.specs.contains_key("resonant_cursor_art_enabled") {
            fold(ui, "Custom cursor artwork", |ui| {
                let active_name = settings
                    .values
                    .get("resonant_cursor_art_name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("Default cursor layer")
                    .to_owned();
                muted(ui, format!("Active artwork: {active_name}"));
                muted(ui, if existing { "Changes are saved in this project right away." } else { "Changes are saved in this kit right away, for every wallpaper built from it." });
                let target_root = settings
                    .project
                    .as_ref()
                    .and_then(|p| p.path.parent().map(Path::to_path_buf))
                    .unwrap_or_else(|| settings.kit.root.clone());
                ui.horizontal_wrapped(|ui| {
                    if ui.button(t("Import cursor image")).clicked()
                        && let Some(image_path) = FileDialog::new()
                            .set_title("Import custom cursor image (PNG / GIF / JPEG)")
                            .add_filter("Image", &["png", "gif", "jpg", "jpeg"])
                            .pick_file()
                    {
                        match crate::cursor_art::import_cursor_artwork(&image_path, &target_root) {
                            Ok(info) => {
                                settings
                                    .values
                                    .insert("resonant_cursor_art_name".into(), json!(info.title));
                                settings
                                    .values
                                    .insert("resonant_cursor_art_enabled".into(), json!(true));
                                self.say(format!(
                                    "Imported cursor artwork ({}x{}).",
                                    info.width, info.height
                                ));
                            }
                            Err(error) => self.fail(error),
                        }
                    }
                    if ui.button(t("Reset cursor artwork")).clicked() {
                        match crate::cursor_art::write_placeholder(&target_root) {
                            Ok(()) => {
                                settings
                                    .values
                                    .insert("resonant_cursor_art_name".into(), json!(""));
                                settings
                                    .values
                                    .insert("resonant_cursor_art_enabled".into(), json!(false));
                                self.say("Reset custom cursor artwork to default.");
                            }
                            Err(error) => self.fail(error),
                        }
                    }
                });
            });
            ui.add_space(6.0);
        }
        fold(ui, "Preset library", |ui| {
            if self.preset_picker(ui, "settings-preset", existing) {
                self.load_into_editor(&mut settings);
            }
            ui.horizontal_wrapped(|ui| {
                ui.menu_button(t("Export portable ZIP…"), |ui| {
                    let selected = self.presets.iter().find(|entry| {
                        entry.bundled && Some(&entry.path) == self.selected.as_ref()
                    }).cloned();
                    if let Some(entry) = selected {
                        for (label, quotes) in [("Kit only", false), ("Kit with public quote library", true)] {
                            if ui.button(label).clicked() {
                                ui.close_menu();
                                match workshop::ZipReview::open(&entry, quotes, self.creation_path.parent().unwrap()) {
                                    Ok(review) => settings.package = Some(review),
                                    Err(_) => self.fail(anyhow::anyhow!("Could not stage this kit. Check its files, permissions and asset paths.")),
                                }
                            }
                        }
                    } else {
                        ui.weak(t("Select a saved full kit preset."));
                    }
                });
                if ui.button(t("Import preset")).clicked() && self.external_preset(&settings.kit) {
                    self.load_into_editor(&mut settings);
                }
                ui.add(
                    theme::field(&mut self.preset_name)
                        .hint_text(t("New preset name"))
                        .char_limit(80)
                        .desired_width(200.0),
                );
                if ui
                    .add_enabled(
                        !self.preset_name.trim().is_empty(),
                        egui::Button::new(t("Save full kit preset")),
                    )
                    .clicked()
                {
                    match presets::save_new(
                        &self.preset_dir,
                        &self.preset_name,
                        &settings.values,
                        &settings.kit,
                    ) {
                        Ok(entry) => {
                            self.refresh_presets();
                            self.selected = Some(entry.path);
                            self.say("Saved the settings and full kit in the presets folder.");
                        }
                        Err(error) => self.fail(error),
                    }
                }
                if ui
                    .add_enabled(
                        self.presets.iter().any(|entry| {
                            entry.bundled
                                && entry.path.is_file()
                                && Some(&entry.path) == self.selected.as_ref()
                        }),
                        egui::Button::new(t("Update selected preset")),
                    )
                    .clicked()
                    && let Some(path) = &self.selected
                {
                    let name = self
                        .presets
                        .iter()
                        .find(|entry| entry.path == *path)
                        .map_or("Wallpaper preset", |entry| entry.name.as_str());
                    match presets::save(path, name, &settings.values, &settings.kit) {
                        Ok(()) => self.say("Updated the selected preset."),
                        Err(error) => self.fail(error),
                    }
                }
            });
        });
        if !existing && crate::quotes::enabled(&settings.kit) {
            ui.add_space(6.0);
            fold(ui, "Quote library", |ui| {
                muted(
                    ui,
                    format!(
                        "{} - Offline collection for new wallpapers",
                        settings.bundle.as_deref().unwrap_or("Default kit")
                    ),
                );
                ui.horizontal_wrapped(|ui| {
                    let update=ui.button(t("Update library")).on_hover_text(tip("Download new Wikiquote and Sagius entries. Your imported quotes are kept.")).clicked();
                    let file=if ui.button(t("Import JSON or TXT")).clicked(){
                        FileDialog::new().set_title("Import quotes into this preset").add_filter("Quote lists",&["json","txt"]).pick_file()
                    } else {None};
                    if update || file.is_some(){
                        let kit=settings.kit.clone();
                        self.quote_browser=Default::default();
                        self.spawn(if update {"Updating Wikiquote and Sagius"} else {"Importing quotes"},move |cancel,_,_|{
                            Ok(Event::Done(crate::quotes::update(&kit,file.as_deref(),cancel)?))
                        },ctx);
                    }
                });
                muted(
                    ui,
                    "Updates and imports save immediately in this kit. Every new build includes the full collection, including imports.",
                );
                egui::CollapsingHeader::new(t("Browse quotes and configure playback")).show(ui,|ui|{
                    Grid::new("quote-controls").num_columns(2).spacing(vec2(12.0,8.0)).show(ui,|ui|{
                        for key in ["resonant_show_title","resonant_title_click_quotes","resonant_quote_auto","resonant_quote_interval","resonant_quote_daily_mode","resonant_quote_favorites_only","resonant_quote_author","resonant_quote_language","resonant_quote_dual_order","resonant_quote_dual_fallback","resonant_quote_reveal_mode","resonant_quote_panel_enabled","resonant_quote_source","resonant_quote_category","resonant_quote_category_slots"]{
                            if let Some(spec)=settings.specs.get(key){
                                ui.label(spec["text"].as_str().unwrap_or(key));
                                let value=settings.values.entry(key.to_owned()).or_insert_with(||spec["value"].clone());
                                ui.push_id(key, |ui|paint_value(ui,spec,value));
                                ui.end_row();
                            }
                        }
                    });
                    if settings.values.get("resonant_show_title")!=Some(&Value::Bool(true)){
                        muted(ui,"Turn on Show title to see quotes.");
                    }else if settings.values.get("resonant_quote_auto")==Some(&Value::Bool(false)) && settings.values.get("resonant_title_click_quotes")==Some(&Value::Bool(false)){
                        muted(ui,"Enable click or automatic rotation to show quotes.");
                    }
                    muted(ui,"Bilingual keeps English and Arabic paired. Search only changes this preview.");
                    self.quote_browser.show(ui,&mut settings);
                });
            });
        }
        ui.add_space(6.0);
        let groups = groups(&settings.specs);
        ui.horizontal_wrapped(|ui| {
            ui.add(
                theme::field(&mut settings.query)
                    .hint_text(t("Search wallpaper settings"))
                    .desired_width(240.0),
            );
            ComboBox::from_id_salt("categories")
                .selected_text(heading(settings.category.as_deref().unwrap_or("All categories")))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut settings.category, None, t("All categories"));
                    for (category, _) in &groups {
                        ui.selectable_value(
                            &mut settings.category,
                            Some(category.clone()),
                            heading(category),
                        );
                    }
                });
            for (simple, label) in [(true, "Simple"), (false, "All settings")] {
                if ui.selectable_label(self.prefs.simple == simple, t(label)).clicked() {
                    self.prefs.simple = simple;
                    settings.category = None;
                    self.save_prefs();
                }
            }
            if ui.button(t("Reset to profile")).clicked() {
                for (key, value) in &settings.defaults {
                    if project::clocks::shareable_key(key)
                        && settings
                        .specs
                        .get(key)
                        .is_some_and(|spec| project::valid(spec, value))
                    {
                        settings.values.insert(key.clone(), value.clone());
                    }
                }
            }
        });
        let lower = settings.query.trim().to_lowercase();
        // Searching or choosing a category always looks through every setting.
        let simple = self.prefs.simple
            && lower.is_empty()
            && settings.category.is_none()
            && settings.specs.keys().any(|key| is_simple(key));
        if simple {
            muted(ui, "The settings people use most. Search or choose All settings for the rest.");
        }
        let mut matched = false;
        for (category, keys) in groups {
            if settings
                .category
                .as_ref()
                .is_some_and(|name| *name != category)
            {
                continue;
            }
            let selected: Vec<_> = keys
                .into_iter()
                .filter(|key| existing || project::clocks::shareable_key(key))
                .filter(|key| !simple || is_simple(key))
                .filter(|key| {
                    lower.is_empty()
                        || key.contains(&lower)
                        || settings.specs[key]["text"]
                            .as_str()
                            .is_some_and(|label| label.to_lowercase().contains(&lower))
                })
                .collect();
            if selected.is_empty() {
                continue;
            }
            matched = true;
            card(ui, |ui| {
                section(ui, &category);
                Grid::new(("group", &category))
                    .num_columns(2)
                    .spacing(vec2(12.0, 8.0))
                    .min_col_width(205.0)
                    .show(ui, |ui| {
                        for key in selected {
                            let spec = &settings.specs[&key];
                            let fallback = spec["value"].clone();
                            let value = settings.values.entry(key.clone()).or_insert(fallback);
                            let label = ui.label(t(spec["text"].as_str().unwrap_or(&key)));
                            if let Some(hint) = spec["creatorHint"].as_str() {
                                label.on_hover_text(hint);
                            }
                            ui.push_id(&key, |ui| paint_value(ui, spec, value));
                            ui.end_row();
                        }
                    });
            });
        }
        if !matched {
            muted(ui, "No matching settings.");
        }
        if !finished {
            self.settings = Some(settings);
        }
    }
}

impl eframe::App for Creator {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll();
        if self.prefs_path.is_some() && (self.prefs.zoom - ctx.zoom_factor()).abs() > 0.001 {
            self.prefs.zoom = ctx.zoom_factor();
            self.save_prefs();
        }
        if self.job.is_none()
            && self.settings.is_none()
            && self.workshop.is_none()
            && self.project_tools.is_none()
            && !self.library.open
            && !self.batch.open
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::O))
        {
            self.choose_video(ctx);
        }
        self.displays.refresh();
        if std::mem::take(&mut self.check_on_start) {
            self.check_updates(false, ctx);
        }
        self.poll_updates();
        if let Some(text) = self.copy_text.take() {
            ctx.copy_text(text);
        }
        if self.scanned.elapsed() >= Duration::from_secs(3) {
            self.refresh_presets();
        }
        ctx.request_repaint_after(Duration::from_secs(3));
        let dropped = ctx.input(|input| {
            input.raw.dropped_files.iter().filter_map(|file| file.path.clone()).collect::<Vec<_>>()
        });
        self.accept_drop(dropped, ctx);
        if ctx.input(|input| input.viewport().close_requested())
            && let Some(job) = &self.job
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            job.cancel.store(true, Ordering::Relaxed);
            self.pause_batch_on_close();
            self.say("Canceling. Close the app once the current operation has finished.");
        } else if ctx.input(|input| input.viewport().close_requested()) && self.ask_before_closing() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.say("You have unsaved changes. Save or discard them first, or close again to leave without saving.");
        }
        egui::TopBottomPanel::top("heading")
            .frame(
                Frame::new()
                    .fill(pal().background)
                    .inner_margin(Margin::symmetric(22, 14)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    studio::brand(ui);
                    ui.add_space(3.);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.;
                        title(
                            ui,
                            if self.workshop.is_some() {
                                "Workshop Manager"
                            } else if self.project_tools.is_some() {
                                "Performance & diagnostics"
                            } else if self.extras.is_some() {
                                "Videos, lyrics and depth"
                            } else if self.settings.is_some() {
                                "Wallpaper settings"
                            } else if self.library.open {
                                "Project library"
                            } else if self.batch.open {
                                "Batch creation"
                            } else if self.setup.is_some() {
                                "Video setup"
                            } else {
                                "Wallpaper Creator"
                            },
                        );
                        let subtitle: String =
                            if self.workshop.is_some() {
                                "Prepare an update locally. Only Wallpaper Editor can publish it."
                                    .into()
                            } else if let Some(tools) = &self.project_tools {
                                tools.title.clone()
                            } else if let Some(extras) = &self.extras {
                                extras.title.clone()
                            } else if let Some(settings) = &self.settings {
                                settings.project.as_ref().map_or_else(
                                    || "Next video".into(),
                                    |project| project.title.clone(),
                                )
                            } else if self.library.open {
                                match self.library.root_count() {
                                    0 => "Add a folder to list its projects.".into(),
                                    1 => "1 folder".into(),
                                    count => format!("{count} folders"),
                                }
                            } else if self.batch.open {
                                "Prepare videos and resolution variants."
                                    .into()
                            } else if self.setup.is_some() {
                                self.creations.active.as_ref().map_or_else(
                                    || "Manual setup".to_string(),
                                    |name| format!("Creation preset  ·  {name}"),
                                )
                            } else {
                                "Turn a video into an editable Wallpaper Engine scene.".into()
                            };
                        // The menu needs about 560 points. Shorten the subtitle before they meet.
                        ui.set_max_width((ui.ctx().screen_rect().width() - 610.).max(140.));
                        ui.add(egui::Label::new(RichText::new(t(&subtitle)).color(pal().muted)).truncate());
                    });
                    self.navigation_bar(ui, ctx);
                });
            });
        egui::TopBottomPanel::bottom("status")
            .frame(
                Frame::new()
                    .fill(pal().surface)
                    .inner_margin(Margin::symmetric(20, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new((ui.available_width() - 115.0).max(120.0), 20.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            let text = if self.error {
                                self.status
                                    .lines()
                                    .find(|line| !line.trim().is_empty())
                                    .unwrap_or("Operation failed.")
                            } else {
                                t(&self.status)
                            };
                            ui.add(
                                egui::Label::new(RichText::new(text).color(if self.error {
                                    pal().danger
                                } else {
                                    pal().muted
                                }))
                                .wrap(),
                            )
                            .on_hover_text(&self.status);
                        },
                    );
                    let watching = self.workshop.as_ref().is_some_and(|w| w.watching);
                    if let Some(job) = &self.job
                        && !self.batch.running()
                        && ui
                            .button(t(if watching {
                                "Stop monitoring"
                            } else {
                                "Cancel job"
                            }))
                            .clicked()
                    {
                        job.cancel.store(true, Ordering::Relaxed);
                        self.say(if watching {
                            "Stopping the editor monitor…"
                        } else {
                            "Canceling"
                        });
                    }
                    if self.error && ui.button(t("Copy error")).clicked() {
                        ctx.copy_text(self.status.clone());
                    }
                });
                if let Some(job) = self.job.as_ref().filter(|_| {
                    self.batch.running() || self.workshop.as_ref().is_some_and(|w| w.watching)
                }) {
                    let bar = egui::ProgressBar::new(job.fraction.unwrap_or(0.0))
                        .animate(job.fraction.is_none())
                        .fill(pal().accent);
                    ui.add(if job.fraction.is_some() {
                        bar.show_percentage()
                    } else {
                        bar
                    });
                }
            });
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(pal().background)
                    .inner_margin(Margin::symmetric(22, 10)),
            )
            .show(ctx, |ui| {
                if self.job.is_some() && !self.batch.running() {
                    if let Some(manager) = &self.workshop
                        && manager.watching
                    {
                        manager.instructions(ui);
                    } else {
                        self.job_page(ui);
                    }
                    return;
                }
                if self.batch.open {
                    ScrollArea::vertical().id_salt("batch-scroll").show(ui, |ui| self.batch_ui(ui, ctx));
                    return;
                }
                if self.library.open {
                    self.library_ui(ui);
                    return;
                }
                if self.workshop.is_none()
                    && self.project_tools.is_none()
                    && self.extras.is_none()
                    && self.settings.is_none()
                    && let Some(setup) = self.setup.take()
                {
                    self.video_setup(ui, ctx, setup);
                    return;
                }
                ScrollArea::vertical()
                    .id_salt(if self.workshop.is_some() {
                        "workshop-scroll"
                    } else if self.project_tools.is_some() {
                        "project-tools-scroll"
                    } else if self.extras.is_some() {
                        "extras-scroll"
                    } else if self.settings.is_some() {
                        "settings-scroll"
                    } else {
                        "home-scroll"
                    })
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if let Some(manager) = self.workshop.take() {
                            self.workshop_ui(ui, ctx, manager);
                        } else if let Some(tools) = self.project_tools.take() {
                            self.project_tools_ui(ui, ctx, tools);
                        } else if let Some(extras) = self.extras.take() {
                            self.extras_ui(ui, ctx, extras);
                        } else if let Some(settings) = self.settings.take() {
                            self.edit_settings(ui, ctx, settings);
                        } else {
                            ui.vertical_centered(|ui| {
                                ui.set_max_width(ui.available_width().min(1220.));
                                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                    self.home(ui, ctx)
                                });
                            });
                        }
                    });
            });
        if self.displays.open && self.job.is_none() {
            self.display_window(ctx);
        }
        if self.job.is_none() {
            self.picture_window(ctx);
            self.weather_window(ctx);
        }
    }
}

/// The settings shown first. Extra layers add their own short lists.
fn is_simple(key: &str) -> bool {
    const KEYS: [&str; 25] = [
        "show_title", "title_text", "title_size", "title_color",
        "show_clock", "clock_24h", "clock_size", "clock_color",
        "show_date", "overlay_color", "audio_mute", "audio_volume",
        "rain_enabled", "snow_enabled", "show_fog", "lightning_enabled",
        "bloom_enabled", "vignette_enabled", "grain", "mouse_parallax",
        "visualizer_enabled", "music_panel", "scene_tint", "show_cursor",
        "reduced_motion",
    ];
    key.starts_with("creator_")
        || key
            .strip_prefix("resonant_")
            .is_some_and(|key| KEYS.contains(&key) || key.starts_with("recipe_"))
}

fn groups(specs: &Values) -> Vec<(String, Vec<String>)> {
    let mut keys: Vec<_> = specs.iter().collect();
    keys.sort_by_key(|(_, value)| value["order"].as_i64().unwrap_or(0));
    let mut groups = vec![("General".into(), Vec::new())];
    for (key, spec) in keys {
        if spec["type"] == "group" {
            groups.push((
                spec["text"].as_str().unwrap_or("Wallpaper").into(),
                Vec::new(),
            ));
        } else if spec.get("value").is_some()
            && ["textinput", "bool", "combo", "slider", "color"]
                .contains(&spec["type"].as_str().unwrap_or(""))
        {
            groups.last_mut().unwrap().1.push(key.clone());
        }
    }
    groups
}

fn paint_value(ui: &mut Ui, spec: &Value, value: &mut Value) {
    match spec["type"].as_str().unwrap_or("") {
        "bool" => {
            let mut checked = value.as_bool().unwrap_or_default();
            let label = t(if checked { "On" } else { "Off" });
            if ui.checkbox(&mut checked, label).changed() {
                *value = json!(checked);
            }
        }
        "textinput" => {
            let mut text = value.as_str().unwrap_or_default().to_owned();
            if ui
                .add(theme::field(&mut text).desired_width(320.0))
                .changed()
            {
                *value = json!(text);
            }
        }
        "slider" => {
            let min = spec["min"].as_f64().unwrap_or_default();
            let max = spec["max"].as_f64().unwrap_or(100.0);
            let mut number = value.as_f64().unwrap_or(min);
            // Only edits may clamp or snap, otherwise drawing the page would change saved values.
            let mut widget = egui::Slider::new(&mut number, min..=max)
                .clamping(egui::SliderClamping::Edits);
            if let Some(step) = spec["step"].as_f64().filter(|step| *step > 0.0) {
                widget = widget.step_by(step);
            }
            if ui.add(widget).changed() {
                *value = json!((number * 1e6).round() / 1e6);
            }
        }
        "combo" => {
            if let Some(options) = spec["options"].as_array() {
                let label = options
                    .iter()
                    .find(|option| option["value"] == *value)
                    .and_then(|option| option["label"].as_str())
                    .unwrap_or("Select a value")
                    .to_owned();
                ComboBox::from_id_salt("value")
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        for choice in options {
                            ui.selectable_value(
                                value,
                                choice["value"].clone(),
                                choice["label"].as_str().unwrap_or_default(),
                            );
                        }
                    });
            }
        }
        "color" => {
            let mut rgb = project::parse_color(value).unwrap_or([1.0; 3]);
            ui.horizontal(|ui| {
                let mut changed = ui.color_edit_button_rgb(&mut rgb).changed();
                let id = ui.id().with("hex");
                let preview = rgb.map(|channel| (channel * 255.0).round() as u8);
                let formatted = format!("#{:02X}{:02X}{:02X}", preview[0], preview[1], preview[2]);
                let mut hex = ui
                    .memory(|mem| mem.has_focus(id))
                    .then(|| ui.data(|data| data.get_temp::<String>(id)))
                    .flatten()
                    .unwrap_or(formatted);
                let field = ui.add(
                    theme::field(&mut hex)
                        .id(id)
                        .char_limit(7)
                        .desired_width(80.0),
                );
                if field.changed()
                    && let Some(s) = hex
                        .trim()
                        .strip_prefix('#')
                        .or(Some(hex.trim()))
                        .filter(|s| s.len() == 6)
                    && let Ok(parsed) = u32::from_str_radix(s, 16)
                {
                    rgb = [
                        ((parsed >> 16) & 255) as f32 / 255.0,
                        ((parsed >> 8) & 255) as f32 / 255.0,
                        (parsed & 255) as f32 / 255.0,
                    ];
                    changed = true;
                }
                if field.has_focus() {
                    ui.data_mut(|data| data.insert_temp(id, hex));
                }
                if changed {
                    *value = json!(format!("{:.5} {:.5} {:.5}", rgb[0], rgb[1], rgb[2]));
                }
            });
        }
        _ => {}
    }
}

fn labeled(ui: &mut Ui, label: &str, view: impl FnOnce(&mut Ui)) {
    if ui.available_width() < 365. {
        muted(ui, label);
        ui.horizontal_wrapped(view);
    } else {
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                vec2(144., ui.spacing().interact_size.y),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(144.);
                    muted(ui, label);
                },
            );
            view(ui);
        });
    }
}

fn select<T: Choice>(
    ui: &mut Ui,
    id: &str,
    label: &str,
    value: &mut T,
    enabled: impl Fn(T) -> bool,
) {
    labeled(ui, label, |ui| {
        ComboBox::from_id_salt(id)
            .width(ui.available_width().clamp(140., 260.))
            .wrap_mode(egui::TextWrapMode::Truncate)
            .selected_text(t(value.label()))
            .show_ui(ui, |ui| {
                for &item in T::ITEMS.iter().filter(|&&item| enabled(item)) {
                    ui.selectable_value(value, item, t(item.label()));
                }
            });
    });
}

fn optional_u32(
    ui: &mut Ui,
    id: &str,
    label: &str,
    value: &mut Option<u32>,
    default: u32,
    range: std::ops::RangeInclusive<u32>,
) {
    ui.push_id(Id::new(id), |ui| {
        ui.horizontal_wrapped(|ui| {
            let mut on = value.is_some();
            if ui.checkbox(&mut on, label).changed() {
                *value = on.then_some(default);
            }
            if let Some(number) = value {
                ui.add(egui::DragValue::new(number).range(range));
            } else {
                muted(ui, "Auto");
            }
        });
    });
}

fn advanced_gif(ui: &mut Ui, gif: &mut media::GifSettings) {
    egui::CollapsingHeader::new(t("Advanced GIF maker"))
        .default_open(true)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(t("Presets"));
                if ui.button(t("Small")).clicked() {
                    *gif = media::GifSettings {
                        size: 160,
                        fps: 8,
                        colors: 64,
                        ..Default::default()
                    };
                }
                if ui.button(t("Balanced")).clicked() {
                    *gif = Default::default();
                }
                if ui.button(t("Detailed")).clicked() {
                    *gif = media::GifSettings {
                        size: 384,
                        fps: 20,
                        dither: media::GifDither::Sierra,
                        ..Default::default()
                    };
                }
            });
            select(ui, "gif-motion", "Playback", &mut gif.motion, |_| true);
            labeled(ui, "Speed", |ui| {
                ui.add(
                    egui::Slider::new(&mut gif.speed, 0.5..=2.0)
                        .step_by(0.05)
                        .suffix("x"),
                );
            });
            labeled(ui, "Frame rate", |ui| {
                ui.add(egui::Slider::new(&mut gif.fps, 5..=30).suffix(" fps"));
            });
            labeled(ui, "Longest side", |ui| {
                ui.add(
                    egui::Slider::new(&mut gif.size, 128..=512)
                        .step_by(8.0)
                        .suffix(" px"),
                );
            });
            ui.checkbox(&mut gif.square, t("Crop to square"));
            if gif.square {
                labeled(ui, "Crop position", |ui| {
                    ui.add(egui::Slider::new(&mut gif.focus, 0.0..=1.0).max_decimals(2))
                        .on_hover_text(tip("0 is left or top, 0.5 is center, 1 is right or bottom."));
                });
            }
            labeled(ui, "Colors", |ui| {
                ui.add(egui::Slider::new(&mut gif.colors, 16..=256));
            });
            select(ui, "gif-dither", "Dithering", &mut gif.dither, |_| true);
        });
}

fn thumbnail_picker(ui: &mut Ui, setup: &mut Setup) {
    section(ui, "Thumbnail");
    let options = &mut setup.options;
    ui.horizontal_wrapped(|ui| {
        for &mode in ThumbnailMode::ITEMS {
            ui.selectable_value(&mut options.thumbnail_mode, mode, t(mode.label()));
        }
    });
    if options.thumbnail_mode == ThumbnailMode::Custom {
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Choose image...")).clicked()
                && let Some(path) = FileDialog::new()
                    .set_title("Choose a thumbnail")
                    .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
                    .pick_file()
            {
                options.thumbnail_image = Some(path);
                setup.preview = None;
            }
            if let Some(path) = &options.thumbnail_image {
                ui.label(path.file_name().unwrap_or_default().to_string_lossy())
                    .on_hover_text(path.display().to_string());
            } else {
                muted(ui, "PNG, JPEG or WebP");
            }
        });
        if options.thumbnail_image.is_none() {
            setup.preview = None;
            return;
        }
    } else {
        let gif = options.thumbnail_mode == ThumbnailMode::Gif;
        let length = options.clip_length(&setup.source);
        let step = setup.source.video.fps().map_or(0.25, |fps| 1.0 / fps) / options.playback_rate();
        let limit = (length.unwrap_or(86400.0) - if gif { 0.2 } else { step }).max(0.0);
        let time = options.thumbnail.get_or_insert(0.0);
        *time = time.min(limit);
        ui.horizontal_wrapped(|ui| {
            ui.label(t(if gif { "GIF start" } else { "Frame time" }));
            ui.spacing_mut().slider_width = (ui.available_width() - 166.0).clamp(92.0, 620.0);
            ui.add(
                egui::Slider::new(time, 0.0..=limit)
                    .max_decimals(5)
                    .suffix(" s"),
            );
            if ui
                .small_button("<")
                .on_hover_text(tip("Previous frame"))
                .clicked()
            {
                *time = (*time - step).max(0.0);
            }
            if ui.small_button(">").on_hover_text(tip("Next frame")).clicked() {
                *time = (*time + step).min(limit);
            }
        });
        if gif {
            let remaining = (length.unwrap_or(86400.0) - *time).clamp(0.2, 10.0);
            let mut duration = options.gif_duration.unwrap_or(3.0).min(remaining);
            ui.horizontal_wrapped(|ui| {
                ui.label(t("GIF length"));
                if ui
                    .add(
                        egui::Slider::new(&mut duration, 0.2..=remaining)
                            .max_decimals(2)
                            .suffix(" s"),
                    )
                    .changed()
                {
                    options.gif_duration = Some(duration);
                }
            });
        }
        muted(ui, "Time starts at the beginning of the trimmed clip.");
    }
    if options.thumbnail_mode == ThumbnailMode::Gif {
        ui.separator();
        advanced_gif(ui, &mut setup.options.gif);
    }
}

fn thumbnail_preview(ui: &mut Ui, setup: &mut Setup, height: f32) {
    let options = &setup.options;
    match options.thumbnail_plan(&setup.source) {
        Ok(plan) => {
            if setup
                .preview
                .as_ref()
                .is_none_or(|preview| !preview.matches(&plan))
            {
                setup.preview = Some(Preview::new(Some(plan)));
            }

            setup
                .preview
                .as_mut()
                .unwrap()
                .show(ui, &setup.path, height);
        }
        Err(err) => {
            setup.preview = None;
            ui.colored_label(ui.visuals().error_fg_color, err.to_string());
        }
    }
}

fn optional_f64(
    ui: &mut Ui,
    id: &str,
    label: &str,
    value: &mut Option<f64>,
    default: f64,
    range: std::ops::RangeInclusive<f64>,
) {
    ui.push_id(Id::new(id), |ui| {
        ui.horizontal_wrapped(|ui| {
            let mut on = value.is_some();
            if ui.checkbox(&mut on, label).changed() {
                *value = on.then_some(default);
            }
            if let Some(number) = value {
                ui.add(
                    egui::DragValue::new(number)
                        .range(range)
                        .speed(0.05)
                        .max_decimals(3),
                );
            } else {
                muted(ui, "Auto");
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn saved_creation_applies_on_the_next_video_event() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("presets/control-resonant-1");
        fs::create_dir_all(root.join("assets"))?;
        let source_folder =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1");
        for name in ["control-look.json", "settings.json", "preset.json"] {
            fs::copy(source_folder.join(name), root.join(name))?;
        }
        let mut data = project::read_json(&root.join("settings.json"))?;
        data["assets"] = json!([]);
        project::write_json(&root.join("settings.json"), &data)?;
        let kit = Arc::new(Kit::load(root)?);
        let mut app = Creator::with_engine(temp.path().into(), kit.clone(), None);
        let path = temp.path().join("next.mp4");
        let mut cmd = media::command("ffmpeg");
        cmd.args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=320x180:r=30:d=1",
        ])
        .arg(&path);
        assert!(cmd.status()?.success());
        let source = media::probe(&path, &AtomicBool::new(false))?;
        let setup = Setup {
            path: temp.path().join("old.mp4"),
            source: source.clone(),
            options: Encode {
                title: "old".into(),
                fps: Some(24.0),
                thumbnail_mode: ThumbnailMode::Gif,
                ..Default::default()
            },
            folder: temp.path().into(),
            preview: None,
            comparison: Default::default(),
            looping: Default::default(),
            framing: Default::default(),
            perf: Default::default(),
            previous_codec: Codec::Auto,
            page: Default::default(),
            control: true,
            apply: false,
        };
        app.creation_name = "Studio".into();
        app.drafts[1].insert("resonant_glitch_enabled".into(), json!(true));
        app.drafts[1].insert("resonant_glitch_strength".into(), json!(0.72));
        app.save_creation(&setup)?;
        drop(app);
        let mut app = Creator::with_engine(temp.path().into(), kit, None);
        let (tx, rx) = mpsc::channel();
        app.job = Some(Job {
            name: "Probe".into(),
            started: Instant::now(),
            events: rx,
            cancel: Arc::default(),
            fraction: None,
        });
        tx.send(Event::Ready(path, source, Hardware::default(), Ok(())))
            .unwrap();
        app.poll();
        assert!(!app.error, "{}", app.status);
        let setup = app.setup.as_ref().unwrap();
        assert_eq!(setup.folder, temp.path());
        assert_eq!(setup.options.title, "next");
        assert_eq!(setup.options.fps, Some(24.0));
        assert_eq!(setup.options.thumbnail_mode, ThumbnailMode::Gif);
        assert_eq!(app.drafts[1]["resonant_glitch_enabled"], true);
        assert_eq!(app.drafts[1]["resonant_glitch_strength"], 0.72);
        assert!(!app.drafts[1].contains_key("resonant_title_text"));
        let ctx = egui::Context::default();
        theme::setup(&ctx, None);
        ctx.style_mut(|style| style.animation_time = 0.0);
        let draw = |app: &mut Creator, events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(1600.0, 1400.0),
                )),
                events,
                ..Default::default()
            };
            ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let setup = app.setup.take().unwrap();
                    app.video_setup(ui, ctx, setup);
                });
            })
        };
        let click = |app: &mut Creator, label: &str| {
            let frame = draw(app, vec![]);
            let pos = frame
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == label => {
                        Some(t.visual_bounding_rect().center())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing control {label}"));
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            draw(
                app,
                vec![egui::Event::PointerMoved(pos), button(true), button(false)],
            );
            app.setup.as_ref().unwrap().prepared()
        };
        assert_eq!(click(&mut app, "Best").quality, Some(11));
        click(&mut app, "Encoder");
        assert_eq!(click(&mut app, "Frame reordering").bframes, Some(0));
        click(&mut app, "Color");
        let page = draw(&mut app, vec![]);
        assert!(page.shapes.iter().any(
            |s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="Output color space")
        ));
        click(&mut app, "Video");
        assert_eq!(click(&mut app, "2×").upscale, Some(2.0));
        click(&mut app, "Picture");
        assert_eq!(click(&mut app, "Crisp").picture.sharpen, 45);
        click(&mut app, "Video");
        let native = click(&mut app, "Native video");
        assert_eq!(native.codec, Codec::Copy);
        assert!(!native.picture.active());
        assert_eq!((native.upscale, native.fps), (None, None));
        assert_eq!(native.thumbnail_mode, ThumbnailMode::Gif);
        let restored = click(&mut app, "Encode & adjust");
        assert_eq!(restored.codec, Codec::Auto);
        assert_eq!(restored.picture.sharpen, 45);
        assert_eq!((restored.upscale, restored.fps), (Some(2.0), Some(24.0)));
        assert_eq!(click(&mut app, "Crop and framing").crop, None);
        click(&mut app, "Picture");
        app.setup.as_mut().unwrap().perf.stabilization = Some("Missing FFmpeg filters: vidstabdetect, vidstabtransform.".into());
        assert_eq!(click(&mut app, "Stabilize trimmed video").stabilization, None);
        app.setup.as_mut().unwrap().perf.stabilization = None;
        assert!(click(&mut app, "Stabilize trimmed video").stabilization.is_some());
        assert!(!click(&mut app, "Crop borders automatically").stabilization.unwrap().border_crop);
        click(&mut app, "Video");
        assert_eq!(click(&mut app, "Target MP4 size (MB)").target_size_mb, Some(100.0));
        let supports_stabilization = media::stabilization::missing_filters(&AtomicBool::new(false))?.is_empty();
        if !supports_stabilization {
            app.setup.as_mut().unwrap().options.stabilization = None;
        }
        click(&mut app, "Encoder");
        click(&mut app, "Compression comparison");
        click(&mut app, "Encode comparison samples");
        assert!(app.job.is_some());
        let deadline = Instant::now() + std::time::Duration::from_secs(30);
        while app.job.is_some() && Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(25));
            app.poll();
        }
        assert!(!app.error, "{}", app.status);
        assert!(app.setup.as_ref().unwrap().perf.compression.result.is_some());
        let frame = draw(&mut app, vec![]);
        assert!(frame.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "Zoom")));
        click(&mut app, "Pause");
        let crop = media::framing::Crop { left: 16, top: 8, right: 304, bottom: 172 };
        let mut setup = app.setup.take().unwrap();
        setup.options.playback_speed = Some(2.0);
        setup.options.crop = Some(crop);
        setup.options.framing_subject = Some(crop);
        app.save_creation(&setup)?;
        let persisted = creation::Library::load(&temp.path().join("creation-presets.json"))?;
        let restored = &persisted.entries["Studio"].video;
        assert_eq!(restored.playback_speed, Some(2.0));
        assert_eq!(restored.crop, Some(crop));
        assert_eq!(restored.framing_subject, Some(crop));
        assert_eq!(restored.target_size_mb, Some(100.0));
        assert_eq!(restored.stabilization, setup.options.stabilization);
        let legacy: Encode = serde_json::from_str(r#"{"start":0.1,"end":0.9}"#)?;
        assert_eq!(legacy.playback_rate(), 1.0);
        assert_eq!(legacy.crop, None);
        assert_eq!(legacy.stabilization, None);
        assert_eq!(legacy.target_size_mb, None);
        assert_eq!(legacy.clip_length(&setup.source), Some(0.8));
        app.setup = Some(setup);
        app.restore_draft();
        assert!(app.drafts[1].is_empty());
        Ok(())
    }
}
