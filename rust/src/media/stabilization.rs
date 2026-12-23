use super::*;
use std::sync::{Arc, Mutex};

pub const FILTERS: [&str; 2] = ["vidstabdetect", "vidstabtransform"];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub smoothing: u32,
    pub border_crop: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            smoothing: 15,
            border_crop: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Plan {
    settings: Settings,
    pub(super) start: f64,
    pub(super) length: f64,
    stream: u32,
}

#[derive(Clone, Debug, PartialEq)]
struct Key {
    path: PathBuf,
    bytes: u64,
    modified: std::time::SystemTime,
    start: f64,
    length: f64,
    stream: u32,
}

type Transforms = (Key, Arc<[u8]>);
static CACHE: Mutex<Option<Transforms>> = Mutex::new(None);
const CACHE_LIMIT: u64 = 32 * 1024 * 1024;

pub(super) struct Pass<'a> {
    _work: tempfile::TempDir,
    key: Key,
    cancel: &'a AtomicBool,
    pub(super) filter: String,
}

impl Drop for Pass<'_> {
    fn drop(&mut self) {
        if self.cancel.load(Ordering::Relaxed) {
            let mut cached = CACHE.lock().unwrap();
            if cached.as_ref().is_some_and(|(key, _)| *key == self.key) {
                *cached = None;
            }
        }
    }
}

impl Plan {
    pub(super) fn new(options: &Encode, source: &Source) -> Result<Option<Self>> {
        let Some(settings) = options.stabilization else {
            return Ok(None);
        };
        ensure!(
            options.codec != Codec::Copy,
            "Choose an encoder to stabilize video."
        );
        ensure!(
            (1..=120).contains(&settings.smoothing),
            "Set stabilization smoothing to 1–120 frames."
        );
        let start = options.start.unwrap_or_default();
        let length = options
            .source_clip_length(source)
            .context("Stabilization requires a known clip length.")?;
        ensure!(
            start.is_finite() && start >= 0.0 && length.is_finite() && length > 0.0,
            "Choose a valid trim range for stabilization."
        );
        Ok(Some(Self {
            settings,
            start,
            length,
            stream: source.video.index,
        }))
    }

    fn key(&self, input: &Path) -> Result<Key> {
        let meta = input.metadata()?;
        Ok(Key {
            path: input.canonicalize()?,
            bytes: meta.len(),
            modified: meta.modified()?,
            start: self.start,
            length: self.length,
            stream: self.stream,
        })
    }

    pub(super) fn prepare<'a>(&self, input: &Path, cancel: &'a AtomicBool) -> Result<Pass<'a>> {
        check_cancel(cancel)?;
        let key = self.key(input)?;
        let work = tempfile::Builder::new()
            .prefix("creator-motion-")
            .tempdir()?;
        let path = work.path().join("motion.trf");
        let bytes = CACHE
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(cached, _)| *cached == key)
            .map(|(_, bytes)| bytes.clone());
        let pass = Pass {
            _work: work,
            key,
            cancel,
            filter: format!(
                "vidstabtransform=input={}:smoothing={}:optzoom={}:crop={}",
                filter_path(&path),
                self.settings.smoothing,
                u8::from(self.settings.border_crop),
                if self.settings.border_crop {
                    "black"
                } else {
                    "keep"
                }
            ),
        };
        if let Some(bytes) = bytes {
            fs::write(&path, bytes)?;
        } else {
            let missing = missing_filters(cancel)?;
            ensure!(
                missing.is_empty(),
                "Stabilization requires FFmpeg filters {}. Turn off stabilization or choose an FFmpeg build with these filters.",
                missing.join(", ")
            );
            let mut cmd = ffmpeg();
            cmd.current_dir(pass._work.path())
                .env("OMP_NUM_THREADS", "2")
                .args([
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-filter_threads",
                    "1",
                    "-ss",
                    &self.start.to_string(),
                    "-t",
                    &self.length.to_string(),
                    "-i",
                ])
                .arg(input.canonicalize()?)
                .args([
                    "-map",
                    &format!("0:{}", self.stream),
                    "-an",
                    "-vf",
                    "vidstabdetect=result=motion.trf",
                    "-f",
                    "null",
                    "-",
                ]);
            run(cmd, cancel, None, |_| {}).context("Analyzing stabilization motion")?;
            ensure!(
                self.key(input)? == pass.key,
                "The video changed during motion analysis."
            );
            if path.metadata()?.len() <= CACHE_LIMIT {
                let bytes: Arc<[u8]> = fs::read(&path)?.into();
                check_cancel(cancel)?;
                *CACHE.lock().unwrap() = Some((pass.key.clone(), bytes));
            }
        }
        check_cancel(cancel)?;
        Ok(pass)
    }
}

fn filter_path(path: &Path) -> String {
    fn escape(s: &str, chars: &str) -> String {
        let mut escaped = String::new();
        for ch in s.chars() {
            if chars.contains(ch) {
                escaped.push('\\');
            }
            escaped.push(ch);
        }
        escaped
    }
    escape(&escape(&path.to_string_lossy(), "\\':"), "\\'[],;")
}

pub fn missing_filters(cancel: &AtomicBool) -> Result<Vec<&'static str>> {
    let listed = performance::listed("-filters", cancel)?;
    Ok(FILTERS
        .into_iter()
        .filter(|name| !listed.contains(*name))
        .collect())
}

pub(super) fn configure(cmd: &mut Command) {
    cmd.env("OMP_NUM_THREADS", "2")
        .args(["-filter_threads", "1"]);
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_reuse_motion_and_stabilization_reduces_translation() -> Result<()> {
        let cancel = AtomicBool::new(false);
        if !missing_filters(&cancel)?.is_empty() {
            return Ok(());
        }
        let work = tempfile::tempdir()?;
        let input = work.path().join("shaky.mp4");
        let mut fixture = ffmpeg();
        fixture.args([
            "-v", "error", "-f", "lavfi", "-i", "color=black:s=320x240:r=24:d=4",
            "-f", "lavfi", "-i", "testsrc2=s=256x176:r=24:d=4,loop=loop=-1:size=1:start=0",
            "-f", "lavfi", "-i", "sine=frequency=440:duration=4",
            "-filter_complex_threads", "1",
            "-filter_complex",
            "[1:v]lutyuv=y='min(val,170)',drawbox=x=112:y=70:w=20:h=20:color=white:t=fill[p];[0:v][p]overlay=x='32+14*sin(n*1.7)':y='32+10*sin(n*1.3)'[v]",
            "-map", "[v]", "-map", "2:a", "-t", "4", "-c:v", "libx264", "-c:a", "aac",
        ]).arg(&input);
        run(fixture, &cancel, None, |_| {})?;
        let original = fs::read(&input)?;
        let source = probe(&input, &cancel)?;
        let mut options = Encode {
            codec: Codec::H264,
            start: Some(0.5),
            end: Some(3.5),
            playback_speed: Some(1.25),
            stabilization: Some(Settings::default()),
            ..Default::default()
        };
        let plan = Plan::new(&options, &source)?.unwrap();
        let pass = plan.prepare(&input, &cancel)?;
        let cached = CACHE.lock().unwrap().as_ref().unwrap().1.clone();
        options.stabilization.as_mut().unwrap().smoothing = 25;
        let pass2 = Plan::new(&options, &source)?
            .unwrap()
            .prepare(&input, &cancel)?;
        assert!(Arc::ptr_eq(
            &cached,
            &CACHE.lock().unwrap().as_ref().unwrap().1
        ));
        assert_ne!(pass.filter, pass2.filter);
        options.start = Some(0.75);
        let pass3 = Plan::new(&options, &source)?
            .unwrap()
            .prepare(&input, &cancel)?;
        assert_ne!(pass.key, pass3.key);
        assert!(!Arc::ptr_eq(
            &cached,
            &CACHE.lock().unwrap().as_ref().unwrap().1
        ));
        drop((pass, pass2, pass3));

        let stable = work.path().join("stable.mp4");
        encode(&input, &stable, &source, &options, &cancel, &mut |_, _| {})?;
        let thumbnail = work.path().join("thumbnail");
        fs::create_dir(&thumbnail)?;
        options.thumbnail = Some(0.7);
        options
            .thumbnail_plan(&source)?
            .render(&input, &thumbnail, &cancel)?;
        let stable_probe = probe(&stable, &cancel)?;
        let seconds = (3.5 - 0.75) / 1.25;
        assert!((stable_probe.video.seconds().unwrap() - seconds).abs() <= 0.06);
        assert!((stable_probe.audio[0].seconds().unwrap() - seconds).abs() <= 0.06);
        assert_eq!(fs::read(&input)?, original);

        fn jitter(
            input: &Path,
            work: &Path,
            name: &str,
            seek: f64,
            cancel: &AtomicBool,
        ) -> Result<f64> {
            let raw = work.join(name);
            let mut cmd = ffmpeg();
            cmd.args(["-v", "error", "-ss", &seek.to_string(), "-i"])
                .arg(input)
                .args([
                    "-vf",
                    "extractplanes=y",
                    "-an",
                    "-frames:v",
                    "50",
                    "-threads:v",
                    "1",
                    "-f",
                    "rawvideo",
                ])
                .arg(&raw);
            run(cmd, cancel, None, |_| {})?;
            let bytes = fs::read(raw)?;
            let positions = bytes
                .chunks_exact(320 * 240)
                .map(|frame| {
                    let mut x = 0;
                    let mut y = 0;
                    let mut count = 0;
                    for (i, &v) in frame.iter().enumerate() {
                        let (px, py) = (i % 320, i / 320);
                        if v > 220 && (95..225).contains(&px) && (60..160).contains(&py) {
                            x += px;
                            y += py;
                            count += 1;
                        }
                    }
                    ensure!(count > 50, "Missing tracking marker.");
                    Ok((x as f64 / count as f64, y as f64 / count as f64))
                })
                .collect::<Result<Vec<_>>>()?;
            Ok(positions
                .windows(2)
                .map(|p| (p[0].0 - p[1].0).hypot(p[0].1 - p[1].1))
                .sum::<f64>()
                / (positions.len() - 1) as f64)
        }
        let before = jitter(&input, work.path(), "before.raw", 0.75, &cancel)?;
        let after = jitter(&stable, work.path(), "after.raw", 0.0, &cancel)?;
        eprintln!("Mean marker translation {before:.2} -> {after:.2} px/frame");
        assert!(after < before * 0.7, "{before:.2} -> {after:.2} px/frame");

        let pass = Plan::new(&options, &source)?
            .unwrap()
            .prepare(&input, &cancel)?;
        let folder = pass._work.path().to_owned();
        cancel.store(true, Ordering::Relaxed);
        drop(pass);
        assert!(!folder.exists());
        assert!(CACHE.lock().unwrap().is_none());
        Ok(())
    }
}
