pub mod palette;

use crate::media::{ThumbnailPlan, looping::LoopPreview};
use anyhow::{Result, ensure};
use eframe::egui::{self, ColorImage, TextureHandle, Ui, vec2};
use image::{AnimationDecoder, ImageDecoder, RgbaImage, codecs::gif::GifDecoder};
use std::{
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

/// Longest side of a still preview texture.
const STILL_LIMIT: u32 = 2048;

struct Playback {
    frames: Vec<(ColorImage, Duration)>,
    index: usize,
    next: Instant,
    texture: Option<TextureHandle>,
    paused: bool,
    dimensions: (u32, u32),
    export: Option<tempfile::TempDir>,
    bytes: u64,
    status: Option<Result<String, String>>,
}

impl Playback {
    fn load(path: &Path) -> Result<Self> {
        fn color(image: &RgbaImage) -> ColorImage {
            ColorImage::from_rgba_unmultiplied(
                [image.width() as usize, image.height() as usize],
                image.as_raw(),
            )
        }
        let mut frames = Vec::new();
        let dimensions;
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"))
        {
            let decoder = GifDecoder::new(BufReader::new(File::open(path)?))?;
            let (w, h) = decoder.dimensions();
            dimensions = (w, h);
            // Bound memory even when opening a project with an external GIF.
            let pixels = w as usize * h as usize;
            ensure!((1..=8_000_000).contains(&pixels), "Invalid GIF dimensions.");
            let limit = if w.max(h) <= 512 {
                300
            } else {
                (8_000_000 / pixels).min(300)
            };
            for frame in decoder.into_frames().take(limit) {
                let frame = frame?;
                let delay: Duration = frame.delay().into();
                // Keep the entire loop in memory at preview resolution only.
                let buf = frame.buffer();
                let image = if w.max(h) > 320 {
                    let scaled = |n: u32| (n * 320 / w.max(h)).max(1);
                    color(&image::imageops::resize(
                        buf,
                        scaled(w),
                        scaled(h),
                        image::imageops::FilterType::Nearest,
                    ))
                } else {
                    color(buf)
                };
                frames.push((image, delay.max(Duration::from_millis(20))));
            }
        } else {
            let still = image::open(path)?.to_rgba8();
            dimensions = still.dimensions();
            // Large photos can exceed the GPU texture limit. Previews never need more.
            let largest = dimensions.0.max(dimensions.1);
            let still = if largest > STILL_LIMIT {
                let scaled = |n: u32| (u64::from(n) * u64::from(STILL_LIMIT) / u64::from(largest)).max(1) as u32;
                image::imageops::resize(&still, scaled(dimensions.0), scaled(dimensions.1),
                    image::imageops::FilterType::Triangle)
            } else {
                still
            };
            frames.push((color(&still), Duration::ZERO));
        }
        ensure!(!frames.is_empty(), "The thumbnail has no frames.");
        Ok(Self {
            frames,
            index: 0,
            next: Instant::now(),
            texture: None,
            paused: false,
            dimensions,
            bytes: path.metadata()?.len(),
            export: None,
            status: None,
        })
    }

    fn update_texture(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        if self.texture.is_none() || (!self.paused && self.frames.len() > 1 && now >= self.next) {
            if self.texture.is_some() {
                self.index = (self.index + 1) % self.frames.len();
            }
            let (image, delay) = &self.frames[self.index];
            self.next = now + *delay;
            if let Some(texture) = &mut self.texture {
                texture.set(image.clone(), egui::TextureOptions::LINEAR);
            } else {
                self.texture = Some(ctx.load_texture(
                    "thumbnail",
                    image.clone(),
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
        if !self.paused && self.frames.len() > 1 {
            ctx.request_repaint_after(self.next.saturating_duration_since(now));
        }
    }

    fn show(&mut self, ui: &mut Ui, height: f32) {
        self.update_texture(ui.ctx());
        let texture = self.texture.as_ref().unwrap();
        let size = texture.size_vec2();
        let scale = (ui.available_width() / size.x).min(height / size.y);
        ui.add(egui::Image::new(texture).fit_to_exact_size(size * scale));
    }
    fn gif_controls(&mut self, ui: &mut Ui) {
        let Some(dir) = &self.export else {
            return;
        };
        let (w, h) = self.dimensions;
        let seconds = self
            .frames
            .iter()
            .map(|(_, d)| *d)
            .sum::<Duration>()
            .as_secs_f64();
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(if self.paused { "Play" } else { "Pause" })
                .clicked()
            {
                self.paused = !self.paused;
                self.next = Instant::now();
                ui.ctx().request_repaint();
            }
            let mut frame = self.index + 1;
            if ui
                .add(egui::Slider::new(&mut frame, 1..=self.frames.len()).show_value(false))
                .changed()
            {
                self.paused = true;
                self.index = frame - 1;
                self.texture = None;
                ui.ctx().request_repaint();
            }
            ui.monospace(format!("{frame:03} / {:03}", self.frames.len()));
            if ui.button("Save GIF...").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .set_title("Save animated thumbnail")
                    .add_filter("GIF image", &["gif"])
                    .set_file_name("thumbnail.gif")
                    .save_file()
            {
                self.status = Some(
                    if path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"))
                    {
                        std::fs::copy(dir.path().join("preview.gif"), &path)
                            .map(|_| format!("Saved {}", path.display()))
                            .map_err(|e| e.to_string())
                    } else {
                        Err("Choose a filename ending in .gif.".into())
                    },
                );
            }
        });
        ui.weak(format!(
            "{w} x {h} px  |  {seconds:.2} s per loop  |  {:.1} KiB",
            self.bytes as f64 / 1024.0
        ));
        match &self.status {
            Some(Ok(text)) => {
                ui.label(text);
            }
            Some(Err(message)) => {
                ui.colored_label(ui.visuals().error_fg_color, message);
            }
            None => (),
        }
    }
}

enum State {
    Waiting(Instant),
    Loading(mpsc::Receiver<Result<Playback>>),
    Ready(Playback),
    Error(String),
}

pub struct Preview {
    plan: Option<ThumbnailPlan>,
    loop_plan: Option<LoopPreview>,
    cancel: Arc<AtomicBool>,
    state: State,
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Preview {
    pub fn new(plan: Option<ThumbnailPlan>) -> Self {
        let delay = if plan.is_some() {
            Duration::from_millis(180)
        } else {
            Duration::ZERO
        };
        Self {
            plan,
            loop_plan: None,
            cancel: Arc::default(),
            state: State::Waiting(Instant::now() + delay),
        }
    }

    pub fn looping(plan: LoopPreview) -> Self {
        Self {
            loop_plan: Some(plan),
            state: State::Waiting(Instant::now() + Duration::from_millis(180)),
            plan: None,
            cancel: Arc::default(),
        }
    }

    pub fn matches_loop(&self, plan: &LoopPreview) -> bool {
        self.loop_plan.as_ref() == Some(plan)
    }

    pub fn matches(&self, plan: &ThumbnailPlan) -> bool {
        self.plan.as_ref() == Some(plan)
    }

    fn load(&mut self, path: PathBuf, ctx: egui::Context) {
        let plan = self.plan.clone();
        let loop_plan = self.loop_plan.clone();
        let cancel = self.cancel.clone();
        let (tx, rx) = mpsc::channel();
        self.state = State::Loading(rx);
        thread::spawn(move || {
            let result = (|| {
                if let Some(plan) = loop_plan {
                    let dir = tempfile::tempdir()?;
                    plan.render(&path, dir.path(), &cancel)?;
                    return Playback::load(&dir.path().join("preview.gif"));
                }
                let Some(plan) = plan else {
                    return Playback::load(&path);
                };
                let dir = tempfile::tempdir()?;
                plan.render(&path, dir.path(), &cancel)?;
                let mut playback = Playback::load(&dir.path().join(plan.filename()))?;
                if plan.filename() == "preview.gif" {
                    playback.export = Some(dir);
                }
                Ok(playback)
            })();
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    fn poll(&mut self, ui: &Ui, path: &Path) {
        match &self.state {
            State::Waiting(at) => {
                let remaining = at.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    self.load(path.into(), ui.ctx().clone());
                } else {
                    ui.ctx().request_repaint_after(remaining);
                }
            }
            State::Loading(rx) => match rx.try_recv() {
                Ok(Ok(playback)) => self.state = State::Ready(playback),
                Ok(Err(err)) => self.state = State::Error(format!("{err:#}")),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.state = State::Error("Preview stopped.".into())
                }
                Err(mpsc::TryRecvError::Empty) => (),
            },
            _ => (),
        }
    }

    pub fn still_texture(&mut self, ui: &mut Ui, path: &Path) -> Option<TextureHandle> {
        self.poll(ui, path);
        match &mut self.state {
            State::Ready(playback) => {
                playback.update_texture(ui.ctx());
                playback.texture.clone()
            }
            State::Error(message) => {
                ui.colored_label(ui.visuals().error_fg_color, message.as_str());
                None
            }
            _ => {
                ui.spinner();
                None
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui, path: &Path, height: f32) {
        self.poll(ui, path);
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), height),
            egui::Layout::centered_and_justified(egui::Direction::TopDown),
            |ui| match &mut self.state {
                State::Ready(playback) => playback.show(ui, height),
                State::Error(message) => {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        message.lines().next().unwrap_or("Preview failed."),
                    )
                    .on_hover_text(message.as_str());
                }
                _ => {
                    ui.spinner();
                }
            },
        );
        if let State::Ready(playback) = &mut self.state {
            playback.gif_controls(ui);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::{self, Encode, ThumbnailMode};

    #[test]
    fn huge_still_fits_a_texture_but_keeps_its_real_size() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("wide.png");
        RgbaImage::new(10_000, 4).save(&path)?;
        let playback = Playback::load(&path)?;
        assert_eq!(playback.dimensions, (10_000, 4));
        assert_eq!(playback.frames[0].0.size, [2048, 1]);
        Ok(())
    }

    fn test_clip(folder: &Path) -> Result<PathBuf> {
        let path = folder.join("limited.mkv");
        let mut command = media::command(
            std::env::var_os("WALLPAPER_CREATOR_FFMPEG").unwrap_or_else(|| "ffmpeg".into()),
        );
        command
            .args([
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=320x180:r=120:d=1",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=d=1.15",
                "-c:v",
                "libx264",
                "-color_range",
                "tv",
                "-colorspace",
                "bt709",
                "-c:a",
                "pcm_s16le",
            ])
            .arg(&path);
        media::run(
            command,
            &AtomicBool::new(false),
            Some(Duration::from_secs(30)),
            |_| {},
        )?;
        Ok(path)
    }

    #[test]
    fn limited_range_still_at_audio_tail() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let clip = test_clip(dir.path())?;
        let cancel = AtomicBool::new(false);
        let source = media::probe(&clip, &cancel)?;
        assert!(source.seconds.unwrap() > 1.1);
        let options = Encode {
            thumbnail: source.seconds,
            ..Default::default()
        };
        let plan = options.thumbnail_plan(&source)?;
        plan.render(&clip, dir.path(), &cancel)?;
        assert_eq!(
            image::image_dimensions(dir.path().join(plan.filename()))?,
            (512, 288)
        );
        Ok(())
    }

    #[test]
    fn advanced_loop_timing_and_crop() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let clip = test_clip(dir.path())?;
        let cancel = AtomicBool::new(false);
        let source = media::probe(&clip, &cancel)?;
        use media::GifMotion::*;
        for (motion, count) in [(Forward, 8), (Reverse, 8), (PingPong, 14)] {
            let folder = tempfile::tempdir()?;
            let options = Encode {
                thumbnail_mode: ThumbnailMode::Gif,
                gif_duration: Some(0.8),
                gif: media::GifSettings {
                    motion,
                    speed: 2.0,
                    fps: 20,
                    square: true,
                    size: 384,
                    colors: 64,
                    focus: 0.75,
                    dither: media::GifDither::Sierra,
                    ..Default::default()
                },
                ..Default::default()
            };
            let plan = options.thumbnail_plan(&source)?;
            plan.render(&clip, folder.path(), &cancel)?;
            let playback = Playback::load(&folder.path().join(plan.filename()))?;
            assert_eq!(playback.dimensions, (384, 384));
            assert_eq!(playback.frames.len(), count);
            let delays = playback.frames.iter().map(|(_, d)| *d).collect::<Vec<_>>();
            assert_eq!(delays, vec![Duration::from_millis(50); count], "{motion:?}");
        }
        Ok(())
    }

    #[test]
    fn library_gif_activates_only_on_hover() -> Result<()> {
        let scratch = tempfile::tempdir()?;
        let path = scratch.path().join("preview.gif");
        let mut gif = image::codecs::gif::GifEncoder::new(File::create(&path)?);
        gif.encode_frame(image::Frame::new(RgbaImage::from_pixel(
            2,
            1,
            image::Rgba([255, 0, 0, 255]),
        )))?;
        gif.encode_frame(image::Frame::new(RgbaImage::from_pixel(
            2,
            1,
            image::Rgba([0, 0, 255, 255]),
        )))?;
        drop(gif);
        let ctx = egui::Context::default();
        let still = library_still(&path)?;
        assert_eq!(still.pixels[0], egui::Color32::RED);
        let mut browser = LibraryThumbnail {
            still: Some(ctx.load_texture("test-still", still, Default::default())),
            ..Default::default()
        };
        let draw = |browser: &mut LibraryThumbnail, pointer| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(400., 400.),
                )),
                events: vec![egui::Event::PointerMoved(pointer)],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    browser.show(ui, Some(&path), vec2(128., 72.));
                });
            });
        };
        draw(&mut browser, egui::pos2(350., 350.));
        assert!(browser.hover.is_none());
        draw(&mut browser, egui::pos2(20., 20.));
        assert!(browser.hover.is_some());
        draw(&mut browser, egui::pos2(350., 350.));
        assert!(browser.hover.is_none());
        assert!(browser.still.is_some());
        Ok(())
    }

    #[test]
    fn preview_plays_trimmed_gif_and_still() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let clip = dir.path().join("clip.mp4");
        let cancel = AtomicBool::new(false);
        let mut command = media::command(
            std::env::var_os("WALLPAPER_CREATOR_FFMPEG").unwrap_or_else(|| "ffmpeg".into()),
        );
        command
            .args([
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=320x180:r=30:d=2",
                "-c:v",
                "libx264",
            ])
            .arg(&clip);
        media::run(command, &cancel, Some(Duration::from_secs(30)), |_| {})?;
        let source = media::probe(&clip, &cancel)?;
        let mut options = Encode {
            start: Some(0.5),
            end: Some(1.5),
            thumbnail: Some(0.4),
            thumbnail_mode: ThumbnailMode::Gif,
            ..Default::default()
        };
        let ctx = egui::Context::default();
        for (mode, count) in [(ThumbnailMode::Gif, 6), (ThumbnailMode::Frame, 1)] {
            options.thumbnail_mode = mode;
            let plan = options.thumbnail_plan(&source)?;
            plan.render(&clip, dir.path(), &cancel)?;
            let mut playback = Playback::load(&dir.path().join(plan.filename()))?;
            assert_eq!(playback.frames.len(), count);
            for step in 0..=count {
                playback.next = Instant::now();
                let _ = ctx.run(Default::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| playback.show(ui, 168.0));
                });
                assert_eq!(playback.index, step % count);
                assert!(playback.texture.is_some());
            }
        }
        Ok(())
    }
}

/// A browser row keeps its still texture and loads animation only on hover.
#[derive(Default)]
pub struct LibraryThumbnail {
    still: Option<TextureHandle>,
    still_load: Option<mpsc::Receiver<Result<ColorImage>>>,
    broken: bool,
    hover: Option<Preview>,
}

pub fn library_still(path: &Path) -> Result<ColorImage> {
    let reader = image::ImageReader::open(path)?.with_guessed_format()?;
    let (width, height) = reader.into_dimensions()?;
    ensure!(
        (1..=16_000_000).contains(&(width as u64 * height as u64)),
        "Invalid preview dimensions."
    );
    let still = image::ImageReader::open(path)?
        .with_guessed_format()?
        .decode()?
        .thumbnail(384, 216)
        .into_rgba8();
    Ok(ColorImage::from_rgba_unmultiplied(
        [still.width() as usize, still.height() as usize],
        still.as_raw(),
    ))
}

impl LibraryThumbnail {
    pub fn clear_hover(&mut self) {
        self.hover = None;
    }

    pub fn show(&mut self, ui: &mut Ui, path: Option<&Path>, size: egui::Vec2) {
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
        if let Some(path) = path {
            if let Some(load) = &self.still_load {
                match load.try_recv() {
                    Ok(Ok(still)) => {
                        self.still = Some(ui.ctx().load_texture(
                            "library-still",
                            still,
                            Default::default(),
                        ));
                        self.still_load = None;
                    }
                    Ok(Err(_)) | Err(mpsc::TryRecvError::Disconnected) => {
                        self.broken = true;
                        self.still_load = None;
                    }
                    Err(mpsc::TryRecvError::Empty) => (),
                }
            } else if self.still.is_none() && !self.broken {
                let (send, receive) = mpsc::channel();
                let path = path.to_owned();
                let ctx = ui.ctx().clone();
                self.still_load = Some(receive);
                thread::spawn(move || {
                    let _ = send.send(library_still(&path));
                    ctx.request_repaint();
                });
            }
            if self.still.is_some()
                && response.hovered()
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"))
            {
                let hover = self.hover.get_or_insert_with(|| Preview::new(None));
                if matches!(hover.state, State::Waiting(_)) {
                    hover.load(path.to_owned(), ui.ctx().clone());
                }
                if let State::Loading(receiver) = &hover.state
                    && let Ok(result) = receiver.try_recv()
                {
                    hover.state = match result {
                        Ok(playback) => State::Ready(playback),
                        Err(error) => State::Error(error.to_string()),
                    };
                }
            } else {
                self.hover = None;
            }
        }
        let animation = self
            .hover
            .as_mut()
            .and_then(|hover| match &mut hover.state {
                State::Ready(playback) => {
                    playback.update_texture(ui.ctx());
                    playback.texture.as_ref()
                }
                _ => None,
            });
        if let Some(texture) = animation.or(self.still.as_ref()) {
            let pixels = texture.size_vec2();
            let scale = (rect.width() / pixels.x).min(rect.height() / pixels.y);
            ui.painter().image(
                texture.id(),
                egui::Rect::from_center_size(rect.center(), pixels * scale),
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                egui::Color32::WHITE,
            );
        } else {
            ui.painter()
                .rect_filled(rect, 4., ui.visuals().faint_bg_color);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                if path.is_none() || self.broken {
                    "No preview"
                } else {
                    "Loading…"
                },
                egui::FontId::proportional(12.),
                ui.visuals().weak_text_color(),
            );
        }
    }
}

pub struct CompressionPlayback {
    pub sample: crate::media::compression::Sample,
    measurements: [crate::media::compression::Measurement; 2],
    playback: Playback,
    zoom: f32,
}

impl CompressionPlayback {
    pub fn new(result: crate::media::compression::Results) -> Self {
        let dimensions = (result.width * 2, result.height);
        let size = [dimensions.0 as usize, dimensions.1 as usize];
        let delay = Duration::from_secs_f64(1.0 / f64::from(crate::media::compression::PREVIEW_FPS));
        let frames = result.pixels.chunks_exact(size[0] * size[1] * 3)
            .map(|rgb| (ColorImage::from_rgb(size, rgb), delay)).collect();
        Self {
            sample: result.sample,
            measurements: result.measurements,
            playback: Playback {
                frames, index: 0, next: Instant::now(), texture: None, paused: false,
                dimensions, export: None, bytes: 0, status: None,
            },
            zoom: 1.0,
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let playback = &mut self.playback;
        ui.horizontal_wrapped(|ui| {
            if ui.button(if playback.paused { "Play" } else { "Pause" }).clicked() {
                playback.paused = !playback.paused;
                playback.next = Instant::now();
            }
            let mut index = playback.index;
            if ui.add(egui::Slider::new(&mut index, 0..=playback.frames.len()-1).show_value(false).text("Frame")).changed() {
                playback.paused = true;
                playback.index = index;
                playback.texture = None;
            }
            ui.add(egui::Slider::new(&mut self.zoom, 1.0..=4.0).text("Zoom"));
        });
        playback.update_texture(ui.ctx());
        let texture = playback.texture.as_ref().unwrap();
        let size = texture.size_vec2() * vec2(0.5, 1.0);
        let gap = ui.spacing().item_spacing.x;
        let scale = (((ui.available_width() - gap) * 0.5).max(1.0) / size.x).min(240.0 / size.y);
        ui.horizontal(|ui| {
            for (index, m) in self.measurements.iter().enumerate() {
                ui.vertical(|ui| {
                    ui.strong(if index == 0 { "A" } else { "B" });
                    let center = egui::pos2(0.25 + 0.5 * index as f32, 0.5);
                    let uv = egui::Rect::from_center_size(center, vec2(0.5, 1.0) / self.zoom);
                    ui.add(egui::Image::new(texture).uv(uv).fit_to_exact_size(size * scale));
                    ui.label(format!("{:.1} KiB · {:.2} s encode", m.bytes as f64 / 1024.0, m.encode_time.as_secs_f64()));
                    ui.label(format!("≈ {:.2} MB full clip", m.projected_bytes / 1e6));
                });
            }
        });
        ui.weak("Full-size estimates extrapolate this sample. Motion, keyframes, audio and container overhead vary across the clip.");
    }
}
