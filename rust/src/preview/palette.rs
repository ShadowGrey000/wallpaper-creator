use crate::media::{self, Encode, Source, ThumbnailMode};
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use std::{
    collections::BTreeMap,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub type Rgb = [u8; 3];

#[derive(Debug)]
pub struct Sample {
    pub frames: Vec<RgbImage>,
    pub groups: [(Rgb, f32); 5],
    pub size: [f32; 2],
}

pub fn sample(
    path: &Path,
    options: &Encode,
    source: Option<Source>,
    frame: Option<f64>,
    cancel: &AtomicBool,
) -> Result<Sample> {
    let check = || -> Result<()> {
        ensure!(!cancel.load(Ordering::Relaxed), "Sampling cancelled.");
        Ok(())
    };
    check()?;
    ensure!(path.is_file(), "The source video is missing.");
    let source = match source {
        Some(source) => source,
        None => media::probe(path, cancel)?,
    };
    let length = options
        .clip_length(&source)
        .context("The video duration is unknown.")?;
    ensure!(
        length.is_finite() && length > 0.0,
        "The video trim is empty or invalid."
    );
    ensure!(
        options.codec == media::Codec::Copy
            || options.start.unwrap_or_default().is_finite()
                && options.start.unwrap_or_default() >= 0.0
                && options.end.is_none_or(f64::is_finite),
        "The trim is invalid."
    );
    let timestamps = if let Some(time) = frame {
        ensure!(
            time.is_finite() && (0.0..=length + 0.000001).contains(&time),
            "Frame time must fall inside the trim (0–{length:.3} s)."
        );
        vec![time]
    } else {
        let count = (length * source.video.fps().unwrap_or(30.0))
            .ceil()
            .clamp(1.0, 12.0) as usize;
        (0..count)
            .map(|i| length * (i as f64 + 0.5) / count as f64)
            .collect()
    };
    let dir = tempfile::tempdir()?;
    let mut frames = Vec::new();
    let mut settings = options.clone();
    settings.thumbnail_mode = ThumbnailMode::Frame;
    for time in timestamps {
        check()?;
        settings.thumbnail = Some(time);
        let plan = settings.thumbnail_plan(&source)?;
        let file = dir.path().join(plan.filename());
        plan.render_at_size(path, dir.path(), cancel, 192)?;
        frames.push(image::open(&file)?.into_rgb8());
        std::fs::remove_file(file)?;
    }
    check()?;
    let groups = cluster(&frames);
    check()?;
    let (width, height) = options.output_size(&source);
    Ok(Sample {
        frames,
        groups,
        size: [width as f32, height as f32],
    })
}

// Detect paired near-black borders without excluding an entirely dark frame.
// Keep the original bounds when assessing text contrast.
fn visible(frame: &RgbImage) -> [u32; 4] {
    let (w, h) = frame.dimensions();
    let edge = |vertical: bool| {
        let (axis, span) = if vertical { (h, w) } else { (w, h) };
        let dark = |line| {
            (0..span)
                .filter(|&p| {
                    let rgb = if vertical {
                        frame.get_pixel(p, line)
                    } else {
                        frame.get_pixel(line, p)
                    };
                    *rgb.0.iter().max().unwrap() < 24
                })
                .count()
                * 100
                >= span as usize * 97
        };
        let count = |reverse: bool| {
            (0..axis / 3)
                .take_while(|&i| dark(if reverse { axis - 1 - i } else { i }))
                .count() as u32
        };
        let (first, last) = (count(false), count(true));
        if first > 0 && last > 0 && first.abs_diff(last) <= 3 && !dark(axis / 2) {
            first.min(last)
        } else {
            0
        }
    };
    let (x, y) = (edge(false), edge(true));
    [x, y, w - x, h - y]
}

fn distance(a: Rgb, b: Rgb) -> u32 {
    (0..3).map(|i| u32::from(a[i].abs_diff(b[i])).pow(2)).sum()
}

fn cluster(frames: &[RgbImage]) -> [(Rgb, f32); 5] {
    let mut histogram = BTreeMap::<[u8; 3], (f64, [f64; 3])>::new();
    for frame in frames {
        let [left, top, right, bottom] = visible(frame);
        let weight = 1.0 / f64::from((right - left) * (bottom - top));
        for y in top..bottom {
            for x in left..right {
                let rgb = frame.get_pixel(x, y).0;
                let (count, sum) = histogram.entry(rgb.map(|c| c / 16)).or_default();
                *count += weight;
                for i in 0..3 {
                    sum[i] += f64::from(rgb[i]) * weight;
                }
            }
        }
    }
    let bins: Vec<_> = histogram
        .into_values()
        .map(|(weight, sum)| (sum.map(|v| (v / weight).round() as u8), weight))
        .collect();
    let dominant = bins.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap().0;
    let mut centers = [dominant; 5];
    for i in 1..5 {
        let score = |(rgb, weight): &(Rgb, f64)| {
            f64::from(
                centers[..i]
                    .iter()
                    .map(|&c| distance(c, *rgb))
                    .min()
                    .unwrap(),
            ) * weight
        };
        centers[i] = bins
            .iter()
            .max_by(|a, b| score(a).total_cmp(&score(b)))
            .unwrap()
            .0;
    }
    let mut groups = [(dominant, 0.0); 5];
    for _ in 0..12 {
        let mut totals = [0.0; 5];
        let mut sums = [[0.0; 3]; 5];
        for &(rgb, weight) in &bins {
            let i = (0..5).min_by_key(|&i| distance(rgb, centers[i])).unwrap();
            totals[i] += weight;
            for (sum, channel) in sums[i].iter_mut().zip(rgb) {
                *sum += f64::from(channel) * weight;
            }
        }
        let mut next = centers;
        for i in 0..5 {
            if totals[i] > 0.0 {
                next[i] = sums[i].map(|v| (v / totals[i]).round() as u8);
            }
            groups[i] = (next[i], (totals[i] / frames.len() as f64) as f32);
        }
        if next == centers {
            break;
        }
        centers = next;
    }
    groups.sort_by(|a, b| b.1.total_cmp(&a.1));
    groups
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::{path::PathBuf, time::Duration};

    pub fn clip(dir: &Path, alternating: bool) -> Result<PathBuf> {
        let path = dir.join(if alternating {
            "contrast.mkv"
        } else {
            "scenes.mkv"
        });
        let (first, second, rate) = if alternating {
            ("black", "white", 2)
        } else {
            ("blue", "red", 12)
        };
        let filter = if alternating {
            "drawbox=x=0:y=0:w=iw:h=ih:color=white:t=fill:enable='mod(n,2)'".to_owned()
        } else {
            format!(
                "drawbox=x=0:y=0:w=iw:h=ih:color={second}:t=fill:enable='between(t,2,2.50)',pad=iw:ih+24:0:12:black"
            )
        };
        let mut cmd = media::command(
            std::env::var_os("WALLPAPER_CREATOR_FFMPEG").unwrap_or_else(|| "ffmpeg".into()),
        );
        cmd.args([
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            &format!("color={first}:s=144x80:r={rate}:d=6"),
            "-vf",
            &filter,
            "-c:v",
            "ffv1",
        ])
        .arg(&path);
        media::run(
            cmd,
            &AtomicBool::new(false),
            Some(Duration::from_secs(30)),
            |_| {},
        )?;
        Ok(path)
    }

    #[test]
    fn whole_trim_and_current_frame_have_different_dominant_colors() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = clip(dir.path(), false)?;
        let cancel = AtomicBool::new(false);
        let options = Encode {
            start: Some(1.0),
            end: Some(5.5),
            ..Default::default()
        };
        let whole = sample(&path, &options, None, None, &cancel)?;
        assert_eq!(whole.frames.len(), 12);
        let (blue, coverage) = whole.groups[0];
        assert!(
            blue[2] > 220 && blue[0] < 30 && coverage > 0.75,
            "{:?}",
            whole.groups
        );
        let selected = sample(&path, &options, None, Some(1.1), &cancel)?;
        assert_eq!(selected.frames.len(), 1);
        let (red, coverage) = selected.groups[0];
        assert!(
            red[0] > 220 && red[2] < 30 && coverage > 0.95,
            "{:?}",
            selected.groups
        );
        assert!(sample(&path, &options, None, Some(5.0), &cancel).is_err());
        Ok(())
    }

    #[test]
    fn sampling_rejects_bad_inputs() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let missing = dir.path().join("missing.mp4");
        let cancel = AtomicBool::new(false);
        assert!(
            sample(&missing, &Encode::default(), None, None, &cancel)
                .unwrap_err()
                .to_string()
                .contains("missing")
        );
        std::fs::write(&missing, "invalid video")?;
        assert!(sample(&missing, &Encode::default(), None, None, &cancel).is_err());
        assert!(
            sample(
                &missing,
                &Encode::default(),
                None,
                None,
                &AtomicBool::new(true)
            )
            .unwrap_err()
            .to_string()
            .contains("cancelled")
        );
        Ok(())
    }
}
