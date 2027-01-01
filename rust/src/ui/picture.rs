use super::*;
use crate::media::{Picture, Scaler};

pub(super) fn encoding(
    ui: &mut Ui,
    options: &mut Encode,
    source: &Source,
    previous_codec: &mut Codec,
    hardware: &Hardware,
) {
    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_label(options.codec != Codec::Copy, t("Encode & adjust"))
            .clicked()
            && options.codec == Codec::Copy
        {
            options.codec = *previous_codec;
        }
        if ui
            .add_enabled(
                source.can_keep() && options.looping.mode == LoopMode::Off
                    && !options.retimed() && options.crop.is_none(),
                egui::SelectableLabel::new(options.codec == Codec::Copy, "Native video"),
            )
            .on_disabled_hover_text(
                tip("Requires H.264, HEVC or AV1 with even dimensions, square pixels, no rotation and no loop, speed change or crop."),
            )
            .clicked()
            && options.codec != Codec::Copy
        {
            *previous_codec = options.codec;
            options.codec = Codec::Copy;
        }
    });
    if options.codec == Codec::Copy {
        muted(
            ui,
            "Copies the original video into an MP4 without re-encoding. Keeps its resolution, bit depth and frame timing. Filters and trimming are bypassed.",
        );
        return;
    }
    let before = (options.codec, options.device);
    select(ui, "codec", "Video codec", &mut options.codec, |codec| {
        codec != Codec::Copy
    });
    if matches!(options.codec, Codec::Hevc | Codec::Av1) {
        ui.checkbox(&mut options.ten_bit, t("10-bit output"))
            .on_hover_text(
                tip("Requires 10-bit encoder and decoder support. Does not convert SDR to HDR."),
            );
        muted(
            ui,
            "Playback depends on available Wallpaper Engine decoders.",
        );
    } else {
        options.ten_bit = false;
    }
    if !media::is_supported(hardware, options.device, options.codec, options.ten_bit) {
        options.device = Device::Cpu;
        options.quality = None;
    }
    select(
        ui,
        "device",
        "Encoder device",
        &mut options.device,
        |device| media::is_supported(hardware, device, options.codec, options.ten_bit),
    );
    if before != (options.codec, options.device) {
        if let Some(q) = options.quality
            && !options.quality_range().contains(&q)
        {
            options.quality = None;
        }
        if let Some(b) = &mut options.bframes {
            *b = (*b).min(if options.device == Device::Cpu { 16 } else { 4 });
        }
        if options.device == Device::Amf && options.speed == media::Speed::VerySlow {
            options.speed = media::Speed::Slow;
        }
    }
}

pub(super) fn dimensions(ui: &mut Ui, options: &mut Encode, source: &Source) {
    section(ui, "Dimensions and timing");
    let (w, h) = options.crop.map_or_else(|| source.video.display_size(), |crop| crop.size());
    ui.horizontal_wrapped(|ui| {
        ui.label(t("Scale"));
        if ui
            .selectable_label(
                options.width.is_none() && options.upscale.is_none(),
                t("Native"),
            )
            .clicked()
        {
            options.width = None;
            options.height = None;
            options.upscale = None;
        }
        for factor in [1.5, 2.0, 3.0, 4.0] {
            let fits = f64::from(w.max(h)) * factor <= 8192.0;
            if ui
                .add_enabled(
                    fits,
                    egui::SelectableLabel::new(
                        options.upscale == Some(factor),
                        format!("{factor}×"),
                    ),
                )
                .on_disabled_hover_text(tip("This would exceed 8192 pixels on one side."))
                .clicked()
            {
                if options.upscale.is_none() && options.width.is_none() {
                    options.scaler = Scaler::Lanczos;
                }
                options.upscale = Some(factor);
                options.width = None;
                options.height = None;
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(t("Fixed size"));
        for (label, x, y) in [
            ("720p", 1280, 720),
            ("1080p", 1920, 1080),
            ("1440p", 2560, 1440),
            ("4K", 3840, 2160),
        ] {
            let size = if w < h { (y, x) } else { (x, y) };
            let selected = options.width.zip(options.height) == Some(size);
            if ui.selectable_label(selected, label).clicked() {
                options.width = Some(size.0);
                options.height = Some(size.1);
                options.upscale = None;
            }
        }
        if options.width.is_none() && ui.button(t("Custom")).clicked() {
            let (x, y) = options.output_size(source);
            options.width = Some(x.clamp(16, 8192));
            options.height = Some(y.clamp(16, 8192));
            options.upscale = None;
        }
    });
    if let (Some(width), Some(height)) = (&mut options.width, &mut options.height) {
        ui.horizontal_wrapped(|ui| {
            for (v, suffix) in [(&mut *width, " px wide"), (&mut *height, " px high")] {
                if ui
                    .add(
                        egui::DragValue::new(v)
                            .range(16..=8192)
                            .speed(2.0)
                            .suffix(suffix),
                    )
                    .drag_stopped()
                {
                    *v &= !1;
                }
            }
            if ui.button(t("Swap width and height")).clicked() {
                std::mem::swap(width, height);
            }
        });
        select(ui, "fit", "Resize mode", &mut options.fit, |_| true);
    }
    if options.width.is_some() || options.upscale.is_some() {
        select(ui, "scaler", "Scaling filter", &mut options.scaler, |_| {
            true
        });
        ui.checkbox(&mut options.precise_scaling, t("High precision scaling"))
            .on_hover_text(tip("Use accurate rounding and full chroma interpolation during resizing."));
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(t("Frame rate"));
        ui.selectable_value(&mut options.fps, None, t("Native"));
        for fps in [24.0, 30.0, 60.0, 120.0] {
            ui.selectable_value(&mut options.fps, Some(fps), format!("{fps}"));
        }
        if options.fps.is_none() && ui.button(t("Custom")).clicked() {
            options.fps = Some(
                options
                    .fps
                    .or(source.video.fps())
                    .unwrap_or(30.0)
                    .clamp(1.0, 240.0),
            );
        }
    });
    if let Some(fps) = &mut options.fps {
        ui.add(
            egui::DragValue::new(fps)
                .speed(0.05)
                .range(1.0..=240.0)
                .max_decimals(3)
                .suffix(" fps"),
        );
    }
    let duration = source.seconds.unwrap_or(86_400.0).max(0.01);
    optional_f64(
        ui,
        "start",
        "Trim start (s)",
        &mut options.start,
        0.0,
        0.0..=duration,
    );
    optional_f64(
        ui,
        "end",
        "Trim end (s)",
        &mut options.end,
        duration,
        0.0..=duration,
    );
    let mut speed = options.playback_rate();
    labeled(ui, "Playback speed", |ui| {
        if ui.add(egui::DragValue::new(&mut speed).range(0.25..=4.0)
            .speed(0.01).max_decimals(3).suffix("×")).changed() {
            options.playback_speed = (speed != 1.0).then_some(speed);
            if options.retimed() && options.audio == Audio::Copy {
                options.audio = Audio::Auto;
            }
        }
    });
    if options.retimed() {
        muted(ui, "Speed changes require video encoding and AAC or muted audio.");
    }
    let (x, y) = options.output_size(source);
    if x % 2 != 0 || y % 2 != 0 {
        ui.colored_label(
            ui.visuals().error_fg_color,
            t("Width and height must be even."),
        );
    }
    if u64::from(x) * u64::from(y) > 3840 * 2160 {
        muted(
            ui,
            "Above 4K. Check your encoder and playback limits before building.",
        );
    }
}

#[derive(Default)]
pub(super) struct Comparison {
    enabled: bool,
    time: f64,
    preview: Option<Preview>,
}

pub(super) fn enhancements(
    ui: &mut Ui,
    options: &mut Encode,
    source: &Source,
    path: &Path,
    comparison: &mut Comparison,
) {
    section(ui, "Picture enhancements");
    let p = &mut options.picture;
    let color = (p.brightness, p.contrast, p.saturation);
    ui.horizontal_wrapped(|ui| {
        for (label, preset) in [
            (
                "Crisp",
                Picture {
                    sharpen: 45,
                    ..Default::default()
                },
            ),
            (
                "Clean",
                Picture {
                    denoise: 32,
                    sharpen: 20,
                    ..Default::default()
                },
            ),
            (
                "Animation",
                Picture {
                    deband: 35,
                    denoise: 12,
                    sharpen: 15,
                    ..Default::default()
                },
            ),
        ] {
            let preset = Picture {
                brightness: color.0,
                contrast: color.1,
                saturation: color.2,
                ..preset
            };
            if ui.selectable_label(*p == preset, label).clicked() {
                *p = preset;
            }
        }
        if ui.button(t("Reset picture")).clicked() {
            *p = Picture {
                brightness: color.0,
                contrast: color.1,
                saturation: color.2,
                ..Default::default()
            };
        }
    });
    ui.add(
        egui::Slider::new(&mut p.sharpen, 0..=100)
            .suffix("%")
            .text("Sharpen"),
    );
    if p.sharpen > 0 {
        select(ui, "sharp-method", "Method", &mut p.method, |_| true);
    }
    ui.add(
        egui::Slider::new(&mut p.denoise, 0..=100)
            .suffix("%")
            .text("Reduce noise"),
    );
    ui.add(
        egui::Slider::new(&mut p.deband, 0..=100)
            .suffix("%")
            .text("Reduce banding"),
    );
    ui.add(egui::Slider::new(&mut p.detail,-100..=100).text("Detail level"))
        .on_hover_text(tip("Negative values soften fine texture. Positive values add local contrast to small details."));
    ui.checkbox(&mut p.deinterlace, t("Deinterlace"))
        .on_hover_text(tip("For interlaced footage with comb-like edges in motion."));
    ui.checkbox(&mut comparison.enabled, t("Compare details"));
    if !comparison.enabled {
        comparison.preview = None;
        return;
    }
    let duration = options.clip_length(source).unwrap_or(86400.0);
    let last = (duration - 1.0 / source.video.fps().unwrap_or(30.0)).max(0.0);
    comparison.time = comparison.time.clamp(0.0, last);
    ui.add(
        egui::Slider::new(&mut comparison.time, 0.0..=last)
            .suffix(" s")
            .text("Time in clip"),
    );
    muted(
        ui,
        "Center crop before compression. Left uses bicubic scaling. Right uses your settings.",
    );
    match options.comparison_plan(source, comparison.time) {
        Ok(plan) => {
            if comparison
                .preview
                .as_ref()
                .is_none_or(|preview| !preview.matches(&plan))
            {
                comparison.preview = Some(Preview::new(Some(plan)));
            }
            comparison.preview.as_mut().unwrap().show(ui, path, 224.0);
        }
        Err(err) => {
            comparison.preview = None;
            ui.colored_label(ui.visuals().error_fg_color, err.to_string());
        }
    }
}

use media::looping::{self, Curve, LoopMode, LoopPlan, LoopPreview, ReturnAudio, Timing};

#[derive(Default)]
pub(super) struct LoopControls {
    preview_enabled: bool,
    preview: Option<Preview>,
    search: Option<LoopSearch>,
}

struct LoopSearch {
    timing: Timing,
    cancel: Arc<AtomicBool>,
    updates: Receiver<Result<Vec<looping::Match>>>,
    result: Option<Result<Vec<looping::Match>>>,
}

impl Drop for LoopSearch {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub(super) fn loops(
    ui: &mut Ui,
    options: &mut Encode,
    source: &Source,
    path: &Path,
    controls: &mut LoopControls,
) {
    section(ui, "Loop construction");
    let previous = options.looping.mode;
    select(
        ui,
        "loop-mode",
        "Playback",
        &mut options.looping.mode,
        |_| true,
    );
    let has_audio = !source.audio.is_empty() && options.audio != Audio::Mute;
    if previous == LoopMode::Off
        && options.looping.mode != LoopMode::Off
        && options.audio == Audio::Copy
    {
        options.audio = Audio::Auto;
    }
    if options.looping.mode == LoopMode::Blend {
        let overlap = options.looping.overlap.get_or_insert_with(|| {
            options.end.or(source.seconds).map_or(1.0, |end| {
                ((end - options.start.unwrap_or_default()) / 4.0).clamp(0.01, 1.0)
            })
        });
        ui.horizontal(|ui| {
            ui.label(t("Overlap"));
            ui.add(
                egui::DragValue::new(overlap)
                    .range(0.001..=86_400.0)
                    .speed(0.01)
                    .suffix(" s"),
            );
        });
        if has_audio {
            select::<Curve>(
                ui,
                "crossfade",
                "Audio crossfade",
                &mut options.looping.curve,
                |_| true,
            );
        }
    }
    if options.looping.mode == LoopMode::PingPong && has_audio {
        select::<ReturnAudio>(
            ui,
            "return-audio",
            "Return audio",
            &mut options.looping.return_audio,
            |_| true,
        );
    }
    let timing = Timing::new(options, source);
    if controls
        .search
        .as_ref()
        .is_some_and(|job| timing.as_ref().ok() != Some(&job.timing))
    {
        controls.search = None;
    }
    ui.horizontal_wrapped(|ui| {
        if controls
            .search
            .as_ref()
            .is_some_and(|job| job.result.is_none())
        {
            ui.spinner();
            if ui.button(t("Cancel search")).clicked() {
                controls.search = None;
            }
        } else if ui
            .add_enabled(
                timing.as_ref().is_ok_and(|t| t.frames >= 8),
                egui::Button::new(t("Find matching boundaries")),
            )
            .clicked()
            && let Ok(timing) = timing
        {
            let path = path.to_owned();
            let source = source.clone();
            let ctx = ui.ctx().clone();
            let cancel = Arc::new(AtomicBool::new(false));
            let worker_cancel = cancel.clone();
            let (send, updates) = mpsc::channel();
            thread::spawn(move || {
                let _ = send.send(looping::find_matches(
                    &path,
                    &source,
                    timing,
                    &worker_cancel,
                ));
                ctx.request_repaint();
            });
            controls.search = Some(LoopSearch {
                timing,
                cancel,
                updates,
                result: None,
            });
        }
    });
    if let Some(search) = &mut controls.search {
        if search.result.is_none() {
            match search.updates.try_recv() {
                Ok(result) => search.result = Some(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    search.result = Some(Err(anyhow::anyhow!("Boundary search stopped.")))
                }
                Err(mpsc::TryRecvError::Empty) => (),
            }
        }
        match &search.result {
            Some(Ok(matches)) if matches.is_empty() => {
                muted(ui, "No matching boundaries in this range.")
            }
            Some(Ok(matches)) => {
                for candidate in matches {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("{:.3}–{:.3} s", candidate.start, candidate.end));
                        if candidate.weak {
                            ui.colored_label(pal().warning, t("Weak match"));
                        }
                        if ui.small_button(t("Use range")).clicked() {
                            options.start = Some(candidate.start);
                            options.end = Some(candidate.end);
                        }
                    });
                }
            }
            Some(Err(error)) => {
                ui.colored_label(pal().danger, error.to_string());
            }
            _ => (),
        }
    }
    match LoopPlan::new(options, source) {
        Ok(Some(plan)) => {
            ui.label(format!(
                "{:.3} s · {} frames",
                plan.duration(),
                plan.frames()
            ));
            ui.checkbox(&mut controls.preview_enabled, t("Repeat loop preview"));
            if controls.preview_enabled {
                match LoopPreview::new(options, source) {
                    Ok(Some(plan)) => {
                        if plan.excerpt() {
                            muted(ui, "Preview shows the final and initial four seconds.");
                        }
                        if controls
                            .preview
                            .as_ref()
                            .is_none_or(|preview| !preview.matches_loop(&plan))
                        {
                            controls.preview = Some(Preview::looping(plan));
                        }
                        controls.preview.as_mut().unwrap().show(ui, path, 192.0);
                    }
                    Err(error) => {
                        controls.preview = None;
                        ui.colored_label(pal().danger, error.to_string());
                    }
                    Ok(None) => (),
                }
            } else {
                controls.preview = None;
            }
        }
        Err(error) => {
            controls.preview = None;
            ui.colored_label(pal().danger, error.to_string());
        }
        Ok(None) => controls.preview = None,
    }
}

mod framing;
pub(super) use framing::{FramingControls, framing};


pub(super) fn stabilization(ui: &mut Ui, options: &mut Encode, unavailable: Option<&str>) {
    section(ui, "Stabilization");
    let mut enabled = options.stabilization.is_some();
    if ui.add_enabled(unavailable.is_none() || enabled, egui::Checkbox::new(&mut enabled, t("Stabilize trimmed video"))).changed() {
        options.stabilization = enabled.then(Default::default);
    }
    if let Some(reason) = unavailable {
        muted(ui, reason);
    }
    if let Some(settings) = &mut options.stabilization {
        ui.add_enabled_ui(unavailable.is_none(), |ui| {
            ui.add(egui::Slider::new(&mut settings.smoothing, 1..=120).text("Smoothing (frames)"));
            ui.checkbox(&mut settings.border_crop, t("Crop borders automatically"));
            muted(ui, "FFmpeg stabilization processes video at 8-bit precision.");
        });
    }
    ui.separator();
}

#[derive(Default)]
pub(super) struct CompressionControls {
    start: f64,
    length: Option<f64>,
    quality: Option<[u32; 2]>,
    settings: String,
    pub(super) result: Option<crate::preview::CompressionPlayback>,
}

impl CompressionControls {
    pub(super) fn show(&mut self, ui: &mut Ui, options: &Encode, source: &Source) -> Option<media::compression::Sample> {
        let mut action = None;
        ui.collapsing("Compression comparison", |ui| {
            let duration = match media::compression::duration(options, source) {
                Ok(duration) if duration >= 0.25 => duration,
                _ => { muted(ui, "Choose an output clip at least 0.25 seconds long."); return; }
            };
            let settings = serde_json::to_string(options).unwrap_or_default();
            if self.settings != settings {
                self.result = None;
                self.settings = settings;
            }
            let length = self.length.get_or_insert(duration.min(2.0));
            *length = length.clamp(0.25, duration.min(3.0));
            self.start = self.start.clamp(0.0, duration - *length);
            labeled(ui, "Sample length (s)", |ui| {
                ui.add(egui::DragValue::new(length).range(0.25..=duration.min(3.0)).speed(0.05));
            });
            labeled(ui, "Sample start in output (s)", |ui| {
                ui.add(egui::DragValue::new(&mut self.start).range(0.0..=(duration - *length)).speed(0.05));
            });
            self.start = self.start.min(duration - *length);
            let default = options.quality.unwrap_or_else(|| options.default_quality());
            let bounds = options.quality_range();
            let quality = self.quality.get_or_insert([default, (default + 8).min(*bounds.end())]);
            for (index, label) in ["A", "B"].into_iter().enumerate() {
                quality[index] = quality[index].clamp(*bounds.start(), *bounds.end());
                labeled(ui, &format!("{label} · {}", options.device.quality_name()), |ui| {
                    ui.add(egui::Slider::new(&mut quality[index], bounds.clone()));
                });
            }
            let sample = media::compression::Sample { start: self.start, length: *length, quality: *quality };
            if self.result.as_ref().is_some_and(|result| result.sample != sample) {
                self.result = None;
            }
            if ui.add_enabled(quality[0] != quality[1], egui::Button::new(t("Encode comparison samples"))).clicked() {
                self.result = None;
                action = Some(sample);
            }
            if let Some(result) = &mut self.result {
                if options.audio == Audio::Copy && !source.audio.is_empty() {
                    muted(ui, "Samples encode AAC so both audio tracks use the same cut.");
                }
                result.show(ui);
            }
        });
        action
    }
}
