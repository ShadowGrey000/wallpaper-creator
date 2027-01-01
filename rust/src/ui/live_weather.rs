//! The window for live local weather.
use super::*;
use crate::weather::{self, Config, Place, Status};

#[derive(Default)]
pub(super) struct Panel {
    pub open: bool,
    config: Config,
    query: String,
    places: Vec<Place>,
    search: Option<Receiver<Result<Vec<Place>>>>,
    running: bool,
    with_windows: bool,
    status: Status,
    checked: Option<Instant>,
}

impl Panel {
    fn refresh(&mut self) {
        if self.checked.is_some_and(|last| last.elapsed() < Duration::from_secs(1)) {
            return;
        }
        if self.checked.is_none() {
            self.config = weather::config();
            self.with_windows = weather::starts_with_windows();
        }
        self.checked = Some(Instant::now());
        self.running = weather::running();
        self.status = weather::status();
    }

    fn show(&mut self, ui: &mut Ui) -> Result<()> {
        muted(
            ui,
            "Rain, snow, wind, fog and lightning on your active wallpapers follow the real weather. Works with looks that have weather settings.",
        );
        ui.add_space(4.);
        match &self.config.place {
            Some(place) => ui.strong(heading(&place.name)),
            None => ui.label(t("No place chosen")),
        };
        ui.horizontal(|ui| {
            let field = ui.add(
                theme::field(&mut self.query)
                    .hint_text(t("City or town"))
                    .char_limit(80)
                    .desired_width(220.),
            );
            let enter = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            let ready = self.query.trim().chars().count() > 1 && self.search.is_none();
            if (ui.add_enabled(ready, egui::Button::new(t("Find"))).clicked() || enter) && ready {
                let (sender, receiver) = mpsc::channel();
                self.search = Some(receiver);
                let (query, ctx) = (self.query.clone(), ui.ctx().clone());
                thread::spawn(move || {
                    let _ = sender.send(weather::search(&query, &AtomicBool::new(false)));
                    ctx.request_repaint();
                });
            }
            if self.search.is_some() {
                ui.spinner();
            }
        });
        if let Some(answer) = self.search.as_ref().and_then(|search| search.try_recv().ok()) {
            self.search = None;
            self.places = answer?;
        }
        let mut chosen = None;
        for place in &self.places {
            if ui.selectable_label(false, heading(&place.name)).clicked() {
                chosen = Some(place.clone());
            }
        }
        if let Some(place) = chosen {
            self.places.clear();
            self.query.clear();
            self.config.place = Some(place);
            weather::save_config(&self.config)?;
            if self.running {
                weather::start()?;
            }
        }
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| -> Result<()> {
            if self.running {
                if ui.button(t("Turn off")).clicked() {
                    weather::stop();
                    weather::start_with_windows(false)?;
                    self.with_windows = false;
                }
                if ui.button(t("Update now")).clicked() {
                    weather::refresh();
                }
            } else if ui
                .add_enabled(self.config.place.is_some(), theme::filled("Turn on live weather"))
                .on_disabled_hover_text(tip("Choose a place first."))
                .clicked()
            {
                weather::start()?;
            }
            Ok(())
        })
        .inner?;
        if ui
            .add_enabled(
                self.config.place.is_some(),
                egui::Checkbox::new(&mut self.with_windows, t("Start with Windows")),
            )
            .changed()
        {
            weather::start_with_windows(self.with_windows)?;
        }
        if self.running && !self.status.text.is_empty() {
            let minutes = weather::now().saturating_sub(self.status.checked) / 60;
            let text = if minutes == 0 {
                format!("{}  ·  just now", self.status.text)
            } else {
                format!("{}  ·  {minutes} min ago", self.status.text)
            };
            ui.colored_label(if self.status.error { pal().warning } else { pal().accent }, text);
        }
        ui.add_space(4.);
        muted(
            ui,
            "A small helper stays in the notification area and checks every 15 minutes, also while this app is closed. It sends the place’s rounded coordinates to Open-Meteo and nothing else. Turning it off puts your own weather settings back on the wallpapers shown at that moment.",
        );
        ui.hyperlink_to("Weather data by Open-Meteo.com", "https://open-meteo.com/");
        Ok(())
    }
}

impl Creator {
    pub(super) fn weather_window(&mut self, ctx: &egui::Context) {
        if !self.weather.open {
            return;
        }
        self.weather.refresh();
        let mut open = true;
        let mut result = Ok(());
        egui::Window::new(t("Live weather"))
            .open(&mut open)
            .collapsible(false)
            .default_width(430.)
            .show(ctx, |ui| result = self.weather.show(ui));
        self.weather.open = open;
        if let Err(error) = result {
            self.fail(error);
        }
        ctx.request_repaint_after(Duration::from_secs(1));
    }
}
