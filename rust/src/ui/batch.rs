mod queue;

use super::*;
use crate::{
    creation::batch::{Destinations, Draft, Export, Intake, Overrides, Variant},
    media::Fit,
};

use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};

const SIZES: [(u32, u32); 4] = [(1920, 1080), (2560, 1440), (2560, 1080), (1080, 1920)];

#[derive(Serialize, Deserialize)]
enum State {
    Draft,
    Waiting(Plan),
    Active(Plan),
    Interrupted(String),
    Failed(String),
    Canceled(String),
    Complete(PathBuf),
}

#[derive(Clone, Serialize, Deserialize)]
struct Plan {
    destination: PathBuf,
    name: String,
    template: String,
    work: Option<f64>,
}

#[derive(Serialize, Deserialize)]
struct Row {
    id: u64,
    group: u64,
    item: Arc<Intake>,
    selected: bool,
    preset: Arc<creation::Creation>,
    preset_name: String,
    overrides: Overrides,
    variant: Option<Variant>,
    budget_mb: u32,
    state: State,
    last_stage: Option<String>,
}

impl Row {
    fn draft(&self) -> Draft<'_> {
        Draft {
            item: &self.item,
            recipe: &self.preset,
            overrides: &self.overrides,
            variant: self.variant,
            budget_mb: self.budget_mb,
            sequence: self.id,
        }
    }

    fn complete(&self) -> bool {
        matches!(self.state, State::Complete(_))
    }

    fn editable(&self) -> bool {
        !matches!(
            self.state,
            State::Complete(_) | State::Waiting(_) | State::Active(_)
        )
    }

    fn retryable(&self) -> bool {
        matches!(
            self.state,
            State::Failed(_) | State::Canceled(_) | State::Interrupted(_)
        )
    }
}

struct Active {
    id: u64,
    started: Instant,
    fraction: f32,
    stage: String,
    first_sample: Option<(Instant, f64)>,
    rate: Option<f64>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Panel {
    #[serde(skip)]
    pub open: bool,
    rows: Vec<Row>,
    last_id: u64,
    #[serde(skip)]
    baseline: Option<Arc<creation::Creation>>,
    #[serde(skip)]
    preset_name: Option<String>,
    #[serde(skip)]
    pending_replace: Option<u64>,
    destination: PathBuf,
    template: String,
    dimensions: [bool; 4],
    custom: bool,
    width: u32,
    height: u32,
    fit: Fit,
    #[serde(skip)]
    variant_error: Option<String>,
    paused: bool,
    #[serde(skip)]
    path: PathBuf,
    #[serde(skip)]
    lock: Option<File>,
    #[serde(skip)]
    saved: Option<Value>,
    #[serde(skip)]
    load_error: Option<String>,
    #[serde(skip)]
    save_error: Option<String>,
    #[serde(skip)]
    active: Option<Active>,
    #[serde(skip)]
    context: Option<egui::Context>,
    #[serde(skip)]
    finished_work: f64,
    #[serde(skip)]
    finished_seconds: f64,
    #[serde(skip)]
    pub(super) hardware_checked: bool,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            open: false,
            rows: Vec::new(),
            last_id: 0,
            baseline: None,
            preset_name: None,
            pending_replace: None,
            destination: PathBuf::new(),
            template: "{stem}-{size}-{seq}".into(),
            dimensions: [false; 4],
            custom: false,
            width: 1280,
            height: 720,
            fit: Fit::Pad,
            variant_error: None,
            paused: false,
            path: PathBuf::new(),
            lock: None,
            saved: None,
            load_error: None,
            save_error: None,
            active: None,
            context: None,
            finished_work: 0.0,
            finished_seconds: 0.0,
            hardware_checked: false,
        }
    }
}

impl Panel {
    pub fn receive(&mut self, items: Vec<Intake>) {
        if let Some(group) = self.pending_replace.take() {
            if let Some(item) = items.into_iter().next() {
                let item = Arc::new(item);
                for row in self
                    .rows
                    .iter_mut()
                    .filter(|row| row.group == group && row.editable())
                {
                    row.selected = item.source.is_ok();
                    row.item = item.clone();
                    if matches!(row.state, State::Draft) {
                        row.last_stage = None;
                    }
                }
            }
            return;
        }
        let Some(preset) = &self.baseline else {
            return;
        };
        for item in items {
            let selected =
                item.source.is_ok() && !self.rows.iter().any(|row| row.item.same_file(&item));
            self.last_id += 1;
            self.rows.push(Row {
                id: self.last_id,
                group: self.last_id,
                item: Arc::new(item),
                selected,
                preset: preset.clone(),
                preset_name: "Current settings".into(),
                overrides: Overrides::default(),
                variant: None,
                budget_mb: 0,
                state: State::Draft,
                last_stage: None,
            });
        }
    }

    fn duplicates(&self) -> Vec<bool> {
        self.rows
            .iter()
            .enumerate()
            .map(|(i, row)| {
                self.rows[..i]
                    .iter()
                    .any(|earlier| earlier.group != row.group && earlier.item.same_file(&row.item))
            })
            .collect()
    }

    fn expand(&mut self) -> Result<()> {
        let mut sizes: Vec<_> = SIZES
            .into_iter()
            .zip(self.dimensions)
            .filter_map(|(size, enabled)| enabled.then_some(size))
            .collect();
        if self.custom && !sizes.contains(&(self.width, self.height)) {
            sizes.push((self.width, self.height));
        }
        let variants = sizes
            .into_iter()
            .map(|(width, height)| Variant {
                width,
                height,
                fit: self.fit,
            })
            .collect::<Vec<_>>();
        anyhow::ensure!(!variants.is_empty(), "Choose one or more output sizes.");
        for variant in &variants {
            variant.validate()?;
        }
        let duplicates = self.duplicates();
        anyhow::ensure!(
            self.rows
                .iter()
                .zip(&duplicates)
                .any(|(row, duplicate)| row.selected
                    && row.variant.is_none()
                    && matches!(row.state, State::Draft)
                    && row.item.source.is_ok()
                    && !duplicate),
            "Select at least one valid source row without a variant."
        );
        let mut next = Vec::new();
        for (row, duplicate) in self.rows.drain(..).zip(duplicates) {
            if !row.selected
                || row.variant.is_some()
                || !matches!(row.state, State::Draft)
                || row.item.source.is_err()
                || duplicate
            {
                next.push(row);
                continue;
            }
            for variant in &variants {
                self.last_id += 1;
                next.push(Row {
                    id: self.last_id,
                    group: row.group,
                    item: row.item.clone(),
                    selected: true,
                    preset: row.preset.clone(),
                    preset_name: row.preset_name.clone(),
                    overrides: row.overrides.clone(),
                    variant: Some(*variant),
                    budget_mb: row.budget_mb,
                    state: State::Draft,
                    last_stage: None,
                });
            }
        }
        self.rows = next;
        Ok(())
    }

    fn apply_selected(&mut self, name: &str, recipe: Arc<creation::Creation>) {
        for row in self
            .rows
            .iter_mut()
            .filter(|row| row.selected && row.editable())
        {
            row.preset = recipe.clone();
            row.preset_name = name.into();
        }
    }

    fn resolve_export(
        row: &Row,
        plan: &Plan,
        presets: &Path,
        hardware: &Hardware,
    ) -> Result<Export> {
        row.item.validate_file()?;
        anyhow::ensure!(
            plan.destination.is_dir(),
            "The batch output folder is unavailable."
        );
        let target = plan.destination.join(&plan.name);
        anyhow::ensure!(
            !target.try_exists()?,
            "The reserved folder already exists: {}",
            target.display()
        );
        let output = row.draft().resolve(hardware, &plan.template)?;
        let kit = Arc::new(row.preset.kit_for(presets)?);
        kit.composition.ensure_writable()?;
        let mut values = row.preset.settings.clone();
        values.retain(|key, value| {
            kit.specs()
                .get(key)
                .is_some_and(|s| project::valid(s, value))
        });
        if values.get("resonant_title_text").and_then(Value::as_str) == Some("") {
            values.remove("resonant_title_text");
        }
        Ok(Export {
            id: row.id,
            input: row.item.path.clone(),
            destination: plan.destination.clone(),
            name: plan.name.clone(),
            kit,
            control: row.preset.control,
            values,
            output,
        })
    }

    fn schedule(&mut self, hardware: &Hardware, retry: Option<u64>) -> Result<()> {
        let destination = project::library::canonical(&self.destination)
            .context("Choose an existing batch output folder.")?;
        let mut destinations = Destinations::new(&destination)?;
        for row in &self.rows {
            if let State::Waiting(plan) | State::Active(plan) = &row.state
                && plan.destination == destination {
                    destinations.keep(&plan.name);
                }
        }
        let duplicates = self.duplicates();
        let mut added = false;
        for (row, duplicate) in self.rows.iter_mut().zip(duplicates) {
            let ready = match retry {
                Some(id) => row.id == id && row.retryable(),
                None => row.selected && matches!(row.state, State::Draft),
            };
            if !ready || duplicate || row.item.source.is_err() {
                continue;
            }
            let plan = (|| -> Result<Plan> {
                row.item.validate_file()?;
                let output = row.draft().resolve(hardware, &self.template)?;
                Ok(Plan {
                    destination: destination.clone(),
                    name: destinations.reserve(&output.video.title)?,
                    template: self.template.clone(),
                    work: output.work,
                })
            })();
            match plan {
                Ok(plan) => {
                    row.state = State::Waiting(plan);
                    row.last_stage = None;
                    added = true;
                }
                Err(error) => row.state = State::Failed(format!("{error:#}")),
            }
        }
        anyhow::ensure!(added, "No selected rows are ready. Check the row messages.");
        Ok(())
    }
}

impl Creator {
    pub(super) fn open_batch(&mut self) {
        if self.setup.is_none() {
            self.restore_draft();
        }
        self.batch.open = true;
        if self.batch.destination.as_os_str().is_empty() {
            self.batch.destination = self.output.clone();
        }
        let kit = self.next_kit(self.control);
        self.batch.baseline = Some(Arc::new(creation::Creation {
            kit: kit.root.clone(),
            control: self.control,
            settings: self.drafts[usize::from(self.control)].clone(),
            modules: (!kit.composition.document.is_null())
                .then(|| kit.composition.selected.clone()),
            video: Encode::default(),
            folder: self.output.clone(),
            apply: false,
        }));
        self.batch.preset_name = self.creations.active.clone();
    }

    pub(super) fn accept_drop(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        if paths.is_empty() {
            return;
        }
        if self.job.is_some() || self.settings.is_some() || self.workshop.is_some() {
            self.say("Finish or close the current screen, then drop your files again.");
            return;
        }
        if let [path] = paths.as_slice() {
            let project = if path.is_dir() {
                path.join("project.json")
            } else {
                path.clone()
            };
            if project
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("project.json"))
                && project.is_file()
            {
                self.batch.open = false;
                self.project_tools = None;
                if let Err(error) = self.open_library_project(project) {
                    self.fail(error);
                }
                return;
            }
        }
        // The drop opens its own screen, so leave any browser that would cover it.
        self.library.open = false;
        self.project_tools = None;
        if self.batch.open || paths.len() > 1 {
            if !self.batch.open {
                self.open_batch();
            }
            self.batch_intake(paths, None, ctx);
        } else if let Some(path) = paths.into_iter().next() {
            self.open_source(path, ctx);
        }
    }

    fn batch_intake(&mut self, paths: Vec<PathBuf>, replace: Option<u64>, ctx: &egui::Context) {
        self.batch.pending_replace = replace;
        let previous = self.hardware.clone();
        self.spawn(
            "Reading batch videos",
            move |cancel, _, _| {
                let mut items = Vec::new();
                for mut path in paths {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    // A picture that can't be converted shows up as an unreadable source.
                    if let Ok(video) =
                        media::stills::clip(&path, &Default::default(), cancel, |_, _| {})
                    {
                        path = video;
                    }
                    let item = Intake::read(path, cancel);
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    items.push(item);
                }
                let hardware = if items.iter().any(|item| item.source.is_ok())
                    && !cancel.load(Ordering::Relaxed)
                {
                    media::detect(cancel).unwrap_or(previous)
                } else {
                    previous
                };
                Ok(Event::BatchIntake(items, hardware))
            },
            ctx,
        );
    }

    fn export_batch(&mut self, ctx: &egui::Context) -> Result<()> {
        self.schedule_batch(ctx, None)
    }

    fn schedule_batch(&mut self, ctx: &egui::Context, retry: Option<u64>) -> Result<()> {
        self.batch.save()?;
        let scheduled = self.batch.schedule(&self.hardware, retry);
        self.batch.save()?;
        scheduled?;
        self.batch.context = Some(ctx.clone());
        self.dispatch_batch();
        Ok(())
    }

    fn pause_batch(&mut self) {
        self.batch.paused = true;
        self.batch.persist();
    }

    fn resume_batch(&mut self, ctx: &egui::Context) {
        self.batch.paused = false;
        self.batch.context = Some(ctx.clone());
        if self.batch.persist() {
            self.dispatch_batch();
        } else {
            self.batch.paused = true;
        }
    }

    pub(super) fn pause_batch_on_close(&mut self) {
        if self.batch.running() || self.batch.context.is_some() {
            self.pause_batch();
        }
    }

    fn cancel_batch_row(&mut self, id: u64) {
        let Some(row) = self.batch.rows.iter_mut().find(|row| row.id == id) else {
            return;
        };
        match &row.state {
            State::Waiting(_) => {
                row.state = State::Canceled("Canceled before dispatch.".into());
                self.batch.persist();
            }
            State::Active(_) => {
                if let Some(job) = &self.job {
                    job.cancel.store(true, Ordering::Relaxed);
                }
            }
            _ => {}
        }
    }

    pub(super) fn batch_ui(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let mut add = false;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!self.batch.running(), egui::Button::new(t("Back")))
                .clicked()
            {
                self.batch.open = false;
            }
            add = ui
                .add_enabled(
                    !self.batch.running() && self.batch.load_error.is_none(),
                    egui::Button::new(t("Add videos…")),
                )
                .clicked();
            if ui.button(t("Output folder…")).clicked()
                && let Some(path) = FileDialog::new()
                    .set_title("Choose the batch output folder")
                    .pick_folder()
            {
                self.batch.destination = path;
            }
            if self.batch.destination.as_os_str().is_empty() {
                muted(ui, "Choose an output folder");
            } else {
                muted(ui, shown(&self.batch.destination));
            }
        });
        if let Some(error) = &self.batch.load_error {
            ui.colored_label(pal().danger, error);
            return;
        }
        if let Some(error) = &self.batch.save_error {
            ui.colored_label(
                pal().danger,
                format!("Queue could not be saved: {error}"),
            );
        }
        let waiting = self
            .batch
            .rows
            .iter()
            .filter(|row| matches!(row.state, State::Waiting(_)))
            .count();
        if waiting > 0
            || self.batch.running()
            || self.batch.paused
            || self.batch.rows.iter().any(|row| row.complete())
        {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("{waiting} waiting"));
                let eta = self.batch.remaining().map_or_else(
                    || "Time remaining unknown".into(),
                    |seconds| format!("About {} s remaining", seconds.ceil() as u64),
                );
                muted(
                    ui,
                    if self.batch.paused && self.batch.running() {
                        "Pausing after the current job".into()
                    } else if self.batch.paused {
                        "Queue paused".into()
                    } else {
                        eta
                    },
                );
                if self.batch.paused {
                    if ui.button(t("Resume queue")).clicked() {
                        self.resume_batch(ctx);
                    }
                } else if (waiting > 0 || self.batch.running())
                    && ui.button(t("Pause after current job")).clicked()
                {
                    self.pause_batch();
                }
            });
        }
        if add
            && let Some(paths) = source_dialog("Choose wallpaper videos or pictures")
                .add_filter("All files", &["*"])
                .pick_files()
        {
            self.batch_intake(paths, None, ctx);
            return;
        }
        if self.batch.rows.is_empty() {
            muted(ui, "Drop video files here or choose Add videos.");
            self.batch.persist();
            return;
        }

        let duplicates = self.batch.duplicates();
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Select valid inputs")).clicked() {
                for (row, duplicate) in self.batch.rows.iter_mut().zip(&duplicates) {
                    row.selected = row.editable() && row.item.source.is_ok() && !duplicate;
                }
            }
            if ui.button(t("Clear selection")).clicked() {
                for row in &mut self.batch.rows {
                    row.selected = false;
                }
            }
        });
        card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(t("Creation preset"));
                ComboBox::from_id_salt("batch-shared-preset")
                    .selected_text(
                        self.batch
                            .preset_name
                            .as_deref()
                            .unwrap_or("Current settings"),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.batch.preset_name, None, t("Current settings"));
                        for name in self.creations.entries.keys() {
                            ui.selectable_value(
                                &mut self.batch.preset_name,
                                Some(name.clone()),
                                name,
                            );
                        }
                    });
                if ui.button(t("Apply to selected")).clicked() {
                    let selected = self.batch.preset_name.clone();
                    let name = selected.as_deref();
                    let recipe = name
                        .and_then(|name| self.creations.entries.get(name))
                        .cloned()
                        .map(Arc::new)
                        .or_else(|| self.batch.baseline.clone());
                    if let Some(recipe) = recipe {
                        self.batch
                            .apply_selected(name.unwrap_or("Current settings"), recipe);
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(t("Filename template"));
                ui.text_edit_singleline(&mut self.batch.template);
                muted(
                    ui,
                    "{stem} source name  ·  {size} pixels  ·  {seq} row number",
                );
            });
        });
        ui.collapsing("Resolution variants", |ui| {
            ui.horizontal_wrapped(|ui| {
                for ((w, h), enabled) in SIZES.into_iter().zip(&mut self.batch.dimensions) {
                    ui.checkbox(enabled, format!("{w} × {h}"));
                }
                ui.checkbox(&mut self.batch.custom, t("Custom"));
                ui.add_enabled_ui(self.batch.custom, |ui| {
                    dimension(ui, &mut self.batch.width, &mut self.batch.height);
                });
                fit_picker(ui, "batch-variant-fit", &mut self.batch.fit);
                if ui.button(t("Expand selected source rows")).clicked() {
                    self.batch.variant_error = self.batch.expand().err().map(|err| err.to_string());
                }
            });
            if let Some(message) = &self.batch.variant_error {
                ui.colored_label(pal().danger, message);
            }
        });

        let mut remove = None;
        let mut replace = None;
        let mut ready = false;
        let mut action = None;
        let active = self.batch.active.as_ref();
        let working = self.job.is_some();
        let canceling = self
            .job
            .as_ref()
            .is_some_and(|job| job.cancel.load(Ordering::Relaxed));
        let duplicates = self.batch.duplicates();
        for (row, duplicate) in self.batch.rows.iter_mut().zip(duplicates) {
            ui.push_id(row.id, |ui| {
                card(ui, |ui| {
                    draw_row(ui, row, duplicate, &mut remove, &mut replace, working);
                    match &row.state {
                        State::Waiting(_) => {
                            ui.horizontal_wrapped(|ui| {
                                for (label, command) in [
                                    ("Move up", RowAction::Up),
                                    ("Move down", RowAction::Down),
                                    ("Cancel job", RowAction::Cancel),
                                ] {
                                    if ui.button(label).clicked() {
                                        action = Some((row.id, command));
                                    }
                                }
                            });
                        }
                        State::Active(_) => {
                            if let Some(active) = active {
                                ui.add(
                                    egui::ProgressBar::new(active.fraction)
                                        .show_percentage()
                                        .text(&active.stage),
                                );
                            }
                            if ui
                                .add_enabled(
                                    !canceling,
                                    egui::Button::new(t(if canceling {
                                        "Canceling…"
                                    } else {
                                        "Cancel job"
                                    })),
                                )
                                .clicked()
                            {
                                action = Some((row.id, RowAction::Cancel));
                            }
                        }
                        _ if row.retryable() && !duplicate && row.item.source.is_ok()
                            && ui.button(t("Retry job")).clicked() => {
                                action = Some((row.id, RowAction::Retry));
                            }
                        _ => {}
                    }
                    if row.preset_name != "Current settings"
                        && !self.creations.entries.contains_key(&row.preset_name)
                    {
                        muted(ui, "Preset removed from library. Using the saved settings.");
                    }
                    if !duplicate && row.editable() && row.item.source.is_ok() {
                        match row.draft().resolve(&self.hardware, &self.batch.template) {
                            Ok(output) => {
                                ready |= row.selected && matches!(row.state, State::Draft);
                                muted(
                                    ui,
                                    format!(
                                        "{} · {} × {}",
                                        output.video.title, output.size.0, output.size.1
                                    ),
                                );
                                let video = &output.video;
                                let end = video
                                    .end
                                    .map_or("clip end".into(), |end| format!("{end:.2} s"));
                                muted(
                                    ui,
                                    format!(
                                        "{} · {:.2} s to {end} · {} thumbnail",
                                        video.audio.label(),
                                        video.start.unwrap_or(0.0),
                                        video.thumbnail_mode.label(),
                                    ),
                                );
                                if !output.notes.is_empty() {
                                    muted(ui, output.notes.join(" · "));
                                }
                            }
                            Err(error) => {
                                ui.colored_label(pal().danger, error.to_string());
                            }
                        }
                    }
                });
            });
        }
        if let Some((id, command)) = action {
            match command {
                RowAction::Up => self.batch.move_waiting(id, true),
                RowAction::Down => self.batch.move_waiting(id, false),
                RowAction::Cancel => self.cancel_batch_row(id),
                RowAction::Retry => {
                    if let Err(error) = self.schedule_batch(ctx, Some(id)) {
                        self.fail(error);
                    }
                }
            }
        }
        self.batch.persist();
        if let Some(id) = remove {
            self.batch.rows.retain(|row| row.id != id);
            self.batch.persist();
        }
        if let Some(group) = replace
            && let Some(path) = source_dialog("Replace a batch source")
                .add_filter("All files", &["*"])
                .pick_file()
        {
            self.batch_intake(vec![path], Some(group), ctx);
            return;
        }
        if ui
            .add_enabled_ui(ready && self.batch.destination.is_dir(), |ui| {
                primary(ui, "Export selected")
            })
            .inner
            && let Err(error) = self.export_batch(ctx)
        {
            self.fail(error);
        }
    }
}

enum RowAction {
    Up,
    Down,
    Cancel,
    Retry,
}

fn dimension(ui: &mut Ui, width: &mut u32, height: &mut u32) {
    ui.add(egui::DragValue::new(width).range(16..=8192).speed(2));
    ui.label("×");
    ui.add(egui::DragValue::new(height).range(16..=8192).speed(2));
}

fn fit_picker(ui: &mut Ui, id: &str, fit: &mut Fit) {
    ComboBox::from_id_salt(id)
        .selected_text(t(fit.label()))
        .show_ui(ui, |ui| {
            for &mode in Fit::ITEMS {
                ui.selectable_value(fit, mode, t(mode.label()));
            }
        });
}

fn draw_row(
    ui: &mut Ui,
    row: &mut Row,
    duplicate: bool,
    remove: &mut Option<u64>,
    replace: &mut Option<u64>,
    working: bool,
) {
    let source = row.item.source.as_ref();
    let editable = row.editable();
    ui.horizontal_wrapped(|ui| {
        ui.add_enabled(
            !duplicate && editable && source.is_ok(),
            egui::Checkbox::without_text(&mut row.selected),
        );
        let path = &row.item.path;
        ui.strong(path.file_name().unwrap_or_default().to_string_lossy())
            .on_hover_text(path.display().to_string());
        if let Ok(source) = source {
            let length = source.seconds.map_or("Unknown duration".into(), |seconds| {
                format!("{seconds:.2} s")
            });
            muted(
                ui,
                format!(
                    "{} × {} · {length} · {}",
                    source.video.width, source.video.height, row.preset_name
                ),
            );
        }
        if editable && !working && ui.button(t("Relink source…")).clicked() {
            *replace = Some(row.group);
        }
        if !matches!(row.state, State::Waiting(_) | State::Active(_))
            && ui.button(t("Remove")).clicked()
        {
            *remove = Some(row.id);
        }
    });
    if duplicate {
        ui.colored_label(pal().danger, t("Duplicate source"));
    }
    if let Err(message) = source {
        ui.colored_label(pal().danger, message);
    }
    match &row.state {
        State::Waiting(plan) => {
            ui.label(format!(
                "Waiting · {}",
                plan.destination.join(&plan.name).display()
            ));
        }
        State::Active(_) => {
            ui.label(t("Exporting"));
        }
        State::Complete(path) => {
            ui.label(format!("Saved {}", path.display()));
        }
        State::Failed(error) => {
            ui.colored_label(pal().danger, error);
        }
        State::Interrupted(error) | State::Canceled(error) => {
            ui.label(error);
        }
        State::Draft => {}
    }
    if let Some(stage) = &row.last_stage {
        muted(ui, format!("Last completed stage · {stage}"));
    }
    if !editable || duplicate || source.is_err() {
        return;
    }
    let overrides = &mut row.overrides;
    let count = [
        overrides.audio.is_some(),
        overrides.start.is_some(),
        overrides.end.is_some(),
        overrides.thumbnail_mode.is_some(),
        overrides.thumbnail.is_some(),
    ]
    .into_iter()
    .filter(|value| *value)
    .count();
    ui.collapsing(format!("Job settings · {count} overrides"), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Audio"));
            ComboBox::from_id_salt("batch-audio")
                .selected_text(overrides.audio.map_or("Inherit", |mode| mode.label()))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut overrides.audio, None, t("Inherit"));
                    for &mode in Audio::ITEMS {
                        ui.selectable_value(&mut overrides.audio, Some(mode), t(mode.label()));
                    }
                });
            let duration = source
                .ok()
                .and_then(|source| source.seconds)
                .unwrap_or(60.0);
            optional_time(
                ui,
                "Trim start",
                &mut overrides.start,
                row.preset.video.start.unwrap_or(0.0),
            );
            optional_time(
                ui,
                "Trim end",
                &mut overrides.end,
                row.preset.video.end.unwrap_or(duration),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Thumbnail"));
            ComboBox::from_id_salt("batch-thumbnail")
                .selected_text(
                    overrides
                        .thumbnail_mode
                        .map_or("Inherit", |mode| mode.label()),
                )
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut overrides.thumbnail_mode, None, t("Inherit"));
                    for mode in [ThumbnailMode::Frame, ThumbnailMode::Gif] {
                        ui.selectable_value(
                            &mut overrides.thumbnail_mode,
                            Some(mode),
                            mode.label(),
                        );
                    }
                });
            optional_time(
                ui,
                "Time from trim start",
                &mut overrides.thumbnail,
                row.preset.video.thumbnail.unwrap_or(0.0),
            );
            if ui.button(t("Reset overrides")).clicked() {
                *overrides = Overrides::default();
            }
        });
        ui.horizontal_wrapped(|ui| {
            if let Some(variant) = &mut row.variant {
                ui.label(t("Variant"));
                dimension(ui, &mut variant.width, &mut variant.height);
                fit_picker(ui, "batch-row-fit", &mut variant.fit);
            }
            ui.label(t("MP4 budget (MB)"));
            ui.add(egui::DragValue::new(&mut row.budget_mb).range(0..=100_000));
            muted(ui, "0 = unlimited");
        });
    });
}

fn optional_time(ui: &mut Ui, label: &str, value: &mut Option<f64>, initial: f64) {
    let mut enabled = value.is_some();
    if ui.checkbox(&mut enabled, label).changed() {
        *value = enabled.then_some(initial);
    }
    if let Some(time) = value {
        ui.add(
            egui::DragValue::new(time)
                .speed(0.05)
                .range(0.0..=f64::MAX)
                .suffix(" s"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::ensure;
    use std::{fs, time::Instant};

    fn row_error(row: &Row) -> Option<&str> {
        match &row.state {
            State::Failed(error) | State::Canceled(error) | State::Interrupted(error) => {
                Some(error)
            }
            _ => None,
        }
    }

    fn clip(path: &Path) -> Result<()> {
        timed_clip(path, 1)
    }

    fn timed_clip(path: &Path, seconds: u32) -> Result<()> {
        fs::create_dir_all(path.parent().unwrap())?;
        let status = media::command("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                &format!("testsrc2=s=320x180:r=24:d={seconds}"),
                "-f",
                "lavfi",
                "-i",
                &format!("sine=frequency=440:duration={seconds}"),
                "-c:v",
                "libx264",
                "-threads",
                "1",
                "-c:a",
                "aac",
            ])
            .arg(path)
            .status()?;
        ensure!(status.success(), "Fixture encode failed");
        Ok(())
    }

    fn settle(app: &mut Creator) -> Result<()> {
        let start = Instant::now();
        while app.job.is_some() {
            ensure!(
                start.elapsed() < Duration::from_secs(90),
                "Timed out: {}",
                app.status
            );
            app.poll();
            thread::sleep(Duration::from_millis(15));
        }
        Ok(())
    }

    #[test]
    fn batch_pause_reorder_cancel_and_retry() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let kit = Arc::new(Kit::load(base.join("presets/control-resonant-1"))?);
        let mut app = Creator::with_engine(root.into(), kit, None);
        let ctx = egui::Context::default();
        let a = root.join("a.mp4");
        let b = root.join("b.mp4");
        let c = root.join("c.mp4");
        clip(&a)?;
        fs::copy(&a, &b)?;
        timed_clip(&c, 12)?;
        let out = root.join("output");
        fs::create_dir(&out)?;
        app.accept_drop(vec![a, b, c], &ctx);
        settle(&mut app)?;
        for (row, (width, height)) in
            app.batch
                .rows
                .iter_mut()
                .zip([(1920, 1080), (1920, 1080), (3840, 2160)])
        {
            row.variant = Some(Variant {
                width,
                height,
                fit: Fit::Pad,
            });
            row.overrides.audio = Some(Audio::Mute);
        }
        let [a, b, c] = std::array::from_fn(|i| app.batch.rows[i].id);
        app.batch.destination = out.clone();
        app.batch.template = "{stem}".into();
        app.export_batch(&ctx)?;
        assert_eq!(app.batch.active.as_ref().unwrap().id, a);
        assert!(app.batch.remaining().is_none());
        assert_eq!(
            app.batch
                .rows
                .iter()
                .filter(|row| matches!(row.state, State::Active(_)))
                .count(),
            1
        );
        app.pause_batch();
        app.batch.move_waiting(c, true);
        app.batch.save()?;
        settle(&mut app)?;
        assert_eq!(
            app.batch.rows.iter().map(|row| row.id).collect::<Vec<_>>(),
            [a, c, b]
        );
        assert!(out.join("a/project.json").is_file());
        assert!(!out.join("b").exists() && !out.join("c").exists());
        let a_output = fs::read(out.join("a/project.json"))?;

        fs::create_dir(out.join("b"))?;
        fs::write(out.join("b/keep.txt"), "keep")?;
        app.resume_batch(&ctx);
        assert_eq!(app.batch.active.as_ref().unwrap().id, c);
        let start = Instant::now();
        loop {
            app.poll();
            let active = app
                .batch
                .active
                .as_ref()
                .context("4K worker finished before cancellation")?;
            assert_eq!(active.id, c);
            assert!((0.0..1.0).contains(&active.fraction));
            if active.stage.starts_with("Encoding ") && active.rate.is_some() {
                let remaining = app.batch.remaining().context("Expected a live ETA")?;
                assert!(remaining.is_finite() && remaining > 0.0);
                assert!(!out.join("c").exists());
                break;
            }
            ensure!(
                start.elapsed() < Duration::from_secs(60),
                "Timed out waiting for FFmpeg samples"
            );
            thread::sleep(Duration::from_millis(15));
        }
        app.cancel_batch_row(c);
        settle(&mut app)?;
        assert!(matches!(app.batch.rows[1].state, State::Canceled(_)));
        assert!(matches!(app.batch.rows[2].state, State::Failed(_)));
        assert_eq!(app.batch.remaining(), Some(0.0));
        assert_eq!(fs::read_to_string(out.join("b/keep.txt"))?, "keep");
        assert!(!out.join("c").exists());
        assert!(!fs::read_dir(&out)?.any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".wallpaper-creator-")
        }));

        app.batch.rows[2].overrides.end = Some(0.5);
        app.schedule_batch(&ctx, Some(b))?;
        settle(&mut app)?;
        assert!(matches!(app.batch.rows[2].state, State::Complete(_)));
        let retry = media::probe(
            &out.join("b-2/materials/wallpaper_video.mp4"),
            &AtomicBool::new(false),
        )?;
        assert!((retry.seconds.unwrap() - 0.5).abs() < 0.06);
        assert_eq!(fs::read(out.join("a/project.json"))?, a_output);
        assert!(!out.join("a-2").exists() && !out.join("c").exists());
        assert_eq!(fs::read_to_string(out.join("b/keep.txt"))?, "keep");
        assert_eq!(app.batch.remaining(), Some(0.0));
        Ok(())
    }

    #[test]
    fn batch_restores_interrupted_missing_and_completed_rows() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let kit = Arc::new(Kit::load(base.join("presets/control-resonant-1"))?);
        let mut app = Creator::with_engine(root.into(), kit.clone(), None);
        let ctx = egui::Context::default();
        let a = root.join("a.mp4");
        let b = root.join("b.mp4");
        let c = root.join("c.mp4");
        let d = root.join("d.mp4");
        let e = root.join("e.mp4");
        let moved = root.join("moved.mp4");
        clip(&a)?;
        for copy in [&b, &c, &d, &e] {
            fs::copy(&a, copy)?;
        }
        let out = root.join("output");
        fs::create_dir(&out)?;
        app.accept_drop(vec![a, b, c.clone(), d, e], &ctx);
        settle(&mut app)?;
        let b = app.batch.rows[1].id;
        let c_group = app.batch.rows[2].group;
        let c_id = app.batch.rows[2].id;
        app.batch.destination = out.clone();
        app.batch.template = "{stem}".into();
        app.batch.rows[2].overrides.end = Some(0.5);
        app.export_batch(&ctx)?;
        app.pause_batch();
        settle(&mut app)?;
        // Persist the dispatch record that would be on disk if the process exited mid-job.
        let State::Waiting(before_crash) = &app.batch.rows[1].state else {
            unreachable!()
        };
        app.batch.rows[1].state = State::Active(before_crash.clone());
        app.batch.rows[1].last_stage = Some("Creating the thumbnail".into());
        app.batch.save()?;
        fs::rename(c, &moved)?;
        fs::create_dir(out.join("e"))?;
        fs::write(out.join("e/keep.txt"), "keep")?;
        drop(app);
        let mut app = Creator::with_engine(root.into(), kit, None);
        assert!(app.batch.open && app.batch.paused);
        assert!(matches!(app.batch.rows[0].state, State::Complete(_)));
        assert!(matches!(app.batch.rows[1].state, State::Interrupted(_)));
        assert_eq!(
            app.batch.rows[1].last_stage.as_deref(),
            Some("Creating the thumbnail")
        );
        assert!(matches!(app.batch.rows[2].state, State::Interrupted(_)));
        assert!(app.batch.rows[2].item.source.is_err());
        assert_eq!(app.batch.rows[2].overrides.end, Some(0.5));
        assert!(matches!(app.batch.rows[3].state, State::Waiting(_)));
        assert!(matches!(app.batch.rows[4].state, State::Interrupted(_)));
        assert!(
            row_error(&app.batch.rows[4])
                .unwrap()
                .contains("reserved output folder")
        );
        assert!(app.job.is_none());

        app.resume_batch(&ctx);
        settle(&mut app)?;
        assert!(out.join("d/project.json").is_file());
        assert!(!out.join("b").exists() && !out.join("c").exists());
        app.batch_intake(vec![moved], Some(c_group), &ctx);
        settle(&mut app)?;
        assert!(app.batch.rows[2].item.source.is_ok());
        app.schedule_batch(&ctx, Some(c_id))?;
        settle(&mut app)?;
        app.schedule_batch(&ctx, Some(b))?;
        settle(&mut app)?;
        assert!(app.batch.rows[..4].iter().all(Row::complete));
        assert_eq!(fs::read_to_string(out.join("e/keep.txt"))?, "keep");
        assert!(out.join("moved/project.json").is_file() && out.join("b/project.json").is_file());
        assert!(!out.join("a-2").exists());
        let persisted = project::read_json(&root.join("batch-queue.json"))?;
        assert_eq!(persisted["version"], 1);
        assert!(persisted["queue"]["rows"][2]["state"]["Complete"].is_string());
        Ok(())
    }

    #[test]
    fn batch_drop_presets_and_export_variants() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let kit = Arc::new(Kit::load(base.join("presets/control-resonant-1"))?);
        let mut app = Creator::with_engine(temp.path().into(), kit, None);
        let first = temp.path().join("first/shared.mp4");
        let second = temp.path().join("second/shared.mp4");
        let broken = temp.path().join("broken.mp4");
        clip(&first)?;
        fs::create_dir_all(second.parent().unwrap())?;
        fs::copy(&first, &second)?;
        fs::write(&broken, "corrupt file")?;
        let ctx = egui::Context::default();
        app.accept_drop(vec![first.clone(), first, second, broken], &ctx);
        settle(&mut app)?;

        assert!(app.batch.open);
        assert!(app.setup.is_none());
        assert_eq!(app.batch.duplicates(), [false, true, false, false]);
        assert_eq!(
            app.batch
                .rows
                .iter()
                .map(|row| row.selected)
                .collect::<Vec<_>>(),
            [true, false, true, false]
        );
        assert!(app.batch.rows[3].item.source.is_err());

        let mut preset = (*app.batch.baseline.clone().unwrap()).clone();
        preset.video.thumbnail = Some(5.0);
        preset.video.audio = Audio::Mute;
        app.creations.change(
            &app.creation_path,
            Some("First".into()),
            Some(preset.clone()),
        )?;
        app.batch
            .apply_selected("First", Arc::new(app.creations.entries["First"].clone()));
        app.batch.rows[0].overrides.audio = Some(Audio::Mute);
        app.batch.rows[2].overrides.end = Some(0.5);
        preset.video.audio = Audio::Aac;
        preset.video.thumbnail_mode = ThumbnailMode::Gif;
        app.creations
            .change(&app.creation_path, Some("Second".into()), Some(preset))?;
        let saved = fs::read(&app.creation_path)?;
        app.batch
            .apply_selected("Second", Arc::new(app.creations.entries["Second"].clone()));
        let muted = app.batch.rows[0].draft().resolve(&app.hardware, "{stem}")?;
        let shortened = app.batch.rows[2].draft().resolve(&app.hardware, "{stem}")?;
        assert_eq!(muted.video.audio, Audio::Mute);
        assert_eq!(shortened.video.audio, Audio::Aac);
        assert_eq!(shortened.video.end, Some(0.5));
        assert_eq!(shortened.video.thumbnail, None);
        let reopened = creation::Library::load(&app.creation_path)?;
        assert_eq!(reopened.entries["Second"].video.thumbnail, Some(5.0));
        assert_eq!(reopened.entries["Second"].video.end, None);
        assert_eq!(reopened.entries["Second"].video.audio, Audio::Aac);
        app.batch.rows[0].overrides = Overrides::default();
        assert_eq!(
            app.batch.rows[0]
                .draft()
                .resolve(&app.hardware, "{stem}")?
                .video
                .audio,
            Audio::Aac
        );
        app.batch.rows[0].overrides.audio = Some(Audio::Mute);
        app.batch.rows[0].overrides.thumbnail_mode = Some(ThumbnailMode::Frame);

        let out = temp.path().join("output");
        fs::create_dir_all(out.join("shared"))?;
        fs::write(out.join("shared/keep.txt"), "keep")?;
        app.batch.destination = out.clone();
        app.batch.template = "{stem}".into();
        app.export_batch(&ctx)?;
        settle(&mut app)?;
        let cancel = AtomicBool::new(false);
        let first_output = out.join("shared-2");
        let second_output = out.join("shared-3");
        let mp4 = "materials/wallpaper_video.mp4";
        assert!(
            first_output.join("preview.jpg").is_file(),
            "{:?}",
            row_error(&app.batch.rows[0])
        );
        assert!(
            second_output.join("preview.gif").is_file(),
            "{:?}",
            row_error(&app.batch.rows[2])
        );
        assert!(
            media::probe(&first_output.join(mp4), &cancel)?
                .audio
                .is_empty()
        );
        let trimmed = media::probe(&second_output.join(mp4), &cancel)?;
        assert!((trimmed.seconds.unwrap() - 0.5).abs() < 0.06);
        assert_eq!(fs::read_to_string(out.join("shared/keep.txt"))?, "keep");
        assert_eq!(fs::read(&app.creation_path)?, saved);

        app.accept_drop(vec![temp.path().join("second/shared.mp4")], &ctx);
        settle(&mut app)?;
        let item = app.batch.rows.pop().unwrap().item;
        assert!(item.source.is_ok());
        // Remove the previous rows from the panel, leaving their exported folders intact.
        app.batch.rows.clear();
        app.batch
            .receive(vec![Intake::read(item.path.clone(), &cancel)]);
        app.batch.dimensions = [true; 4];
        app.batch.custom = true;
        app.batch.width = 319;
        assert!(app.batch.expand().is_err());
        assert_eq!(app.batch.rows.len(), 1);
        app.batch.custom = false;
        app.batch.fit = Fit::Crop;
        app.batch.expand()?;
        assert_eq!(app.batch.rows.len(), 4);
        app.batch.template = "{stem}-{size}-{seq}".into();
        app.batch.schedule(&app.hardware, None)?;
        let State::Waiting(plan) = &app.batch.rows[0].state else {
            unreachable!()
        };
        let mut too_big =
            Panel::resolve_export(&app.batch.rows[0], plan, &app.preset_dir, &app.hardware)?;
        let budget_out = out.join(&too_big.name);
        for row in &mut app.batch.rows {
            row.state = State::Draft;
        }
        too_big.output.video_budget = Some(1);
        assert!(
            too_big
                .run(&cancel, |_, _| {})
                .unwrap_err()
                .to_string()
                .contains("exceeds")
        );
        assert!(!budget_out.exists());
        app.export_batch(&ctx)?;
        settle(&mut app)?;
        let mut unique = std::collections::BTreeSet::new();
        for (row, size) in app.batch.rows.iter().zip(SIZES) {
            let State::Complete(path) = &row.state else {
                panic!("variant did not build: {:?}", row_error(row));
            };
            assert!(unique.insert(path));
            let info = media::probe(&path.with_file_name(mp4), &cancel)?;
            assert_eq!((info.video.width, info.video.height), size);
            let project = BuiltProject::open(path.clone(), &app.kit)?;
            assert_eq!((project.width, project.height), size);
        }
        assert_eq!(unique.len(), 4);
        assert!(first_output.is_dir() && second_output.is_dir());
        Ok(())
    }
}
