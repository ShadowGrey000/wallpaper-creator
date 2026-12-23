use super::*;

pub const PREVIEW_FPS: u32 = 12;
const PREVIEW_SIZE: u32 = 512;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub start: f64,
    pub length: f64,
    pub quality: [u32; 2],
}

pub struct Measurement {
    pub bytes: u64,
    pub encode_time: Duration,
    pub projected_bytes: f64,
}

pub struct Results {
    pub sample: Sample,
    pub measurements: [Measurement; 2],
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

pub fn duration(options: &Encode, source: &Source) -> Result<f64> {
    performance::output_duration(options, source)?
        .filter(|d| d.is_finite() && *d > 0.0)
        .context("Compression comparison requires a known output duration.")
}

pub fn compare(
    input: &Path,
    source: &Source,
    options: &Encode,
    sample: Sample,
    cancel: &AtomicBool,
    mut report: impl FnMut(&str, f32),
) -> Result<Results> {
    let duration = duration(options, source)?;
    ensure!(
        options.codec != Codec::Copy,
        "Choose an encoder to compare compression."
    );
    ensure!(
        sample.start.is_finite()
            && sample.start >= 0.0
            && (0.25..=3.0).contains(&sample.length)
            && sample.start + sample.length <= duration + 1e-8,
        "Choose a sample of 0.25–3 seconds inside the output timeline."
    );
    ensure!(
        sample.quality[0] != sample.quality[1],
        "Select two different quality values."
    );
    let mut settings = options.clone();
    settings.target_size_mb = None;
    settings.rate = Rate::Quality;
    settings.peak = None;
    settings.buffer = None;
    settings.bitrate = None;
    settings.thumbnail_mode = ThumbnailMode::Frame;
    settings.thumbnail = None;
    settings.thumbnail_image = None;
    if settings.audio == Audio::Copy {
        // Output seeking needs decoded audio for the same precise cut on both samples.
        settings.audio = Audio::Auto;
    }
    let mut encoder = ffmpeg();
    settings.append_encoder(&mut encoder);
    let encoder = encoder.get_args().nth(1).unwrap().to_string_lossy();
    ensure!(
        performance::listed("-encoders", cancel)?.contains(encoder.as_ref()),
        "FFmpeg encoder {encoder} is missing. Choose another encoder."
    );
    let work = tempfile::Builder::new()
        .prefix("creator-compression-")
        .tempdir()?;
    let paths = ["a.mp4", "b.mp4"].map(|name| work.path().join(name));
    let mut measure = |index: usize| -> Result<Measurement> {
        settings.quality = Some(sample.quality[index]);
        let label = if index == 0 {
            "Encoding sample A"
        } else {
            "Encoding sample B"
        };
        report(label, index as f32 * 0.4);
        let encode_time = encode_range(
            input,
            &paths[index],
            source,
            &settings,
            None,
            Some((sample.start, sample.length)),
            cancel,
            &mut |_, progress| report(label, index as f32 * 0.4 + progress * 0.4),
        )
        .with_context(|| label.to_owned())?;
        let bytes = paths[index].metadata()?.len();
        let ready = probe(&paths[index], cancel)?;
        let seconds = ready
            .seconds
            .filter(|d| *d > 0.0)
            .context("The encoded sample has no duration.")?;
        Ok(Measurement {
            bytes,
            encode_time,
            projected_bytes: bytes as f64 * duration / seconds,
        })
    };
    let measurements = [measure(0)?, measure(1)?];
    report("Preparing synchronized playback", 0.85);
    let (w, h) = settings.output_size(source);
    let factor = (PREVIEW_SIZE as f64 / f64::from(w.max(h))).min(1.0);
    let width = (f64::from(w) * factor).round().max(2.0) as u32;
    let height = (f64::from(h) * factor).round().max(2.0) as u32;
    let filters = format!(
        "[0:v]setpts=PTS-STARTPTS,fps={PREVIEW_FPS},scale={width}:{height},setsar=1,format=rgb24[a];\
         [1:v]setpts=PTS-STARTPTS,fps={PREVIEW_FPS},scale={width}:{height},setsar=1,format=rgb24[b];\
         [a][b]hstack=shortest=1[out]"
    );
    let frames = work.path().join("paired.rgb");
    let mut cmd = ffmpeg();
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-n",
        "-filter_complex_threads",
        "1",
    ]);
    for path in &paths {
        cmd.arg("-i").arg(path);
    }
    cmd.args([
        "-filter_complex",
        &filters,
        "-map",
        "[out]",
        "-an",
        "-threads:v",
        "1",
        "-pix_fmt",
        "rgb24",
        "-f",
        "rawvideo",
        "-t",
        &sample.length.to_string(),
    ])
    .arg(&frames);
    run(cmd, cancel, Some(Duration::from_secs(60)), |_| {})?;
    let pixels = fs::read(frames)?;
    let stride = (width * height * 2 * 3) as usize;
    ensure!(
        !pixels.is_empty() && pixels.len().is_multiple_of(stride),
        "The samples have no matching preview frames."
    );
    check_cancel(cancel)?;
    Ok(Results {
        sample,
        measurements,
        pixels,
        width,
        height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_static_and_motion_ranges_leave_source_and_destination_intact() -> Result<()> {
        let work = tempfile::tempdir()?;
        let input = work.path().join("input.mp4");
        let final_file = work.path().join("wallpaper_video.mp4");
        fs::write(&final_file, b"existing output")?;
        let cancel = AtomicBool::new(false);
        let mut cmd = ffmpeg();
        cmd.args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=green:s=320x180:r=30:d=3",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=320x180:r=30:d=3",
            "-filter_complex",
            "[0:v][1:v]concat=n=2:v=1:a=0[v]",
            "-map",
            "[v]",
            "-c:v",
            "libx264",
        ])
        .arg(&input);
        run(cmd, &cancel, None, |_| {})?;
        let original = fs::read(&input)?;
        let source = probe(&input, &cancel)?;
        let options = Encode {
            codec: Codec::H264,
            start: Some(0.25),
            end: Some(5.75),
            ..Default::default()
        };
        let sample = Sample {
            start: 0.25,
            length: 1.5,
            quality: [19, 34],
        };
        let still = compare(&input, &source, &options, sample, &cancel, |_, _| {})?;
        let moving = compare(
            &input,
            &source,
            &options,
            Sample {
                start: 3.25,
                ..sample
            },
            &cancel,
            |_, _| {},
        )?;
        let mean_distance = |result: &Results| {
            let row = result.width as usize * 3;
            result
                .pixels
                .chunks_exact(row * 2)
                .flat_map(|line| line[..row].iter().zip(&line[row..]))
                .map(|(a, b)| u64::from(a.abs_diff(*b)))
                .sum::<u64>() as f64
                / (result.pixels.len() / 2) as f64
        };
        assert_eq!(still.pixels.len(), moving.pixels.len());
        assert!(mean_distance(&still) < 3.0 && mean_distance(&moving) < 12.0);
        assert!(
            still
                .pixels
                .chunks_exact(3)
                .all(|p| p[1] > 100 && p[0] < 12 && p[2] < 12)
        );
        assert!(
            moving
                .pixels
                .chunks_exact(3)
                .any(|p| p[0] > 100 && p[1] < 40)
        );
        for index in 0..2 {
            assert!(moving.measurements[index].bytes > still.measurements[index].bytes * 2);
            assert!(
                moving.measurements[index].projected_bytes
                    > moving.measurements[index].bytes as f64
            );
        }
        assert!(moving.measurements[0].bytes > moving.measurements[1].bytes);
        let result = compare(&input, &source, &options, sample, &cancel, |status, _| {
            if status == "Preparing synchronized playback" {
                cancel.store(true, Ordering::Relaxed);
            }
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&input)?, original);
        assert_eq!(fs::read(&final_file)?, b"existing output");
        Ok(())
    }
}
