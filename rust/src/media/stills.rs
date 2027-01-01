//! Turns a picture into a short seamless video, so it builds like any clip and
//! every effect, widget and mouse control works on top of it.
use super::*;
use sha2::{Digest, Sha256};

pub const EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "webp", "bmp", "gif"];
const LONGEST_SIDE: u32 = 3840;
const KEEP: Duration = Duration::from_secs(60 * 24 * 3600);

options!(Motion { Zoom => "Slow zoom", Drift => "Gentle drift", Both => "Zoom and drift", Still => "Still" });

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub motion: Motion,
    /// How much of the picture the motion uses, in percent.
    pub strength: u32,
    /// Length of one loop.
    pub seconds: u32,
}

impl Default for Options {
    fn default() -> Self {
        Self { motion: Motion::Zoom, strength: 8, seconds: 20 }
    }
}

/// Returns a clip for a picture, and a video unchanged.
pub fn clip(
    source: &Path,
    options: &Options,
    cancel: &AtomicBool,
    report: impl FnMut(&str, f32),
) -> Result<PathBuf> {
    if !is_picture(source) {
        return Ok(source.to_owned());
    }
    let cache = crate::support::data_folder()
        .context("Windows has no local app folder.")?
        .join("pictures");
    to_video(source, options, &cache, cancel, report)
}

pub fn is_picture(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        EXTENSIONS
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

fn animated(path: &Path) -> bool {
    use image::AnimationDecoder;
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("gif"))
        && File::open(path)
            .ok()
            .and_then(|file| image::codecs::gif::GifDecoder::new(BufReader::new(file)).ok())
            .is_some_and(|gif| gif.into_frames().take(2).filter_map(Result::ok).count() == 2)
}

impl Options {
    fn frames(&self) -> u32 {
        if self.motion == Motion::Still { 120 } else { self.seconds.clamp(4, 60) * 30 }
    }

    /// The part of the picture that frame `on` shows. Every term is periodic, so
    /// the last frame leads back into the first.
    fn motion_filter(&self) -> Option<String> {
        let amount = f64::from(self.strength.clamp(1, 30)) / 100.0;
        let turn = format!("2*PI*on/{}", self.frames());
        let breathing = format!("(1-cos({turn}))/2");
        // A drift needs room at the edges, so it is always zoomed in a little.
        let (zoom, x, y) = match self.motion {
            Motion::Still => return None,
            Motion::Zoom => (format!("(1+{amount}*{breathing})"), "0".into(), "0".into()),
            Motion::Drift => (
                format!("{}", 1.0 + amount),
                format!("sin({turn})"),
                format!("sin(2*({turn}))/2"),
            ),
            Motion::Both => (
                format!("(1+{amount}*(0.4+0.6*{breathing}))"),
                format!("sin({turn})"),
                format!("(1-cos({turn}))/2-0.5"),
            ),
        };
        let corner = |right: i32, down: i32| {
            (
                format!("W/2+(W/2)/{zoom}*{right}+(W/2)*(1-1/{zoom})*({x})"),
                format!("H/2+(H/2)/{zoom}*{down}+(H/2)*(1-1/{zoom})*({y})"),
            )
        };
        let points: Vec<_> = [corner(-1, -1), corner(1, -1), corner(-1, 1), corner(1, 1)]
            .into_iter()
            .enumerate()
            .map(|(index, (x, y))| format!("x{index}='{x}':y{index}='{y}'"))
            .collect();
        Some(format!(
            "perspective={}:interpolation=cubic:sense=source:eval=frame",
            points.join(":")
        ))
    }
}

/// Removes old conversions. They can always be made again from the picture.
fn prune(cache: &Path) {
    for entry in fs::read_dir(cache).into_iter().flatten().flatten() {
        if entry
            .metadata()
            .and_then(|data| data.modified())
            .is_ok_and(|time| time.elapsed().is_ok_and(|age| age > KEEP))
        {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// Returns a video made from the picture, from the cache when it is unchanged.
pub fn to_video(
    picture: &Path,
    options: &Options,
    cache: &Path,
    cancel: &AtomicBool,
    mut report: impl FnMut(&str, f32),
) -> Result<PathBuf> {
    let data = fs::read(picture).with_context(|| format!("Reading {}", picture.display()))?;
    let mut hash = Sha256::new();
    hash.update(&data);
    hash.update(serde_json::to_vec(options)?);
    let key = format!("{:x}", hash.finalize());
    let name = picture.file_stem().unwrap_or_default().to_string_lossy();
    prune(cache);
    let folder = cache.join(&key[..24]);
    let target = folder.join(format!("{name}.mp4"));
    if target.is_file() {
        return Ok(target);
    }
    fs::create_dir_all(&folder)?;
    let fit = format!(
        "scale=w='min({LONGEST_SIDE},iw)':h='min({LONGEST_SIDE},ih)':force_original_aspect_ratio=decrease:force_divisible_by=2:flags=lanczos"
    );
    // Transparent areas become black instead of whatever color hides under them.
    let flatten = "format=gbrap,premultiply=inplace=1,format=gbrp";
    let finish = "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p";
    let moving = animated(picture);
    let frames = options.frames();
    let filter = if moving {
        format!("{flatten},{fit},fps=30,{finish}")
    } else {
        let motion = options
            .motion_filter()
            .map_or(String::new(), |motion| format!("format=yuv444p,{motion},"));
        format!("{flatten},{fit},loop=loop={frames}:size=1,setpts=N/30/TB,{motion}{finish}")
    };
    let part = tempfile::Builder::new()
        .prefix(".picture-")
        .suffix(".mp4")
        .tempfile_in(&folder)?
        .into_temp_path();
    let mut command = ffmpeg();
    command.args(["-v", "error", "-nostdin", "-y", "-i"]).arg(picture);
    command.args(["-vf", &filter, "-an", "-r", "30"]);
    if !moving {
        command.args(["-frames:v", &frames.to_string()]);
    }
    command
        .args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "12"])
        .args(["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"])
        .args(["-movflags", "+faststart", "-progress", "pipe:1"])
        .arg(&part);
    report("Turning the picture into a video", 0.0);
    run(command, cancel, None, |line| {
        if let Some(frame) = line.strip_prefix("frame=").and_then(|n| n.trim().parse::<u32>().ok())
            && !moving
        {
            report("Turning the picture into a video", frame as f32 / frames as f32);
        }
    })
    .context("The picture could not be read")?;
    part.persist(&target)?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_become_seamless_videos_and_are_reused() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let picture = folder.path().join("My photo.png");
        // An odd size with a transparent corner.
        image::RgbaImage::from_fn(321, 181, |x, y| {
            image::Rgba([x as u8, y as u8, 120, if x < 40 { 0 } else { 255 }])
        })
        .save(&picture)?;
        let cache = folder.path().join("cache");
        let cancel = AtomicBool::new(false);
        for motion in Motion::ITEMS {
            let options = Options { motion: *motion, strength: 12, seconds: 4 };
            let video = to_video(&picture, &options, &cache, &cancel, |_, _| {})?;
            assert_eq!(video.file_name().unwrap(), "My photo.mp4");
            let source = probe(&video, &cancel)?;
            assert_eq!((source.video.width, source.video.height), (320, 180));
            assert!((source.seconds.unwrap() - 4.0).abs() < 0.05, "{motion:?}");
            let made = fs::metadata(&video)?.modified()?;
            let again = to_video(&picture, &options, &cache, &cancel, |_, _| {})?;
            assert_eq!(fs::metadata(&again)?.modified()?, made);
        }
        assert!(is_picture(Path::new("A.JPEG")) && !is_picture(Path::new("clip.mp4")));
        fs::write(folder.path().join("bad.png"), "not a picture")?;
        assert!(
            to_video(&folder.path().join("bad.png"), &Options::default(), &cache, &cancel, |_, _| {})
                .is_err()
        );
        Ok(())
    }
}
