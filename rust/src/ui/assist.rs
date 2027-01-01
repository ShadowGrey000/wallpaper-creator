//! FFmpeg help, diagnostics, updates and the picture options.
use super::*;
use crate::{
    ai::{self, Tool},
    media::stills::{self, Motion},
    support::{self, Release},
};

pub(super) struct PictureSetup {
    pub path: PathBuf,
    options: stills::Options,
    upscale: bool,
}

impl PictureSetup {
    pub fn new(path: PathBuf) -> Self {
        Self { path, options: Default::default(), upscale: false }
    }
}

#[derive(Default)]
pub(super) struct Updates {
    check: Option<Receiver<Result<Option<Release>>>>,
    /// Only a check the person started reports that nothing is new.
    asked: bool,
    found: Option<Release>,
}

impl Creator {
    /// Opens a video, or asks how a picture should move first.
    pub(super) fn open_source(&mut self, file: PathBuf, ctx: &egui::Context) {
        if stills::is_picture(&file) {
            self.picture = Some(PictureSetup::new(file));
        } else {
            self.probe(file, ctx);
        }
    }

    pub(super) fn picture_window(&mut self, ctx: &egui::Context) {
        let Some(mut setup) = self.picture.take() else { return };
        let mut open = true;
        let mut go = false;
        let mut install = false;
        egui::Window::new(t("Picture wallpaper"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(430.)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.strong(setup.path.file_name().unwrap_or_default().to_string_lossy());
                muted(
                    ui,
                    "The picture becomes a seamless clip. Weather, widgets, effects and mouse parallax work on top of it.",
                );
                ui.add_space(6.);
                select(ui, "picture-motion", "Motion", &mut setup.options.motion, |_| true);
                if setup.options.motion != Motion::Still {
                    labeled(ui, "Strength", |ui| {
                        ui.add(egui::Slider::new(&mut setup.options.strength, 2..=25).suffix("%"));
                    });
                    labeled(ui, "Loop length", |ui| {
                        ui.add(egui::Slider::new(&mut setup.options.seconds, 6..=60).suffix(" s"));
                    });
                }
                if Tool::Upscaler.installed() {
                    ui.checkbox(&mut setup.upscale, t("Upscale with AI first"))
                        .on_hover_text(tip("Doubles the size of small pictures, up to 4K."));
                } else {
                    fold(ui, "AI upscaling", |ui| {
                        install = extras::tool_offer(ui, Tool::Upscaler);
                    });
                }
                ui.add_space(8.);
                go = primary(ui, "Continue");
            });
        if go {
            self.convert_picture(setup, ctx);
        } else if open {
            self.picture = Some(setup);
            if install {
                self.install_tool(Tool::Upscaler, ctx);
            }
        }
    }

    fn convert_picture(&mut self, setup: PictureSetup, ctx: &egui::Context) {
        self.spawn(
            "Turning the picture into a video",
            move |cancel, sender, ui| {
                let report = |text: &str, fraction| {
                    let _ = sender.send(Event::Progress(text.into(), fraction));
                    ui.request_repaint();
                };
                let work = tempfile::tempdir()?;
                let mut picture = setup.path;
                if setup.upscale {
                    report("Upscaling the picture", 0.1);
                    let stem = picture.file_stem().unwrap_or_default().to_string_lossy();
                    let large = work.path().join(format!("{stem}.png"));
                    ai::upscale_picture(&picture, &large, ai::Detail::Photo, cancel)?;
                    picture = large;
                }
                let video = stills::clip(&picture, &setup.options, cancel, report)?;
                read_source(video, cancel)
            },
            ctx,
        );
    }

    pub(super) fn ffmpeg_card(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        if !self.ffmpeg_missing {
            return;
        }
        card(ui, |ui| {
            section(ui, "FFmpeg is missing");
            muted(
                ui,
                "Wallpaper Creator uses the free FFmpeg tools to read and prepare videos. Install FFmpeg downloads the Gyan.dev build with Windows’ own package manager, winget.",
            );
            ui.horizontal_wrapped(|ui| {
                if ui.add(theme::filled("Install FFmpeg")).clicked() {
                    self.spawn(
                        "Installing FFmpeg",
                        |cancel, _, _| {
                            media::install_ffmpeg(cancel)?;
                            Ok(Event::FfmpegReady)
                        },
                        ctx,
                    );
                }
                if ui.button(t("Check again")).clicked() {
                    self.ffmpeg_missing = !media::ffmpeg_ready();
                    if self.ffmpeg_missing {
                        self.say("FFmpeg was not found yet.");
                    } else {
                        self.say("FFmpeg is ready.");
                    }
                }
            });
        });
        ui.add_space(8.);
    }

    pub(super) fn help_menu(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        ui.menu_button(t("Help"), |ui| {
            ui.set_min_width(210.);
            let free = self.job.is_none();
            if ui
                .add_enabled(free, egui::Button::new(t("Copy diagnostics")))
                .on_hover_text(tip("Copies versions, encoders and recent errors for a bug report. File names can appear in it, so read it before you share it."))
                .clicked()
            {
                ui.close_menu();
                let engine = self.engine.clone();
                let error = self.error.then(|| self.status.clone());
                self.spawn(
                    "Collecting diagnostics",
                    move |_, _, _| {
                        Ok(Event::Diagnostics(support::diagnostics(engine.as_deref(), error.as_deref())))
                    },
                    &ctx,
                );
            }
            if ui.button(t("Open log folder")).clicked() {
                ui.close_menu();
                let result = support::logs_folder()
                    .ok_or_else(|| anyhow::anyhow!("Windows has no local app folder."))
                    .and_then(|folder| {
                        std::fs::create_dir_all(&folder)?;
                        Ok(open::that(folder)?)
                    });
                if let Err(error) = result {
                    self.fail(error);
                }
            }
            ui.separator();
            if ui.button(t("Check for updates")).clicked() {
                ui.close_menu();
                self.check_updates(true, &ctx);
            }
            if ui
                .checkbox(&mut self.prefs.check_updates, t("Check when the app starts"))
                .on_hover_text(tip("Asks GitHub for the newest version. Nothing about you or your files is sent."))
                .changed()
            {
                self.save_prefs();
            }
            ui.separator();
            ui.horizontal(|ui| {
                let mut arabic = self.prefs.arabic;
                // Each language is named in itself, so anyone can find the way back.
                ui.selectable_value(&mut arabic, false, "English");
                ui.selectable_value(&mut arabic, true, language::ARABIC_NAME.as_str());
                if arabic != self.prefs.arabic {
                    self.prefs.arabic = arabic;
                    language::use_arabic(arabic);
                    self.save_prefs();
                }
            });
            ui.separator();
            muted(ui, format!("Version {}", env!("CARGO_PKG_VERSION")));
        });
    }

    pub(super) fn check_updates(&mut self, asked: bool, ctx: &egui::Context) {
        let (sender, receiver) = mpsc::channel();
        self.updates.check = Some(receiver);
        self.updates.asked = asked;
        if asked {
            self.say("Checking for updates");
        }
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = sender.send(support::check_for_update(&AtomicBool::new(false)));
            ctx.request_repaint();
        });
    }

    pub(super) fn poll_updates(&mut self) {
        let Some(answer) = self.updates.check.as_ref().and_then(|check| check.try_recv().ok()) else {
            return;
        };
        self.updates.check = None;
        match answer {
            Ok(Some(release)) => {
                self.say(format!("Version {} is available.", release.version));
                self.updates.found = Some(release);
            }
            Ok(None) if self.updates.asked => self.say("You have the newest version."),
            Err(error) if self.updates.asked => self.fail(error),
            _ => {}
        }
    }

    pub(super) fn update_notice(&mut self, ui: &mut Ui) {
        let Some(release) = &self.updates.found else { return };
        let mut hide = false;
        card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Version {} is available.", release.version));
                if ui.button(t("Open download page")).clicked() {
                    let _ = open::that(&release.page);
                }
                hide = ui.button(t("Later")).clicked();
            });
        });
        ui.add_space(8.);
        if hide {
            self.updates.found = None;
        }
    }
}

/// Reads a source and checks what this PC can encode.
pub(super) fn read_source(file: PathBuf, cancel: &AtomicBool) -> Result<Event> {
    let source = media::probe(&file, cancel)?;
    let hardware = media::detect(cancel).unwrap_or_default();
    let stabilization = media::stabilization::missing_filters(cancel)
        .and_then(|missing| {
            anyhow::ensure!(missing.is_empty(), "Missing FFmpeg filters: {}.", missing.join(", "));
            Ok(())
        })
        .map_err(|error| error.to_string());
    Ok(Event::Ready(file, source, hardware, stabilization))
}

/// AI upscaling on the Picture page. Returns what the person asked for.
pub(super) fn upscaling(ui: &mut Ui, setup: &Setup, detail: &mut ai::Detail) -> Option<UpscaleAction> {
    let (width, height) = setup.source.video.display_size();
    let (new_width, new_height) = ai::upscaled_size(width, height)?;
    let mut action = None;
    ui.add_space(6.);
    fold(ui, "AI upscaling", |ui| {
        muted(
            ui,
            format!(
                "Makes a sharper {new_width} × {new_height} copy of this {width} × {height} video on your graphics card. It can take much longer than the video itself."
            ),
        );
        if Tool::Upscaler.installed() {
            select(ui, "upscale-model", "Model", detail, |_| true);
            ui.horizontal_wrapped(|ui| {
                if ui.add(theme::filled("Upscale video")).clicked() {
                    action = Some(UpscaleAction::Run);
                }
                if ui.button(t("Remove download")).clicked() {
                    action = Some(UpscaleAction::Remove);
                }
            });
        } else if extras::tool_offer(ui, Tool::Upscaler) {
            action = Some(UpscaleAction::Install);
        }
    });
    action
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum UpscaleAction {
    Install,
    Remove,
    Run,
}

impl Creator {
    pub(super) fn upscale(&mut self, action: UpscaleAction, setup: &Setup, ctx: &egui::Context) {
        match action {
            UpscaleAction::Install => self.install_tool(Tool::Upscaler, ctx),
            UpscaleAction::Remove => self.remove_tool(Tool::Upscaler),
            UpscaleAction::Run => {
                let (path, source, detail) = (setup.path.clone(), setup.source.clone(), self.detail);
                self.spawn(
                    "Upscaling the video",
                    move |cancel, sender, ui| {
                        let video = ai::upscale_video(&path, &source, detail, cancel, |text, fraction| {
                            let _ = sender.send(Event::Progress(text.into(), fraction));
                            ui.request_repaint();
                        })?;
                        let source = media::probe(&video, cancel)?;
                        Ok(Event::Upscaled(video, Box::new(source)))
                    },
                    ctx,
                );
            }
        }
    }

    pub(super) fn remove_tool(&mut self, tool: Tool) {
        match tool.remove() {
            Ok(()) => self.say("The download was removed."),
            Err(error) => self.fail(error),
        }
    }
}
