use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crop {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

impl Crop {
    pub fn full((w, h): (u32, u32)) -> Self {
        Self {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        }
    }

    pub fn size(self) -> (u32, u32) {
        (
            self.right.saturating_sub(self.left),
            self.bottom.saturating_sub(self.top),
        )
    }

    pub fn clamped(self, (w, h): (u32, u32)) -> Self {
        let left = self.left.min(w - 2) & !1;
        let top = self.top.min(h - 2) & !1;
        Self {
            left,
            top,
            right: (self.right & !1).clamp(left + 2, w),
            bottom: (self.bottom & !1).clamp(top + 2, h),
        }
    }

    pub fn moved(self, dx: i32, dy: i32, (w, h): (u32, u32)) -> Self {
        let (cw, ch) = self.size();
        let left = self.left.saturating_add_signed(dx).min(w - cw) & !1;
        let top = self.top.saturating_add_signed(dy).min(h - ch) & !1;
        Self {
            left,
            top,
            right: left + cw,
            bottom: top + ch,
        }
    }

    pub fn locked(self, (rw, rh): (u32, u32), bounds: (u32, u32)) -> Self {
        let (w, h) = self.size();
        let max = bounds.0 / (2 * rw);
        let max = max.min(bounds.1 / (2 * rh));
        if max == 0 {
            return self;
        }
        let k = ((w as f64 / (2 * rw) as f64 + h as f64 / (2 * rh) as f64) / 2.0)
            .round()
            .clamp(1.0, f64::from(max)) as u32;
        let (cw, ch) = (2 * rw * k, 2 * rh * k);
        let left = self.left.min(bounds.0 - cw) & !1;
        let top = self.top.min(bounds.1 - ch) & !1;
        Self {
            left,
            top,
            right: left + cw,
            bottom: top + ch,
        }
    }

    pub fn frame(self, (rw, rh): (u32, u32), (w, h): (u32, u32)) -> Option<Self> {
        let k = (w / (2 * rw)).min(h / (2 * rh));
        if k == 0 {
            return None;
        }
        let (cw, ch) = (2 * rw * k, 2 * rh * k);
        let (sw, sh) = self.size();
        if sw > cw || sh > ch {
            return None;
        }
        let origin = |lo: u32, hi: u32, extent: u32, bound: u32| {
            let ideal = lo.saturating_sub((extent - (hi - lo)) / 2) & !1;
            ideal.clamp(hi.saturating_sub(extent), lo.min(bound - extent))
        };
        let left = origin(self.left, self.right, cw, w);
        let top = origin(self.top, self.bottom, ch, h);
        Some(Self {
            left,
            top,
            right: left + cw,
            bottom: top + ch,
        })
    }

    pub(super) fn filter(self) -> String {
        let (w, h) = self.size();
        format!("crop={w}:{h}:{}:{}", self.left, self.top)
    }
}

impl Encode {
    pub fn playback_rate(&self) -> f64 {
        self.playback_speed.unwrap_or(1.0)
    }

    pub fn retimed(&self) -> bool {
        self.playback_rate() != 1.0
    }

    pub(super) fn validate_framing(&self, source: &Source) -> Result<()> {
        ensure!(
            (0.25..=4.0).contains(&self.playback_rate()),
            "Playback speed must be from 0.25× to 4×."
        );
        ensure!(
            self.codec != Codec::Copy || (!self.retimed() && self.crop.is_none()),
            "Choose a video encoder to apply playback speed or crop."
        );
        let bounds = source.video.display_size();
        ensure!(
            self.crop.is_none_or(|crop| crop == crop.clamped(bounds)),
            "Crop edges must be even, ordered, and inside the oriented source."
        );
        Ok(())
    }

    pub(super) fn speed_filter(&self) -> Option<String> {
        self.retimed()
            .then(|| format!("settb=AVTB,setpts=PTS/{}", self.playback_rate()))
    }

    pub fn framing_preview(&self, source: &Source, time: f64) -> Result<ThumbnailPlan> {
        Encode {
            start: self.start,
            end: self.end,
            thumbnail: Some(time),
            ..Default::default()
        }
        .thumbnail_plan(source)
    }
}

pub(super) fn tempo(rate: f64) -> String {
    if rate < 0.5 {
        format!("atempo=0.5,atempo={}", rate * 2.0)
    } else if rate > 2.0 {
        format!("atempo=2,atempo={}", rate / 2.0)
    } else {
        format!("atempo={rate}")
    }
}

pub fn detect_bars(
    input: &Path,
    source: &Source,
    start: f64,
    end: f64,
    cancel: &AtomicBool,
) -> Result<Option<Crop>> {
    ensure!(
        start.is_finite() && end.is_finite() && start >= 0.0 && end > start,
        "Choose a valid trim range for bar detection."
    );
    let dir = tempfile::tempdir()?;
    let bounds = source.video.display_size();
    let w = bounds.0.min(320) as usize;
    let h = bounds.1.min(320) as usize;
    let mut samples = Vec::new();
    for i in 0..12 {
        let seek = start + (end - start) * (f64::from(i) + 0.25) / 12.0;
        let path = dir.path().join(format!("{i}.gray"));
        let mut cmd = ffmpeg();
        cmd.args([
            "-loglevel",
            "error",
            "-nostdin",
            "-ss",
            &seek.to_string(),
            "-i",
        ])
        .arg(input)
        .args([
            "-map",
            &format!("0:{}", source.video.index),
            "-an",
            "-frames:v",
            "1",
            "-vf",
            &format!("scale={w}:{h}:flags=area,format=gray"),
            "-threads:v",
            "1",
            "-f",
            "rawvideo",
        ])
        .arg(&path);
        run(cmd, cancel, Some(Duration::from_secs(30)), |_| {})?;
        let frame = fs::read(&path)?;
        if frame.len() == w * h
            && let Some(edges) = bar_edges(&frame, w, h)
        {
            samples.push(edges);
        }
    }
    check_cancel(cancel)?;
    if samples.len() < 3 {
        return Ok(None);
    }
    // Require agreement across usable samples, including scenes on either side of cuts.
    let margin = |edge: usize, source: u32, sampled: usize| {
        let min = samples.iter().map(|m| m[edge]).min().unwrap();
        let max = samples.iter().map(|m| m[edge]).max().unwrap();
        if min >= 2 && max - min <= 2 {
            (((min - 1) as u64 * u64::from(source) / sampled as u64) as u32) & !1
        } else {
            0
        }
    };
    let crop = Crop {
        left: margin(0, bounds.0, w),
        top: margin(1, bounds.1, h),
        right: bounds.0 - margin(2, bounds.0, w),
        bottom: bounds.1 - margin(3, bounds.1, h),
    };
    Ok((crop != Crop::full(bounds)).then_some(crop))
}

fn bar_edges(frame: &[u8], w: usize, h: usize) -> Option<[usize; 4]> {
    if frame.iter().filter(|&&pixel| pixel > 42).count() < frame.len() / 20 {
        return None;
    }
    let dark = |line: &mut dyn Iterator<Item = u8>, length: usize| {
        line.filter(|&pixel| pixel <= 18).count() * 100 >= 98 * length
    };
    let row = |y: usize| dark(&mut frame[y * w..(y + 1) * w].iter().copied(), w);
    let col = |x: usize| dark(&mut (0..h).map(|y| frame[y * w + x]), h);
    let cap = |n, axis| if n < axis / 3 { n } else { 0 };
    Some([
        cap((0..w).take_while(|&x| col(x)).count(), w),
        cap((0..h).take_while(|&y| row(y)).count(), h),
        cap((0..w).rev().take_while(|&x| col(x)).count(), w),
        cap((0..h).rev().take_while(|&y| row(y)).count(), h),
    ])
}
#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(args: &[&str], output: &Path) -> Result<()> {
        let mut cmd = ffmpeg();
        cmd.args(["-v", "error", "-nostdin", "-n"])
            .args(args)
            .arg(output);
        run(cmd, &AtomicBool::new(false), None, |_| {})?;
        Ok(())
    }

    #[test]
    fn playback_speed_keeps_vfr_and_selected_audio_in_sync() -> Result<()> {
        let scratch = tempfile::tempdir()?;
        let original = scratch.path().join("vfr.mp4");
        fixture(
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=160x90:r=30:d=12",
                "-f",
                "lavfi",
                "-i",
                "sine=f=110:r=48000:d=12",
                "-f",
                "lavfi",
                "-i",
                r"aevalsrc=if(between(t\,4\,8)\,0.5*sin(2*PI*440*t)\,0):s=48000:d=12",
                "-map",
                "0:v",
                "-map",
                "1:a",
                "-map",
                "2:a",
                "-vf",
                r"select=not(eq(mod(n\,4)\,1))",
                "-fps_mode",
                "vfr",
                "-c:v",
                "libx264",
                "-c:a",
                "alac",
            ],
            &original,
        )?;
        let bytes = fs::read(&original)?;
        let cancel = AtomicBool::new(false);
        let source = probe(&original, &cancel)?;
        let mut options = Encode {
            playback_speed: Some(2.0),
            audio_index: Some(source.audio[1].index),
            ..Default::default()
        };
        let output = scratch.path().join("fast.mp4");
        encode(
            &original,
            &output,
            &source,
            &options,
            &cancel,
            &mut |_, _| {},
        )?;
        let fast = probe(&output, &cancel)?;
        assert!(
            (fast.video.seconds().unwrap() - 6.0).abs() < 0.045,
            "{:?}",
            fast.video
        );
        assert_eq!(fast.audio.len(), 1);
        assert!((fast.audio[0].seconds().unwrap() - 6.0).abs() < 0.045);
        assert_eq!(fast.video.nb_frames, source.video.nb_frames);
        // Keep the cadence variations after timestamp scaling.
        let mut probe_frames = ffmpeg_tool("WALLPAPER_CREATOR_FFPROBE", "ffprobe");
        probe_frames
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "frame=best_effort_timestamp_time",
                "-of",
                "csv=p=0",
            ])
            .arg(&output);
        let pts = run(probe_frames, &cancel, None, |_| {})?
            .lines()
            .filter_map(|line| line.trim_end_matches(',').parse::<f64>().ok())
            .collect::<Vec<_>>();
        let mut steps = pts
            .windows(2)
            .map(|p| ((p[1] - p[0]) * 1000.0).round() as u32)
            .collect::<Vec<_>>();
        steps.sort_unstable();
        steps.dedup();
        assert!(
            steps.iter().any(|&x| (16..=17).contains(&x))
                && steps.iter().any(|&x| (33..=34).contains(&x)),
            "{steps:?}"
        );

        let pcm = scratch.path().join("audio.f32");
        fixture(
            &[
                "-i",
                output.to_str().unwrap(),
                "-vn",
                "-c:a",
                "pcm_f32le",
                "-f",
                "f32le",
            ],
            &pcm,
        )?;
        let samples = fs::read(pcm)?
            .chunks_exact(4)
            .map(|s| f32::from_le_bytes(s.try_into().unwrap()))
            .collect::<Vec<_>>();
        let window = |a: usize, b: usize| &samples[a * 480..b * 480];
        let quiet = |s: &[f32]| s.iter().all(|v| v.abs() < 0.03);
        assert!(quiet(window(20, 190)) && quiet(window(410, 580)));
        assert!(!quiet(window(202, 205)) && !quiet(window(395, 398)));
        let crossings = window(250, 350)
            .windows(2)
            .filter(|p| p[0] <= 0.0 && p[1] > 0.0)
            .count();
        assert!((435..=445).contains(&crossings), "{crossings}");

        options.audio = Audio::Mute;
        options.start = Some(2.0);
        options.end = Some(6.0);
        options.playback_speed = Some(4.0);
        options.thumbnail_mode = ThumbnailMode::Gif;
        options.gif_duration = Some(1.0);
        let plan = options.thumbnail_plan(&source)?;
        let preview = tempfile::tempdir()?;
        plan.render(&original, preview.path(), &cancel)?;
        let gif = probe(&preview.path().join(plan.filename()), &cancel)?;
        assert!((gif.seconds.unwrap() - 1.0).abs() < 0.05);
        let output = scratch.path().join("muted.mp4");
        encode(
            &original,
            &output,
            &source,
            &options,
            &cancel,
            &mut |_, _| {},
        )?;
        let muted = probe(&output, &cancel)?;
        assert!(muted.audio.is_empty());
        assert!((muted.video.seconds().unwrap() - 1.0).abs() < 0.045);

        options.looping.mode = looping::LoopMode::Reverse;
        options.playback_speed = Some(0.25);
        options.audio = Audio::Auto;
        options.fps = Some(15.0);
        let output = scratch.path().join("slow-loop.mp4");
        encode(
            &original,
            &output,
            &source,
            &options,
            &cancel,
            &mut |_, _| {},
        )?;
        let slow = probe(&output, &cancel)?;
        assert!((slow.video.seconds().unwrap() - 16.0).abs() < 0.01);
        assert!((slow.audio[0].seconds().unwrap() - 16.0).abs() < 0.05);
        let low_fps = scratch.path().join("low.mp4");
        fixture(
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=160x90:r=5:d=2",
                "-c:v",
                "libx264",
            ],
            &low_fps,
        )?;
        let low_source = probe(&low_fps, &cancel)?;
        for rate in [0.25, 4.0] {
            let output = scratch.path().join(format!("low-{rate}.mp4"));
            let options = Encode {
                playback_speed: Some(rate),
                ..Default::default()
            };
            encode(
                &low_fps,
                &output,
                &low_source,
                &options,
                &cancel,
                &mut |_, _| {},
            )?;
            let result = probe(&output, &cancel)?;
            assert!((result.video.seconds().unwrap() - 2.0 / rate).abs() < 0.001);
        }
        assert_eq!(bytes, fs::read(&original)?);
        Ok(())
    }

    #[test]
    fn oriented_crop_smart_framing_preview_and_export() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let raw = dir.path().join("portrait.mp4");
        fixture(
            &[
                "-f",
                "lavfi",
                "-i",
                "color=blue:s=90x160:r=24:d=2",
                "-vf",
                "drawbox=x=0:y=110:w=90:h=50:color=red:t=fill",
                "-c:v",
                "libx264",
            ],
            &raw,
        )?;
        let original = dir.path().join("rotated.mp4");
        fixture(
            &[
                "-display_rotation",
                "90",
                "-i",
                raw.to_str().unwrap(),
                "-c",
                "copy",
            ],
            &original,
        )?;
        let cancel = AtomicBool::new(false);
        let source = probe(&original, &cancel)?;
        let bounds = source.video.display_size();
        assert_eq!(bounds, (160, 90));
        let subject = Crop {
            left: 130,
            top: 20,
            right: 154,
            bottom: 60,
        };
        let crop = subject.frame((9, 16), bounds).unwrap();
        assert_eq!(crop.size(), (36, 64));
        assert!(crop.left <= subject.left && crop.right >= subject.right);
        assert!(Crop::full(bounds).frame((9, 16), bounds).is_none());
        let loose = Crop {
            left: 125,
            top: 15,
            right: 999,
            bottom: 999,
        };
        assert_eq!(
            loose.clamped(bounds),
            Crop {
                left: 124,
                top: 14,
                right: 160,
                bottom: 90
            }
        );
        let options = Encode {
            crop: Some(crop),
            framing_subject: Some(subject),
            ..Default::default()
        };
        let encoded = dir.path().join("crop.mp4");
        encode(
            &original,
            &encoded,
            &source,
            &options,
            &cancel,
            &mut |_, _| {},
        )?;
        let exported = probe(&encoded, &cancel)?;
        assert_eq!(exported.video.display_size(), crop.size());
        assert_eq!(exported.video.rotation(), 0);

        let read_preview = |video: &Path, plan: ThumbnailPlan| -> Result<image::RgbImage> {
            let path = tempfile::tempdir()?;
            plan.render(video, path.path(), &cancel)?;
            Ok(image::open(path.path().join(plan.filename()))?.into_rgb8())
        };
        let preview = read_preview(&original, options.thumbnail_plan(&source)?)?;
        let export = read_preview(&encoded, Encode::default().thumbnail_plan(&exported)?)?;
        assert_eq!(preview.dimensions(), export.dimensions());
        let center = export.get_pixel(export.width() / 2, export.height() / 2).0;
        assert!(center[0] > 180 && center[2] < 60, "{center:?}");
        assert!(
            preview
                .as_raw()
                .iter()
                .zip(export.as_raw())
                .all(|(a, b)| a.abs_diff(*b) <= 8)
        );
        let kit =
            Kit::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1"))?;
        let destination = tempfile::tempdir()?;
        let built = build(
            &original,
            destination.path(),
            &kit,
            true,
            &options,
            &Values::new(),
            &cancel,
            |_, _| {},
        )?;
        let project_folder = built.path.parent().unwrap();
        let texture = fs::read(project_folder.join("materials/wallpaper_video.tex"))?;
        assert!(texture.len() > 100);
        let packed_mp4 = dir.path().join("packed.mp4");
        fs::write(&packed_mp4, &texture[91..])?;
        assert_eq!(
            probe(&packed_mp4, &cancel)?.video.display_size(),
            crop.size()
        );
        let thumbnail = image::open(built.preview)?.into_rgb8();
        assert_eq!(thumbnail.dimensions(), (288, 512));
        assert!(thumbnail.get_pixel(144, 256).0[0] > 180);

        let padded = Encode {
            width: Some(54),
            height: Some(96),
            fit: Fit::Pad,
            ..Default::default()
        };
        let padded_frame = read_preview(&original, padded.thumbnail_plan(&source)?)?;
        assert_eq!(padded_frame.dimensions(), (288, 512));
        assert!(padded_frame.get_pixel(266, 256).0[0] > 170);
        assert!(
            padded_frame
                .get_pixel(266, 2)
                .0
                .iter()
                .all(|&pixel| pixel < 15)
        );

        let aborted = tempfile::tempdir()?;
        let error = build(
            &original,
            aborted.path(),
            &kit,
            true,
            &options,
            &Values::new(),
            &cancel,
            |stage, _| {
                if stage.starts_with("Encoding ") {
                    cancel.store(true, Ordering::Relaxed);
                }
            },
        )
        .err()
        .context("Expected cancellation")?;
        assert!(error.to_string().contains("Canceled"));
        assert_eq!(fs::read_dir(aborted.path())?.count(), 0);
        let invalid = Encode {
            crop: Some(loose),
            ..Encode::default()
        };
        assert!(invalid.validate(&source).is_err());
        Ok(())
    }

    #[test]
    fn bars_agree_across_cuts_and_ignore_fade_to_black() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let input = dir.path().join("bars.mp4");
        fixture(
            &[
                "-f",
                "lavfi",
                "-i",
                "color=yellow:s=160x64:r=12:d=2",
                "-f",
                "lavfi",
                "-i",
                "color=0x5050a0:s=160x64:r=12:d=2",
                "-filter_complex",
                "[0:v][1:v]concat=n=2:v=1:a=0,fade=t=out:st=2.7:d=1,pad=160:96:0:16",
                "-c:v",
                "libx264",
            ],
            &input,
        )?;
        let cancel = AtomicBool::new(false);
        let source = probe(&input, &cancel)?;
        let crop = detect_bars(&input, &source, 0.0, 4.0, &cancel)?.context("No detected bars")?;
        assert_eq!((crop.left, crop.right), (0, 160));
        assert!(
            (14..=16).contains(&crop.top) && (80..=82).contains(&crop.bottom),
            "{crop:?}"
        );
        let mixed = dir.path().join("mixed.mp4");
        fixture(
            &[
                "-i",
                input.to_str().unwrap(),
                "-f",
                "lavfi",
                "-i",
                "color=white:s=160x96:r=12:d=2",
                "-filter_complex",
                "[0:v][1:v]concat=n=2:v=1:a=0",
                "-c:v",
                "libx264",
            ],
            &mixed,
        )?;
        let source = probe(&mixed, &cancel)?;
        assert!(detect_bars(&mixed, &source, 0.0, 6.0, &cancel)?.is_none());
        cancel.store(true, Ordering::Relaxed);
        assert!(detect_bars(&mixed, &source, 0.0, 6.0, &cancel).is_err());
        Ok(())
    }
}
