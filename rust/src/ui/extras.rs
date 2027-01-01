//! Extra layers for a finished wallpaper: more videos, lyrics and depth.
use super::*;
use crate::{
    ai::Tool,
    lyrics::Song,
    project::extras::{
        depth, lyrics,
        videos::{self, Clip, MOST, Mode, Origin, Schedule},
    },
};

pub(super) struct Extras {
    path: PathBuf,
    pub title: String,
    schedule: Schedule,
    saved_schedule: Schedule,
    times: Vec<String>,
    songs: Vec<Song>,
    saved_songs: Vec<Song>,
    depth: bool,
    discard: bool,
}

impl Extras {
    pub fn open(project: &BuiltProject) -> Result<Self> {
        let schedule = videos::load(&project.path)?;
        let songs = lyrics::load(&project.path)?;
        Ok(Self {
            times: schedule.clips.iter().map(|clip| videos::clock(clip.start)).collect(),
            saved_schedule: schedule.clone(),
            schedule,
            saved_songs: songs.clone(),
            songs,
            depth: depth::active(&project.path)?,
            path: project.path.clone(),
            title: project.title.clone(),
            discard: false,
        })
    }

    fn dirty(&self) -> bool {
        self.schedule != self.saved_schedule || self.songs != self.saved_songs
    }

    pub fn ask_before_closing(&mut self) -> bool {
        let ask = self.dirty() && !self.discard;
        self.discard |= ask;
        ask
    }

    fn videos_ui(&mut self, ui: &mut Ui) -> bool {
        section(ui, "Several videos");
        muted(
            ui,
            "Add up to five more videos that crossfade with the main one, such as a day and a night clip. They play without sound and fill the same size.",
        );
        ui.horizontal_wrapped(|ui| {
            for mode in Mode::ALL {
                ui.selectable_value(&mut self.schedule.mode, mode, t(mode.label()));
            }
        });
        let by_time = self.schedule.mode == Mode::TimeOfDay;
        let mut remove = None;
        for (index, clip) in self.schedule.clips.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                if by_time {
                    let field = ui.add(
                        theme::field(&mut self.times[index])
                            .id_salt(("clip-start", index))
                            .char_limit(5)
                            .desired_width(56.),
                    );
                    match videos::parse_clock(&self.times[index]) {
                        Some(start) => clip.start = start,
                        None => {
                            ui.colored_label(pal().danger, t("HH:MM"));
                        }
                    }
                    field.on_hover_text(tip("When this video starts, such as 19:30"));
                }
                if index > 0 && ui.small_button(t("Remove")).clicked() {
                    remove = Some(index);
                }
                ui.add(egui::Label::new(clip.name.as_str()).truncate());
            });
        }
        if let Some(index) = remove {
            self.schedule.clips.remove(index);
            self.times.remove(index);
        }
        if !by_time {
            ui.horizontal(|ui| {
                ui.label(t("Minutes per video"));
                ui.add(egui::Slider::new(&mut self.schedule.minutes, 1..=240));
            });
        }
        ui.horizontal(|ui| {
            ui.label(t("Crossfade seconds"));
            ui.add(egui::Slider::new(&mut self.schedule.fade, 0..=30));
        });
        let mut save = false;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.schedule.clips.len() <= MOST, egui::Button::new(t("Add video or picture")))
                .clicked()
                && let Some(files) = source_dialog("Choose more videos").pick_files()
            {
                for file in files {
                    if self.schedule.clips.len() > MOST {
                        break;
                    }
                    let start = (self.schedule.clips.last().map_or(0, |clip| clip.start) + 12 * 60)
                        % (24 * 60);
                    let taken =
                        |start| self.schedule.clips.iter().any(|clip| clip.start == start);
                    let start = (0..24)
                        .map(|hour| (start + hour * 60) % (24 * 60))
                        .find(|start| !taken(*start))
                        .unwrap_or(start);
                    let name = file.file_stem().unwrap_or_default().to_string_lossy();
                    self.schedule.clips.push(Clip {
                        name: name.chars().take(60).collect(),
                        origin: Origin::File(file),
                        start,
                    });
                    self.times.push(videos::clock(start));
                }
            }
            let valid = !by_time || self.times.iter().all(|time| videos::parse_clock(time).is_some());
            save = ui
                .add_enabled(
                    valid && self.schedule != self.saved_schedule,
                    theme::filled("Save videos"),
                )
                .clicked();
        });
        save
    }

    fn lyrics_ui(&mut self, ui: &mut Ui) -> Result<bool> {
        section(ui, "Synced lyrics");
        muted(
            ui,
            "Add .lrc files you have. When Windows plays one of these songs, its lyrics appear on the wallpaper. Turn on media integration in Wallpaper Engine for this.",
        );
        let mut remove = None;
        for (index, song) in self.songs.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.small_button(t("Remove")).clicked() {
                    remove = Some(index);
                }
                let name = if song.artist.is_empty() {
                    song.title.clone()
                } else {
                    format!("{} · {}", song.artist, song.title)
                };
                ui.add(egui::Label::new(name).truncate());
            });
        }
        if let Some(index) = remove {
            self.songs.remove(index);
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Add lyrics files")).clicked()
                && let Some(files) = FileDialog::new()
                    .set_title("Choose synced lyrics")
                    .add_filter("Synced lyrics", &["lrc"])
                    .pick_files()
            {
                for file in files {
                    let song = lyrics::read_file(&file)?;
                    self.songs
                        .retain(|old| (&old.artist, &old.title) != (&song.artist, &song.title));
                    self.songs.push(song);
                }
            }
            Ok(ui
                .add_enabled(self.songs != self.saved_songs, theme::filled("Save lyrics"))
                .clicked())
        })
        .inner
        .inspect(|_| {
            muted(
                ui,
                "Lyrics usually belong to someone. Remove them before you publish to the Workshop.",
            );
        })
    }
}

enum DepthAction {
    Add,
    Remove,
}

impl Creator {
    pub(super) fn extras_ui(&mut self, ui: &mut Ui, ctx: &egui::Context, mut extras: Extras) {
        let mut close = false;
        let mut error = None;
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Back")).clicked() {
                close = !extras.ask_before_closing();
            }
            if extras.discard && extras.dirty() {
                ui.label(RichText::new(t("Unsaved changes")).color(pal().accent));
                if ui.button(t("Discard and go back")).clicked() {
                    close = true;
                }
                if ui.button(t("Keep editing")).clicked() {
                    extras.discard = false;
                }
            }
        });
        if close {
            return;
        }
        ui.add_space(6.);
        let mut save_videos = false;
        card(ui, |ui| save_videos = extras.videos_ui(ui));
        ui.add_space(8.);
        card(ui, |ui| match extras.lyrics_ui(ui) {
            Ok(true) => match lyrics::save(&extras.path, &extras.songs) {
                Ok(()) => {
                    extras.saved_songs.clone_from(&extras.songs);
                    self.say("Lyrics saved. Reload the wallpaper to see them.");
                }
                Err(problem) => error = Some(problem),
            },
            Ok(false) => {}
            Err(problem) => error = Some(problem),
        });
        ui.add_space(8.);
        let mut depth_action = None;
        let mut install = false;
        card(ui, |ui| {
            section(ui, "Picture depth");
            muted(
                ui,
                "Near parts of the picture move more than far ones as you move the mouse. It suits still pictures. In a moving video the depth doesn’t follow the motion.",
            );
            if extras.depth {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(pal().accent, t("Depth is on."));
                    if ui.button(t("Remove depth")).clicked() {
                        depth_action = Some(DepthAction::Remove);
                    }
                });
            } else if Tool::Depth.installed() {
                ui.horizontal_wrapped(|ui| {
                    if ui.add(theme::filled("Add depth")).clicked() {
                        depth_action = Some(DepthAction::Add);
                    }
                    if ui.button(t("Remove download")).clicked() {
                        self.remove_tool(Tool::Depth);
                    }
                });
            } else {
                install = tool_offer(ui, Tool::Depth);
            }
        });
        if let Some(problem) = error {
            self.fail(problem);
        }
        let path = extras.path.clone();
        if save_videos {
            let schedule = extras.schedule.clone();
            self.extras = Some(extras);
            self.spawn(
                "Preparing videos",
                move |cancel, sender, ui| {
                    let mut schedule = schedule;
                    let mut report = |text: &str, fraction| {
                        let _ = sender.send(Event::Progress(text.into(), fraction));
                        ui.request_repaint();
                    };
                    for clip in &mut schedule.clips {
                        if let Origin::File(file) = &mut clip.origin {
                            *file = media::stills::clip(
                                file,
                                &Default::default(),
                                cancel,
                                &mut report,
                            )?;
                        }
                    }
                    videos::save(&path, &schedule, cancel, report)?;
                    Ok(Event::ExtrasSaved("Videos saved. Reload the wallpaper to see them.".into()))
                },
                ctx,
            );
            return;
        }
        if let Some(action) = depth_action {
            self.extras = Some(extras);
            self.spawn(
                "Working on picture depth",
                move |cancel, sender, ui| {
                    let message = match action {
                        DepthAction::Add => {
                            depth::add(&path, cancel, |text, fraction| {
                                let _ = sender.send(Event::Progress(text.into(), fraction));
                                ui.request_repaint();
                            })?;
                            "Depth added. Reload the wallpaper to see it."
                        }
                        DepthAction::Remove => {
                            depth::remove(&path)?;
                            "Depth removed."
                        }
                    };
                    Ok(Event::ExtrasSaved(message.into()))
                },
                ctx,
            );
            return;
        }
        self.extras = Some(extras);
        if install {
            self.install_tool(Tool::Depth, ctx);
        }
    }

    pub(super) fn open_extras(&mut self, project: &BuiltProject) {
        match Extras::open(project) {
            Ok(extras) => self.extras = Some(extras),
            Err(error) => self.fail(error),
        }
    }

    /// Reads the project again after a job changed it, keeping unsaved lyrics.
    pub(super) fn reload_extras(&mut self) {
        let Some(old) = self.extras.take() else { return };
        let Some(project) = self.project.clone() else { return };
        match Extras::open(&project) {
            Ok(mut extras) => {
                extras.songs = old.songs;
                self.extras = Some(extras);
            }
            Err(error) => self.fail(error),
        }
    }

    pub(super) fn install_tool(&mut self, tool: Tool, ctx: &egui::Context) {
        self.spawn(
            "Downloading the AI tool",
            move |cancel, sender, ui| {
                tool.install(cancel, |text, fraction| {
                    let _ = sender.send(Event::Progress(text.into(), fraction));
                    ui.request_repaint();
                })?;
                Ok(Event::Done("The AI tool is ready.".into()))
            },
            ctx,
        );
    }
}

/// Explains a download before it starts. Returns true when it is accepted.
pub(super) fn tool_offer(ui: &mut Ui, tool: Tool) -> bool {
    muted(
        ui,
        format!(
            "This needs a one-time download of {} MB: {}. It then runs on this PC only.",
            tool.megabytes(),
            tool.credit()
        ),
    );
    ui.button(format!("Download ({} MB)", tool.megabytes())).clicked()
}
