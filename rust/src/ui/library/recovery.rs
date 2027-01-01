use super::*;
use crate::project::{FeaturePlan, Recovery};

pub(super) struct History {
    pub project: PathBuf,
    pub points: Vec<Recovery>,
    selected: usize,
    undo: Option<PathBuf>,
    status: String,
}

impl History {
    pub fn open(project: PathBuf) -> Result<Self> {
        Ok(Self {
            points: project::history(&project)?,
            project,
            selected: 0,
            undo: None,
            status: String::new(),
        })
    }

    fn restore(&mut self, backup: &Path) -> Result<()> {
        self.undo = project::restore(&self.project, backup)?;
        self.status = self.undo.as_ref().map_or_else(
            || "Project already matches this recovery point.".into(),
            |point| format!("Restored. Recovery point saved to {}", point.display()),
        );
        self.points = project::history(&self.project)?;
        self.selected = 0;
        Ok(())
    }

    pub fn show(&mut self, ui: &mut Ui) -> bool {
        let mut close = false;
        egui::Modal::new(Id::new("project-history")).show(ui.ctx(), |ui| {
            ui.set_width(620.0);
            ui.heading("Version history");
            ui.label(self.project.display().to_string());
            if !self.status.is_empty() {
                ui.label(&self.status);
            }
            if self.points.is_empty() {
                ui.label(t("No recovery points found."));
            }
            ScrollArea::vertical().max_height(280.).show(ui, |ui| {
                for (index, point) in self.points.iter().enumerate() {
                    let label = format!(
                        "{} · {} files",
                        timestamp(point.timestamp),
                        point.files.len()
                    );
                    if ui.selectable_label(self.selected == index, label)
                        .on_hover_text(point.path.display().to_string()).clicked() {
                        self.selected = index;
                    }
                }
            });
            let mut action = None;
            if let Some(point) = self.points.get(self.selected) {
                if point.legacy {
                    ui.weak(t("Legacy recovery point. Added files still present will cause a conflict because their original contents weren’t recorded."));
                }
                ScrollArea::vertical().id_salt("recovery-diff").max_height(200.).show(ui, |ui| {
                    for (path, kind) in &point.files {
                        ui.label(format!("{kind} · {}", path.display()));
                    }
                });
                if ui.button(t("Restore these files")).clicked() {
                    action = Some(point.path.clone());
                }
            }
            if let Some(undo) = &self.undo
                && ui.button(t("Undo last restore")).clicked() {
                action = Some(undo.clone());
            }
            if let Some(backup) = action
                && let Err(error) = self.restore(&backup) {
                self.status = format!("{error:#}");
            }
            close = ui.button(t("Close")).clicked();
        });
        close
    }
}

type Plans = Vec<(PathBuf, Result<FeaturePlan>)>;

enum Event {
    Progress(String),
    Planned(Plans),
    Finished(Vec<(PathBuf, String)>),
}

#[derive(Default)]
pub(super) struct Bulk {
    pub selected: std::collections::BTreeSet<PathBuf>,
    open: bool,
    cancel: Arc<AtomicBool>,
    worker: Option<Receiver<Event>>,
    plans: Option<Plans>,
    finished: Vec<(PathBuf, String)>,
    status: String,
}

impl Bulk {
    pub fn start(&mut self, source: Arc<Kit>, ctx: &egui::Context) {
        let targets = self.selected.iter().cloned().collect::<Vec<_>>();
        self.open = true;
        self.plans = None;
        self.finished.clear();
        self.status = "Preparing dry run…".into();
        self.launch(ctx, move |cancel, send, ctx| {
            let mut plans = Vec::new();
            for path in targets {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let result = project::plan_features(&path, &source, &cancel, |message, _| {
                    let _ = send.send(Event::Progress(format!("{} · {message}", path.display())));
                    ctx.request_repaint();
                });
                plans.push((path, result));
            }
            Event::Planned(if cancel.load(Ordering::Relaxed) {
                Vec::new()
            } else {
                plans
            })
        });
    }

    fn launch(
        &mut self,
        ctx: &egui::Context,
        run: impl FnOnce(Arc<AtomicBool>, &Sender<Event>, &egui::Context) -> Event + Send + 'static,
    ) {
        let (send, receive) = mpsc::channel();
        self.worker = Some(receive);
        self.cancel = Arc::default();
        let cancel = self.cancel.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let result = run(cancel, &send, &ctx);
            let _ = send.send(result);
            ctx.request_repaint();
        });
    }

    pub fn show(&mut self, ui: &mut Ui) -> bool {
        if !self.open {
            return false;
        }
        let mut changed = false;
        if let Some(worker) = &self.worker {
            loop {
                match worker.try_recv() {
                    Ok(Event::Progress(status)) => self.status = status,
                    Ok(Event::Planned(plans)) => {
                        self.status = if plans.is_empty() {
                            "Dry run canceled."
                        } else {
                            "Dry run complete."
                        }
                        .into();
                        self.plans = Some(plans);
                        self.worker = None;
                        break;
                    }
                    Ok(Event::Finished(finished)) => {
                        changed = true;
                        self.finished = finished;
                        self.status = "Bulk update finished.".into();
                        self.worker = None;
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.status = "Bulk update worker stopped.".into();
                        self.worker = None;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }
        }
        egui::Modal::new(Id::new("bulk-feature-update")).show(ui.ctx(), |ui| {
            ui.set_width(680.);
            ui.heading("Bulk feature update");
            ui.label(&self.status);
            let mut apply = false;
            if self.worker.is_some() {
                ui.spinner();
                if ui.button(t("Cancel remaining projects")).clicked() {
                    self.cancel.store(true, Ordering::Relaxed);
                }
            } else {
                if let Some(plans) = &self.plans {
                    ScrollArea::vertical().max_height(450.).show(ui, |ui| {
                        for (path, result) in plans {
                            ui.collapsing(path.display().to_string(), |ui| match result {
                                Ok(plan) => {
                                    ui.label(format!(
                                        "Backup folder: {}",
                                        plan.backup_directory().display()
                                    ));
                                    ui.label(format!("{} files to update", plan.files().count()));
                                    ui.collapsing("Changed files", |ui| {
                                        for file in plan.files() {
                                            ui.label(file.display().to_string());
                                        }
                                    });
                                    ui.collapsing(
                                        format!("{} retained values", plan.retained.len()),
                                        |ui| {
                                            for (key, value) in &plan.retained {
                                                ui.label(format!("{key} = {value}"));
                                            }
                                        },
                                    );
                                }
                                Err(error) => {
                                    ui.colored_label(pal().danger, format!("{error:#}"));
                                }
                            });
                            if result.is_err() {
                                ui.colored_label(pal().danger, t("Blocked"));
                            }
                        }
                    });
                    apply = ui
                        .add_enabled(
                            plans.iter().any(|(_, plan)| {
                                plan.as_ref()
                                    .is_ok_and(|plan| plan.files().next().is_some())
                            }),
                            egui::Button::new(t("Apply valid updates")),
                        )
                        .clicked();
                }
                ScrollArea::vertical()
                    .id_salt("bulk-outcomes")
                    .max_height(360.)
                    .show(ui, |ui| {
                        for (path, status) in &self.finished {
                            ui.label(format!("{} · {status}", path.display()));
                        }
                    });
                if ui.button(t("Close")).clicked() {
                    self.open = false;
                    self.plans = None;
                }
            }
            if apply && let Some(plans) = self.plans.take() {
                self.status = "Applying reviewed updates…".into();
                self.launch(ui.ctx(), move |cancel, send, ctx| {
                    let mut results = Vec::new();
                    for (path, plan) in plans {
                        let status = match plan {
                            Err(error) => format!("Blocked · {error:#}"),
                            Ok(_) if cancel.load(Ordering::Relaxed) => "Canceled".into(),
                            Ok(plan) => {
                                let _ = send
                                    .send(Event::Progress(format!("Updating {}", path.display())));
                                ctx.request_repaint();
                                match plan.apply(&cancel) {
                                    Ok(Some(backup)) => format!("Updated · {}", backup.display()),
                                    Ok(None) => "Already current".into(),
                                    Err(error) => format!("Failed · {error:#}"),
                                }
                            }
                        };
                        results.push((path, status));
                    }
                    Event::Finished(results)
                });
            }
        });
        changed
    }
}

fn timestamp(time: std::time::SystemTime) -> String {
    let seconds = time
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Foundation::{FILETIME, SYSTEMTIME},
            System::Time::FileTimeToSystemTime,
        };
        let ticks = seconds
            .saturating_add(11_644_473_600)
            .saturating_mul(10_000_000);
        let file = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let mut utc = std::mem::MaybeUninit::<SYSTEMTIME>::uninit();
        if unsafe { FileTimeToSystemTime(&file, utc.as_mut_ptr()) } != 0 {
            let utc = unsafe { utc.assume_init() };
            return format!(
                "{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
                utc.wYear, utc.wMonth, utc.wDay, utc.wHour, utc.wMinute, utc.wSecond
            );
        }
    }
    format!("Unix timestamp {seconds}")
}
