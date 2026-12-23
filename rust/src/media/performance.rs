use super::*;
use std::collections::BTreeSet;

pub fn mp4_byte_limit(budget_mb: Option<u32>, other: impl IntoIterator<Item = u64>) -> u64 {
    other.into_iter()
        .chain(budget_mb.filter(|mb| *mb > 0).map(|mb| u64::from(mb) * 1_000_000))
        .chain([MAX_TEXTURE]).min().unwrap()
}

pub fn check_mp4_size(bytes: u64, budget_mb: Option<u32>, batch_bytes: Option<u64>) -> Result<()> {
    let budget = mp4_byte_limit(budget_mb, batch_bytes);
    ensure!(bytes <= budget, "Encoded MP4 is {:.2} MB and exceeds its {:.2} MB budget. Lower bitrate or shorten the clip.",
        bytes as f64 / 1e6, budget as f64 / 1e6);
    Ok(())
}

pub fn estimate_flac_mb(options: &Encode, source: &Source, lossless_layer: bool) -> Option<f64> {
    if !lossless_layer || source.audio.is_empty() || options.audio == Audio::Mute {
        return None;
    }
    let duration = match LoopPlan::new(options, source).ok()? {
        Some(plan) => plan.duration(),
        None => options.clip_length(source)?,
    };
    // Typical stereo 16-bit 48 kHz FLAC averages ~950 kbps; labeled as an estimate.
    Some(duration * 950.0 / 8000.0)
}

#[derive(Clone, Debug, Default)]
pub struct SizeProposal {
    pub target_bitrate_kbps: Option<u32>,
    pub shorter_trim_end: Option<f64>,
    pub smaller_output: Option<(u32, u32)>,
}

pub fn size_proposals(options: &Encode, source: &Source, budget_bytes: u64) -> SizeProposal {
    let mut proposal = SizeProposal::default();
    if let Some((bitrate, trim)) = budget_advice(options, source, budget_bytes) {
        if bitrate >= 100 && options.target_size_mb.is_none() {
            proposal.target_bitrate_kbps = Some(bitrate);
        }
        let start = options.start.unwrap_or_default();
        let current_len = options.clip_length(source).unwrap_or(0.0);
        let output_len = output_duration(options, source).ok().flatten().unwrap_or(current_len);
        if trim > 0.25 && trim + 0.05 < output_len {
            // The budget is in output seconds. Trims are in source seconds, which
            // differ when the playback speed or loop mode changes the length.
            let source_len = options.source_clip_length(source).unwrap_or(output_len);
            let end = start + source_len * trim / output_len;
            proposal.shorter_trim_end = Some((end * 100.0).floor() / 100.0);
        }
    }
    if options.codec != Codec::Copy {
        let (w, h) = options.output_size(source);
        proposal.smaller_output = project::performance::stepped_output(w, h);
    }
    proposal
}

#[derive(Clone, Debug)]
pub enum UndoEntry {
    ReduceParticles(bool),
    ReduceBlur(bool),
    OutputSize { width: Option<u32>, height: Option<u32>, upscale: Option<f64> },
    Bitrate { rate: Rate, bitrate: Option<u32>, quality: Option<u32> },
    TrimEnd(Option<f64>),
}

impl UndoEntry {
    pub fn label(&self) -> &'static str {
        match self {
            Self::ReduceParticles(_) => "particle reduction",
            Self::ReduceBlur(_) => "blur reduction",
            Self::OutputSize { .. } => "output dimensions",
            Self::Bitrate { .. } => "target bitrate",
            Self::TrimEnd(_) => "shorter trim",
        }
    }
}

pub fn apply_optimization(
    options: &mut Encode,
    action: &project::performance::OptimizationAction,
) -> UndoEntry {
    use project::performance::OptimizationAction;
    match action {
        OptimizationAction::LowerParticles => {
            let prev = options.performance.reduce_particles;
            options.performance.reduce_particles = true;
            UndoEntry::ReduceParticles(prev)
        }
        OptimizationAction::ReduceBlur => {
            let prev = options.performance.reduce_blur;
            options.performance.reduce_blur = true;
            UndoEntry::ReduceBlur(prev)
        }
        OptimizationAction::SmallerOutput { width, height } => {
            let prev = UndoEntry::OutputSize {
                width: options.width,
                height: options.height,
                upscale: options.upscale.take(),
            };
            options.width = Some(*width);
            options.height = Some(*height);
            prev
        }
    }
}

pub fn apply_target_bitrate(options: &mut Encode, kbps: u32) -> UndoEntry {
    let prev = UndoEntry::Bitrate {
        rate: options.rate,
        bitrate: options.bitrate,
        quality: options.quality,
    };
    options.rate = Rate::Bitrate;
    options.bitrate = Some(kbps.clamp(100, 150_000));
    options.quality = None;
    prev
}

pub fn apply_trim_end(options: &mut Encode, end: f64) -> UndoEntry {
    let prev = UndoEntry::TrimEnd(options.end);
    options.end = Some(end);
    prev
}

pub fn undo_change(options: &mut Encode, entry: UndoEntry) {
    match entry {
        UndoEntry::ReduceParticles(prev) => options.performance.reduce_particles = prev,
        UndoEntry::ReduceBlur(prev) => options.performance.reduce_blur = prev,
        UndoEntry::OutputSize { width, height, upscale } => {
            options.upscale = upscale;
            options.width = width;
            options.height = height;
        }
        UndoEntry::Bitrate { rate, bitrate, quality } => {
            options.rate = rate;
            options.bitrate = bitrate;
            options.quality = quality;
        }
        UndoEntry::TrimEnd(prev) => options.end = prev,
    }
}

pub(super) const PAYLOAD_FRACTION: f64 = 0.97;

pub(super) fn output_duration(options: &Encode, source: &Source) -> Result<Option<f64>> {
    Ok(match LoopPlan::new(options, source)? {
        Some(plan) => Some(plan.duration()),
        None => options.clip_length(source),
    })
}

fn video_budget(options: &Encode, track: Option<&Stream>, budget: u64, duration: f64) -> (u32, f64) {
    let audio = if track.is_some() && options.audio != Audio::Mute {
        options.audio_bitrate.unwrap_or(192)
    } else {
        0
    };
    let payload = budget as f64 * PAYLOAD_FRACTION * 8.0 / 1000.0;
    let bitrate = ((payload / duration).floor() as u32).saturating_sub(audio);
    let trim = payload / (f64::from(options.bitrate.unwrap_or(6000)) + f64::from(audio));
    (bitrate, trim)
}

pub fn budget_advice(options: &Encode, source: &Source, budget: u64) -> Option<(u32, f64)> {
    let duration = output_duration(options, source).ok()??;
    let track = options.validate(source).ok()?;
    if options.codec == Codec::Copy || (options.audio == Audio::Copy && track.is_some()) {
        return None;
    }
    Some(video_budget(options, track, budget, duration))
}

pub fn target_plan(options: &Encode, source: &Source, target_mb: f64, batch_budget: Option<u64>) -> Result<(Encode, u64)> {
    ensure!((0.000001..=MAX_TEXTURE as f64 / 1e6).contains(&target_mb),
        "Choose a positive MP4 size target within the 2 GB limit.");
    ensure!(options.codec != Codec::Copy, "Choose an encoder to target an MP4 size.");
    let mut resolved = options.clone();
    resolved.target_size_mb = None;
    resolved.rate = Rate::Bitrate;
    resolved.quality = None;
    resolved.bitrate = None;
    resolved.peak = None;
    resolved.buffer = None;
    let track = resolved.validate(source)?;
    ensure!(options.audio != Audio::Copy || track.is_none(),
        "Choose encoded audio or mute to target an MP4 size.");
    let budget = mp4_byte_limit(options.mp4_budget_mb, batch_budget.into_iter().chain([(target_mb * 1e6).round() as u64]));
    let duration = output_duration(&resolved, source)?.filter(|duration| duration.is_finite() && *duration > 0.0)
        .context("Target file size requires a known output duration.")?;
    let (bitrate, _) = video_budget(&resolved, track, budget, duration);
    ensure!(bitrate >= 100,
        "This target leaves less than 100 kbps for video after audio and the 3% overhead reserve. Increase the target, shorten the clip or reduce audio bitrate.");
    let bitrate = bitrate.min(150_000);
    resolved.bitrate = Some(bitrate);
    if resolved.can_limit_rate() {
        resolved.peak = Some(bitrate);
        // Keep the encoder's burst window small relative to a short clip budget.
        resolved.buffer = Some((bitrate / 4).max(100));
    }
    Ok((resolved, budget))
}

pub(super) fn check_target_size(bytes: u64, budget: u64, bitrate: u32) -> Result<()> {
    if check_mp4_size(bytes, None, Some(budget)).is_err() {
        let suggested = ((f64::from(bitrate) * budget as f64 / bytes as f64 * 0.9).floor() as u32)
            .min(bitrate.saturating_sub(1));
        let advice = if suggested >= 100 {
            format!("Try {suggested} kbps or lower in Variable bitrate mode, or shorten the clip.")
        } else {
            "Shorten the clip or reduce audio bitrate.".into()
        };
        bail!("Encoded MP4 is {:.3} MB and exceeds its {:.3} MB size target. {advice}", bytes as f64 / 1e6, budget as f64 / 1e6);
    }
    Ok(())
}

pub(super) fn listed(kind: &str, cancel: &AtomicBool) -> Result<BTreeSet<String>> {
    let mut command = ffmpeg();
    command.args(["-hide_banner", kind]);
    let output = run(command, cancel, Some(Duration::from_secs(10)), |_| {})?;
    Ok(output.lines().filter_map(|line| {
        let mut words = line.split_whitespace();
        let flags = words.next()?;
        flags.chars().all(|c| c == '.' || c.is_ascii_uppercase())
            .then(|| words.next().map(str::to_owned)).flatten()
    }).collect())
}

pub fn check_media(options: &Encode, source: &Source, hardware: &Hardware, lossless_layer: bool, cancel: &AtomicBool) -> Result<project::performance::Compatibility> {
    let mut report = project::performance::Compatibility::default();
    let track = match options.validate(source) {
        Ok(track) => track,
        Err(error) => {
            report.errors.push(format!("Export settings: {error:#}"));
            return Ok(report);
        }
    };
    let sizing = options.target_size_mb
        .map(|target| target_plan(options, source, target, None)).transpose()?;
    let options = sizing.as_ref().map_or(options, |(resolved, _)| resolved);
    let encoders = listed("-encoders", cancel)?;
    let available_filters = listed("-filters", cancel)?;
    let mut required_encoders = BTreeSet::new();
    let mut required_filters = BTreeSet::new();
    required_filters.insert("scale".to_string());
    if options.stabilization.is_some() {
        required_filters.extend(stabilization::FILTERS.map(str::to_string));
        if options.ten_bit {
            report.warnings.push("FFmpeg stabilization processes video at 8-bit precision before 10-bit encoding.".into());
        }
    }
    let loop_plan = LoopPlan::new(options, source)?;
    if options.codec != Codec::Copy {
        let mut command = ffmpeg();
        options.append_encoder(&mut command);
        let mut args = command.get_args();
        if args.next() == Some(OsStr::new("-c:v"))
            && let Some(encoder) = args.next()
        {
            required_encoders.insert(encoder.to_string_lossy().to_string());
        }
        let sampling = loop_plan.map(|plan| plan.sampling())
            .or_else(|| options.fps.map(|fps| format!("fps={fps}")));
        required_filters.extend(options.picture_filters(source, sampling).into_iter()
            .map(|filter| filter.split('=').next().unwrap().to_string()));
        required_filters.insert("format".into());
        if options.retimed() {
            required_filters.insert("setpts".into());
        }
        if options.device != Device::Cpu && !is_supported(hardware, options.device, options.codec, options.ten_bit) {
            report.warnings.push("The selected hardware encoder was not detected as usable. Try CPU encoding if the device refuses this export.".into());
        }
    }
    let thumb = options.thumbnail_plan(source)?;
    if thumb.animation.is_some() {
        required_encoders.insert("gif".into());
        required_filters.extend(["fps", "split", "palettegen", "paletteuse"].map(str::to_string));
    } else {
        required_encoders.insert("mjpeg".into());
    }
    if let Some(track) = track.filter(|_| options.audio != Audio::Mute) {
        if loop_plan.is_some() || (options.audio != Audio::Copy
            && !(options.audio == Audio::Auto && options.codec == Codec::Copy
                && track.codec_name == "aac" && options.channels == Channels::Auto
                && options.sample_rate == AudioRate::Auto && options.audio_bitrate.is_none()))
        {
            required_encoders.insert("aac".into());
        }
        if options.retimed() {
            required_filters.extend(["aresample", "atempo", "apad", "atrim"].map(str::to_string));
        }
        if lossless_layer {
            required_encoders.insert("flac".into());
            required_filters.extend(["aresample", "apad"].map(str::to_string));
        }
    }
    for encoder in required_encoders.difference(&encoders) {
        report.errors.push(format!("FFmpeg encoder {encoder} is missing. Change the encoder or install an FFmpeg build that includes it."));
    }
    for filter in required_filters.difference(&available_filters) {
        report.errors.push(format!("FFmpeg filter {filter} is missing. Disable the option that requires it or install an FFmpeg build that includes it."));
    }
    Ok(report)
}

pub fn benchmark(input: &Path, options: &Encode, source: &Source, effects: &[String], cancel: &AtomicBool) -> Result<String> {
    let sample_step = 0.2;
    let count = options.clip_length(source).map_or(5, |duration| ((duration / sample_step).ceil() as usize).clamp(1, 5));
    let stage = tempfile::tempdir()?;
    let mut times = Vec::new();
    for index in 0..count {
        let mut settings = options.clone();
        settings.thumbnail_mode = ThumbnailMode::Frame;
        settings.thumbnail = Some(index as f64 * sample_step);
        let plan = settings.thumbnail_plan(source)?;
        let folder = stage.path().join(index.to_string());
        fs::create_dir(&folder)?;
        let before = std::time::Instant::now();
        plan.render_at_size(input, &folder, cancel, 512)?;
        let frame = image::open(folder.join(plan.filename()))?;
        times.push((frame.width(), frame.height(), before.elapsed().as_secs_f64() * 1000.0));
    }
    let (width, height) = options.output_size(source);
    let samples = times.iter().map(|(w,h,ms)| format!("{w} × {h}, {ms:.1} ms")).collect::<Vec<_>>().join("\n");
    Ok(format!("Measurement source: Creator FFmpeg still preview, including process startup and image decode.\nOutput {width} × {height}, samples every 200 ms of source time.\nEffects configured for the scene (preview has no scene renderer): {}.\n{samples}\nWallpaper Engine FPS, GPU time and VRAM counters unavailable.",
        if effects.is_empty() { "none".into() } else { effects.join(", ") }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_video(dir: &Path) -> Result<(PathBuf, Source)> {
        let path = dir.join("sample.mp4");
        let mut cmd = ffmpeg();
        cmd.args([
            "-y",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=320x180:r=60:d=1",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
            "-shortest",
        ])
        .arg(&path);
        ensure!(cmd.status()?.success(), "ffmpeg failed to create synthetic video");
        let source = probe(&path, &AtomicBool::new(false))?;
        Ok((path, source))
    }

    #[test]
    fn optimization_accept_only_particles_leaves_dimensions_and_others_unchanged() {
        let mut options = Encode {
            width: Some(2560),
            height: Some(1440),
            bitrate: Some(8000),
            end: Some(10.0),
            ..Default::default()
        };
        let undo = apply_optimization(
            &mut options,
            &project::performance::OptimizationAction::LowerParticles,
        );
        assert!(options.performance.reduce_particles);
        assert!(!options.performance.reduce_blur);
        assert_eq!(options.width, Some(2560));
        assert_eq!(options.height, Some(1440));
        assert_eq!(options.bitrate, Some(8000));
        assert_eq!(options.end, Some(10.0));

        undo_change(&mut options, undo);
        assert!(!options.performance.reduce_particles);
        assert_eq!(options.width, Some(2560));
        assert_eq!(options.height, Some(1440));
    }

    #[test]
    fn size_optimizer_blocks_oversized_mp4_and_keeps_flac_separate() -> Result<()> {
        // Oversized MP4 is blocked even if the rest of the kit is small.
        assert!(check_mp4_size(55_000_000, Some(50), None).is_err());
        assert!(check_mp4_size(MAX_TEXTURE + 1, None, None).is_err());

        // Small MP4 passes even if a large FLAC would exist alongside it.
        assert!(check_mp4_size(12_000_000, Some(50), None).is_ok());

        let mut source = Source::default();
        source.video.width = 2560;
        source.video.height = 1440;
        source.seconds = Some(600.0);
        source.audio.push(Stream {
            index: 1,
            codec_type: "audio".into(),
            codec_name: "aac".into(),
            ..Default::default()
        });
        let options = Encode {
            rate: Rate::Bitrate,
            bitrate: Some(12000),
            ..Default::default()
        };
        let flac_mb = estimate_flac_mb(&options, &source, true).context("expected FLAC estimate")?;
        assert!(flac_mb > 50.0, "large FLAC estimate should exceed 50 MB: {flac_mb}");
        // Large FLAC alone does NOT trigger the 50 MB MP4 rule when MP4 is 12 MB.
        assert!(check_mp4_size(12_000_000, Some(50), None).is_ok());

        let proposals = size_proposals(&options, &source, 50_000_000);
        assert!(proposals.target_bitrate_kbps.is_some());
        assert!(proposals.shorter_trim_end.is_some());
        assert_eq!(proposals.smaller_output, Some((1920, 1080)));

        // Double speed plays twice as much source in the same output time.
        let end = proposals.shorter_trim_end.unwrap();
        let fast = Encode { playback_speed: Some(2.0), audio: Audio::Mute, ..options.clone() };
        let normal = Encode { audio: Audio::Mute, ..options.clone() };
        let ends = [&normal, &fast]
            .map(|o| size_proposals(o, &source, 50_000_000).shorter_trim_end.unwrap());
        assert!(end < ends[0] && (ends[1] - 2.0 * ends[0]).abs() < 0.05, "{ends:?}");
        Ok(())
    }

    #[test]
    fn smaller_output_replaces_an_upscale_and_undoes_cleanly() -> Result<()> {
        let mut source = Source::default();
        source.video.width = 1920;
        source.video.height = 1080;
        source.seconds = Some(10.0);
        let mut options = Encode { codec: Codec::H264, upscale: Some(2.0), ..Default::default() };
        let (width, height) = size_proposals(&options, &source, 50_000_000).smaller_output.unwrap();
        let undo = apply_optimization(&mut options,
            &project::performance::OptimizationAction::SmallerOutput { width, height });
        options.validate(&source)?;
        assert_eq!(options.output_size(&source), (2560, 1440));
        undo_change(&mut options, undo);
        assert_eq!((options.upscale, options.width, options.height), (Some(2.0), None, None));
        Ok(())
    }

    #[test]
    fn target_size_accounts_for_duration_audio_and_stricter_limits() -> Result<()> {
        let mut source = Source::default();
        source.video.width = 320;
        source.video.height = 180;
        source.seconds = Some(120.0);
        source.audio.push(Stream { codec_name: "aac".into(), index: 1, ..Default::default() });
        let options = Encode { codec: Codec::H264, target_size_mb: Some(2147.0), ..Default::default() };
        let options: Encode = serde_json::from_str(&serde_json::to_string(&options)?)?;
        let (resolved, budget) = target_plan(&options, &source, options.target_size_mb.unwrap(), None)?;
        assert_eq!(budget, 2_147_000_000);
        assert_eq!(resolved.bitrate, Some(138_647));
        assert_eq!(resolved.peak, resolved.bitrate);
        assert!(options.estimate_mb(&source).unwrap() <= 2147.0);
        let oversize = check_target_size(budget + 10_000_000, budget, resolved.bitrate.unwrap()).unwrap_err();
        assert!(oversize.to_string().contains("124") && oversize.to_string().contains("kbps"));
        assert!(target_plan(&options, &source, 0.01, None).is_err());
        let (resolved, budget) = target_plan(&Encode { codec: Codec::Av1, ..options }, &source, 2147.0, Some(50_000_000))?;
        assert_eq!(budget, 50_000_000);
        assert_eq!(resolved.peak, None);
        assert_eq!(resolved.rate, Rate::Bitrate);
        Ok(())
    }

    #[test]
    fn benchmark_mode_runs_twice_with_source_and_never_invents_fps() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (video, source) = synthetic_video(dir.path())?;
        let options = Encode::default();
        let effects = vec!["Engine bloom (Medium)".to_string()];
        let cancel = AtomicBool::new(false);

        let first = benchmark(&video, &options, &source, &effects, &cancel)?;
        let second = benchmark(&video, &options, &source, &effects, &cancel)?;

        for report in [&first, &second] {
            assert!(report.contains("Measurement source: Creator FFmpeg still preview"));
            assert!(report.contains("Output 320 × 180"));
            assert!(report.contains("Wallpaper Engine FPS, GPU time and VRAM counters unavailable."));
            assert!(!report.contains("60 fps") && !report.contains("60.0 fps"));
        }
        Ok(())
    }
}
