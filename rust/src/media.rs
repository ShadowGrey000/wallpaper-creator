use crate::project::{self, BuiltProject, Kit, Values};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs::{self, File},
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

pub const MAX_TEXTURE: u64 = 0x7fff_ffff;

macro_rules! options {
    ($name:ident { $first:ident => $first_label:literal, $($item:ident => $label:literal),+ $(,)? }) => {
        #[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(rename_all = "lowercase")]
        pub enum $name { #[default] $first, $($item),+ }
        impl Choice for $name {
            const ITEMS: &'static [Self] = &[ Self::$first, $( Self::$item ),+ ];
            fn label(self) -> &'static str { match self { Self::$first => $first_label, $(Self::$item => $label),+ } }
        }
    };
}

pub trait Choice: Copy + PartialEq + 'static {
    const ITEMS: &'static [Self];
    fn label(self) -> &'static str;
}

pub mod color;
pub mod delivery;
pub mod looping;
pub mod performance;

pub mod stabilization;
pub mod stills;
pub mod compression;
use delivery::{Advanced, AudioRate, Channels};
pub mod framing;
use looping::{LoopPlan, LoopSettings};
mod picture;
pub use picture::{Picture, Scaler};

options!(Codec { Auto => "Automatic (H.264 if needed)", Copy => "Native video (no re-encode)", H264 => "H.264 / AVC", Hevc => "H.265 / HEVC", Av1 => "AV1" });
options!(Device { Cpu => "Software (CPU)", Nvenc => "NVIDIA NVENC", Qsv => "Intel Quick Sync", Amf => "AMD AMF" });
options!(Rate { Quality => "Constant quality", Bitrate => "Variable bitrate", Cbr => "Constant bitrate" });
options!(Speed { Fast => "Fast", Balanced => "Balanced", Slow => "Slow", VerySlow => "Very slow" });
options!(Fit { Pad => "Fit and pad", Crop => "Fill and crop", Stretch => "Stretch" });
options!(ThumbnailMode { Frame => "Video frame", Custom => "Custom image", Gif => "GIF from video" });
options!(GifMotion { Forward => "Forward", Reverse => "Reverse", PingPong => "Ping-pong" });
options!(GifDither { Bayer => "Ordered", Sierra => "Smooth", None => "None" });

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GifSettings {
    pub fps: u32,
    pub size: u32,
    pub colors: u32,
    pub speed: f64,
    pub motion: GifMotion,
    pub dither: GifDither,
    pub square: bool,
    pub focus: f64,
}

impl Default for GifSettings {
    fn default() -> Self {
        Self {
            fps: 10,
            size: 256,
            colors: 256,
            speed: 1.0,
            motion: GifMotion::Forward,
            dither: GifDither::Bayer,
            square: false,
            focus: 0.5,
        }
    }
}

impl GifSettings {
    fn filters(&self, seconds: f64) -> Result<Vec<String>> {
        ensure!(
            (5..=30).contains(&self.fps)
                && (128..=512).contains(&self.size)
                && (16..=256).contains(&self.colors)
                && (0.5..=2.0).contains(&self.speed)
                && (0.0..=1.0).contains(&self.focus),
            "Invalid GIF settings."
        );
        let fps = self.fps;
        let count = (seconds * fps as f64 / self.speed).round() as u32;
        let ping = self.motion == GifMotion::PingPong && count > 2;
        let total = if ping { count * 2 - 2 } else { count };
        ensure!(
            count >= 2,
            "Increase the GIF length or frame rate for at least two frames."
        );
        ensure!(
            total <= 300,
            "This loop has {total} frames. Shorten it or reduce the frame rate to stay within 300 frames."
        );
        let mut filters = vec![format!(
            "setpts=PTS-STARTPTS,fps={},trim=end_frame={count}",
            fps as f64 / self.speed
        )];
        if self.square {
            filters.push(format!(
                "crop='min(iw,ih)':'min(iw,ih)':(iw-ow)*{0}:(ih-oh)*{0}",
                self.focus
            ));
        }
        let size = self.size;
        filters.push(format!("scale={size}:{size}:force_original_aspect_ratio=decrease:flags=lanczos,setsar=1,format=rgb24"));
        // Only buffer scaled frames. Skip the two endpoints on the return trip.
        if ping {
            filters.push(format!("split[f][b];[b]trim=start_frame=1:end_frame={},reverse,setpts=PTS-STARTPTS[r];[f][r]concat=n=2:v=1:a=0", count - 1));
        } else if self.motion == GifMotion::Reverse {
            filters.push("reverse".into());
        }
        let dither = match self.dither {
            GifDither::Bayer => "bayer",
            GifDither::Sierra => "sierra2_4a",
            GifDither::None => "none",
        };
        filters.push(format!("settb=1/100,setpts=round(N*100/{fps}),split[a][b2];[a]palettegen=max_colors={}:stats_mode=diff[p];[b2][p]paletteuse=dither={dither}", self.colors));
        Ok(filters)
    }
}

options!(Audio { Auto => "Automatic", Mute => "Mute", Aac => "Encode as AAC", Copy => "Keep an existing AAC track" });
options!(Multipass { Disabled => "Single pass", Qres => "Two passes (quarter-res first pass)", Fullres => "Two passes (full-res first pass)" });

impl Codec {
    fn actual(self) -> Self {
        if self == Self::Auto { Self::H264 } else { self }
    }
    fn id(self) -> &'static str {
        match self {
            Self::Auto | Self::H264 => "h264",
            Self::Hevc => "hevc",
            Self::Av1 => "av1",
            Self::Copy => "copy",
        }
    }
}

impl Device {
    fn suffix(self) -> &'static str {
        match self {
            Self::Nvenc => "_nvenc",
            Self::Qsv => "_qsv",
            Self::Amf => "_amf",
            Self::Cpu => "",
        }
    }
    pub fn quality_name(self) -> &'static str {
        match self {
            Self::Nvenc => "CQ",
            Self::Qsv => "ICQ",
            Self::Amf => "QP",
            Self::Cpu => "CRF",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Encode {
    pub performance: project::performance::Tuning,
    pub mp4_budget_mb: Option<u32>,
    pub target_size_mb: Option<f64>,
    pub stabilization: Option<stabilization::Settings>,
    pub title: String,
    pub codec: Codec,
    pub device: Device,
    pub rate: Rate,
    pub quality: Option<u32>,
    pub bitrate: Option<u32>,
    pub peak: Option<u32>,
    pub buffer: Option<u32>,
    pub gop: Option<u32>,
    pub bframes: Option<u32>,
    pub speed: Speed,
    pub nv_preset: String,
    pub multipass: Multipass,
    pub lookahead: Option<u32>,
    pub spatial_aq: bool,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fit: Fit,
    pub upscale: Option<f64>,
    pub scaler: Scaler,
    pub precise_scaling: bool,
    pub picture: Picture,
    pub ten_bit: bool,
    pub color: color::Color,
    pub advanced: Advanced,
    pub standard_mp4: bool,
    pub sample_rate: AudioRate,
    pub channels: Channels,
    pub fps: Option<f64>,
    pub start: Option<f64>,
    pub end: Option<f64>,
    pub looping: LoopSettings,
    pub playback_speed: Option<f64>,
    pub crop: Option<framing::Crop>,
    pub framing_subject: Option<framing::Crop>,
    pub audio: Audio,
    pub audio_index: Option<u32>,
    pub audio_bitrate: Option<u32>,
    pub thumbnail: Option<f64>,
    pub thumbnail_mode: ThumbnailMode,
    pub thumbnail_image: Option<PathBuf>,
    pub gif_duration: Option<f64>,
    pub gif: GifSettings,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Stream {
    pub index: u32,
    pub codec_type: String,
    pub codec_name: String,
    pub width: u32,
    pub height: u32,
    pub pix_fmt: String,
    pub color_range: String,
    pub color_primaries: String,
    pub color_transfer: String,
    pub color_space: String,
    pub profile: String,
    pub sample_aspect_ratio: String,
    pub avg_frame_rate: String,
    pub duration: String,
    pub nb_frames: String,
    pub channels: u32,
    pub sample_rate: String,
    pub tags: BTreeMap<String, String>,
    pub disposition: Value,
    pub side_data_list: Vec<Value>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Source {
    pub video: Stream,
    pub audio: Vec<Stream>,
    pub seconds: Option<f64>,
    format: String,
}

impl Stream {
    pub fn fps(&self) -> Option<f64> {
        let (num, den) = self.avg_frame_rate.split_once('/')?;
        let frame_rate = num.parse::<f64>().ok()? / den.parse::<f64>().ok()?;
        (frame_rate.is_finite() && frame_rate > 0.0).then_some(frame_rate)
    }

    fn seconds(&self) -> Option<f64> {
        positive_number(&self.duration)
    }

    pub fn rotation(&self) -> i64 {
        self.side_data_list
            .iter()
            .find_map(|data| data["rotation"].as_i64())
            .or_else(|| self.tags.get("rotate").and_then(|angle| angle.parse().ok()))
            .unwrap_or(0)
            .rem_euclid(360)
    }

    pub fn audio_label(&self) -> String {
        let mut parts = vec![format!("Stream {}", self.index)];
        for key in ["title", "language"] {
            if let Some(value) = self.tags.get(key).filter(|value| !value.is_empty()) {
                parts.push(value.clone());
            }
        }
        parts.push(self.codec_name.to_uppercase());
        if self.channels > 0 {
            parts.push(format!("{} ch", self.channels));
        }
        parts.join(" · ")
    }
}

impl Source {
    pub fn can_keep(&self) -> bool {
        let video = &self.video;
        ["h264", "hevc", "av1"].contains(&video.codec_name.as_str())
            && video.width.is_multiple_of(2)
            && video.height.is_multiple_of(2)
            && ["", "1:1", "N/A", "0:1"].contains(&video.sample_aspect_ratio.as_str())
            && video.rotation() == 0
    }

    fn can_copy_directly(&self, path: &Path) -> bool {
        self.can_keep()
            && self.video.codec_name == "h264"
            && self.video.pix_fmt == "yuv420p"
            && self.audio.iter().all(|track| track.codec_name == "aac")
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
            && self.format.split(',').any(|item| item == "mp4")
    }
}

fn positive_number(value: &str) -> Option<f64> {
    value
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite() && *value > 0.0)
}

pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

pub(crate) fn ffmpeg_tool(key: &str, name: &str) -> Command {
    if let Some(program) = std::env::var_os(key) {
        return command(program);
    }
    let filename = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.into()
    };
    if let Ok(exe) = std::env::current_exe()
        && let Some(base) = exe.parent()
    {
        let adjacent = base.join(&filename);
        if adjacent.is_file() {
            return command(adjacent);
        }
    }
    command(installed(&filename).unwrap_or_else(|| filename.into()))
}

/// Finds a program on PATH or where winget puts FFmpeg. A running app keeps its
/// old PATH after an install, so the second place matters right after one.
fn installed(filename: &str) -> Option<PathBuf> {
    static FOUND: Mutex<BTreeMap<String, PathBuf>> = Mutex::new(BTreeMap::new());
    let mut found = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(path) = found.get(filename).filter(|path| path.is_file()) {
        return Some(path.clone());
    }
    let on_path = std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|folder| folder.join(filename))
            .find(|path| path.is_file())
    });
    let path = on_path.or_else(|| {
        let winget = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Microsoft/WinGet");
        let link = winget.join("Links").join(filename);
        if link.is_file() {
            return Some(link);
        }
        let folders = |folder: PathBuf| {
            fs::read_dir(folder)
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path())
        };
        folders(winget.join("Packages"))
            .filter(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("Gyan.FFmpeg"))
            })
            .flat_map(folders)
            .map(|build| build.join("bin").join(filename))
            .find(|path| path.is_file())
    })?;
    found.insert(filename.to_owned(), path.clone());
    Some(path)
}

pub fn ffmpeg_ready() -> bool {
    ["WALLPAPER_CREATOR_FFMPEG", "WALLPAPER_CREATOR_FFPROBE"]
        .iter()
        .zip(["ffmpeg", "ffprobe"])
        .all(|(key, name)| {
            let mut check = ffmpeg_tool(key, name);
            check.arg("-version");
            run(check, &AtomicBool::new(false), Some(Duration::from_secs(10)), |_| {}).is_ok()
        })
}

/// Installs FFmpeg with the package manager that ships with Windows 11.
pub fn install_ffmpeg(cancel: &AtomicBool) -> Result<()> {
    let mut winget = command("winget.exe");
    winget.args([
        "install",
        "--id",
        "Gyan.FFmpeg",
        "--exact",
        "--source",
        "winget",
        "--accept-source-agreements",
        "--accept-package-agreements",
        "--disable-interactivity",
    ]);
    let missing = matches!(
        command("winget.exe").arg("--version").stdout(Stdio::null()).status(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound
    );
    ensure!(
        !missing,
        "This PC has no winget. Download FFmpeg from ffmpeg.org and put ffmpeg.exe and ffprobe.exe next to Wallpaper Creator."
    );
    let result = run(winget, cancel, None, |_| {});
    // winget reports an error when the newest version is already installed.
    if ffmpeg_ready() {
        return Ok(());
    }
    result.context("FFmpeg could not be installed")?;
    bail!("FFmpeg was installed but can’t be found yet. Restart Wallpaper Creator.")
}

/// FFmpeg 9.1's default AAC coder (`nmr`), and `twoloop` with it, can search forever on mono
/// sound with silent gaps, which leaves the build stuck at "Encoding". `fast` doesn't search.
const AAC_CODER: &str = "fast";

pub(crate) fn ffmpeg() -> Command {
    ffmpeg_tool("WALLPAPER_CREATOR_FFMPEG", "ffmpeg")
}

pub fn run(
    mut command: Command,
    cancel: &AtomicBool,
    timeout: Option<Duration>,
    mut line: impl FnMut(&str),
) -> Result<String> {
    check_cancel(cancel)?;
    let program = command.get_program().to_string_lossy().into_owned();
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| {
            let name = Path::new(&program).file_stem().unwrap_or_default();
            if name == "ffmpeg" || name == "ffprobe" {
                "FFmpeg was not found. Choose Install FFmpeg on the Create screen, or run: winget install ffmpeg".into()
            } else {
                format!("Couldn’t start {program}. Check that it is installed and on PATH.")
            }
        })?;
    let output = child.stdout.take().unwrap();
    let errors = child.stderr.take().unwrap();
    let (sender, receiver) = mpsc::channel();
    let stdout = thread::spawn(move || {
        for result in BufReader::new(output).lines() {
            let Ok(result) = result else {
                break;
            };
            if sender.send(result).is_err() {
                break;
            }
        }
    });
    let stderr = thread::spawn(move || {
        let mut data = Vec::new();
        let mut reader = BufReader::new(errors);
        let mut chunk = [0; 4096];
        while let Ok(size @ 1..) = reader.read(&mut chunk) {
            data.extend_from_slice(&chunk[..size]);
            if data.len() > 8192 {
                data.drain(..data.len() - 8192);
            }
        }
        data
    });
    let start = Instant::now();
    let mut result = String::new();
    let status = loop {
        let timed_out = timeout.is_some_and(|limit| start.elapsed() >= limit);
        if cancel.load(Ordering::Relaxed) || timed_out {
            let _ = child.kill();
            let _ = child.wait();
            break if timed_out {
                Err(anyhow::anyhow!("{program} timed out."))
            } else {
                Err(anyhow::anyhow!("Canceled."))
            };
        }
        for update in receiver.try_iter() {
            line(&update);
            if result.len() < 4_000_000 {
                result.push_str(&update);
                result.push('\n');
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => thread::sleep(Duration::from_millis(25)),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(error.into());
            }
        }
    };
    let _ = stdout.join();
    for update in receiver.try_iter() {
        line(&update);
        if result.len() < 4_000_000 {
            result.push_str(&update);
            result.push('\n');
        }
    }
    let errors = stderr.join().unwrap_or_default();
    let status = status?;
    if !status.success() {
        let errors = String::from_utf8_lossy(&errors);
        bail!(
            "{}",
            if errors.trim().is_empty() {
                format!("{program} exited with {status}.")
            } else {
                errors.trim().to_owned()
            }
        );
    }
    Ok(result)
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    ensure!(!cancel.load(Ordering::Relaxed), "Canceled.");
    Ok(())
}

pub fn probe(input: &Path, cancel: &AtomicBool) -> Result<Source> {
    ensure!(input.is_file(), "Choose a video file.");
    let mut process = ffmpeg_tool("WALLPAPER_CREATOR_FFPROBE", "ffprobe");
    process.args(["-v","error","-show_entries",
        "stream=index,codec_type,codec_name,width,height,pix_fmt,color_range,color_primaries,color_transfer,color_space,profile,sample_aspect_ratio,avg_frame_rate,duration,nb_frames,channels,sample_rate:stream_disposition=attached_pic:stream_side_data=rotation:stream_tags=rotate,language,title,DURATION:format=format_name,duration",
        "-of","json","-i"]).arg(input);
    let response: Value = serde_json::from_str(&run(
        process,
        cancel,
        Some(Duration::from_secs(30)),
        |_| {},
    )?)?;
    let streams: Vec<Stream> = serde_json::from_value(response["streams"].clone())
        .context("No media streams were found.")?;
    let video = streams
        .iter()
        .find(|stream| {
            stream.codec_type == "video"
                && stream.disposition["attached_pic"] != 1
                && stream.width > 0
                && stream.height > 0
        })
        .context("The file has no video stream.")?
        .clone();
    let audio = streams
        .into_iter()
        .filter(|stream| stream.codec_type == "audio")
        .collect();
    let format = response["format"]["format_name"]
        .as_str()
        .unwrap_or_default()
        .into();
    let seconds = response["format"]["duration"]
        .as_str()
        .and_then(positive_number);
    Ok(Source {
        video,
        audio,
        seconds,
        format,
    })
}

pub type Hardware = BTreeMap<Device, Vec<(Codec, bool)>>;

pub fn is_supported(hardware: &Hardware, device: Device, codec: Codec, ten_bit: bool) -> bool {
    device == Device::Cpu
        || hardware
            .get(&device)
            .is_some_and(|codecs| codecs.contains(&(codec.actual(), ten_bit)))
}

fn pixel_format(device: Device, ten_bit: bool) -> &'static str {
    match (device == Device::Cpu, ten_bit) {
        (true, false) => "yuv420p",
        (false, false) => "nv12",
        (true, true) => "yuv420p10le",
        (false, true) => "p010le",
    }
}

pub fn detect(cancel: &AtomicBool) -> Result<Hardware> {
    let mut query = ffmpeg();
    query.args(["-hide_banner", "-encoders"]);
    let available = run(query, cancel, Some(Duration::from_secs(10)), |_| {})?;
    thread::scope(|scope| {
        let mut checks = Vec::new();
        for &device in Device::ITEMS
            .iter()
            .filter(|&&device| device != Device::Cpu)
        {
            let available = &available;
            checks.push(scope.spawn(move || {
                let mut supported = Vec::new();
                for codec in [Codec::H264, Codec::Hevc, Codec::Av1] {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let name = format!("{}{}", codec.id(), device.suffix());
                    if !available
                        .lines()
                        .any(|line| line.split_whitespace().nth(1) == Some(&name))
                    {
                        continue;
                    }
                    for ten_bit in [false, true] {
                        if (ten_bit && codec == Codec::H264) || cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        let mut process = ffmpeg();
                        process.args([
                            "-v",
                            "error",
                            "-f",
                            "lavfi",
                            "-i",
                            "testsrc2=s=320x240:r=30",
                            "-frames:v",
                            "2",
                            "-pix_fmt",
                            pixel_format(device, ten_bit),
                            "-c:v",
                            &name,
                            "-f",
                            "null",
                            "-",
                        ]);
                        if run(process, cancel, Some(Duration::from_secs(4)), |_| {}).is_ok() {
                            supported.push((codec, ten_bit));
                        } else {
                            break;
                        }
                    }
                }
                (device, supported)
            }));
        }
        let hardware = checks
            .into_iter()
            .filter_map(|task| task.join().ok())
            .collect();
        check_cancel(cancel)?;
        Ok(hardware)
    })
}

impl Encode {
    pub fn quality_range(&self) -> std::ops::RangeInclusive<u32> {
        let min = if matches!(self.device, Device::Nvenc | Device::Qsv)
            || self.device == Device::Cpu && self.codec == Codec::Av1
        {
            1
        } else {
            0
        };
        let max = if self.device == Device::Qsv || self.codec != Codec::Av1 {
            51
        } else if self.device == Device::Amf {
            255
        } else {
            63
        };
        min..=max
    }

    pub fn default_quality(&self) -> u32 {
        match (self.codec, self.device) {
            (Codec::Av1, Device::Amf) => 100,
            (Codec::Av1, _) => 30,
            (Codec::Hevc, _) => 23,
            _ => 19,
        }
    }

    pub fn software_av1(&self) -> bool {
        self.codec == Codec::Av1 && self.device == Device::Cpu
    }
    pub fn bframe_limit(&self) -> u32 {
        if self.device == Device::Cpu { 16 } else { 4 }
    }

    pub fn prepared(&self) -> Self {
        let mut prepared = self.clone();
        if prepared.codec == Codec::Copy {
            prepared = Encode {
                title: prepared.title,
                performance: prepared.performance,
                mp4_budget_mb: prepared.mp4_budget_mb,
                codec: prepared.codec,
                looping: prepared.looping,
                playback_speed: prepared.playback_speed,
                crop: prepared.crop,
                framing_subject: prepared.framing_subject,
                audio: prepared.audio,
                standard_mp4: prepared.standard_mp4,
                channels: prepared.channels,
                sample_rate: prepared.sample_rate,
                audio_index: prepared.audio_index,
                audio_bitrate: prepared.audio_bitrate,
                thumbnail: prepared.thumbnail,
                thumbnail_mode: prepared.thumbnail_mode,
                thumbnail_image: prepared.thumbnail_image,
                gif_duration: prepared.gif_duration,
                gif: prepared.gif,
                ..Default::default()
            };
        }
        if matches!(prepared.audio, Audio::Copy | Audio::Mute) {
            prepared.sample_rate = Default::default();
            prepared.channels = Default::default();
            prepared.audio_bitrate = None;
        }
        if prepared.rate == Rate::Quality {
            prepared.bitrate = None;
        } else {
            prepared.quality = None;
        }
        if !prepared.can_limit_rate() {
            prepared.peak = None;
        }
        if prepared.rate != Rate::Cbr && prepared.peak.is_none() {
            prepared.buffer = None;
        }
        if prepared.codec == Codec::Av1 || prepared.device == Device::Amf {
            prepared.bframes = None;
        }
        prepared
    }
    pub fn validate<'a>(&self, source: &'a Source) -> Result<Option<&'a Stream>> {
        if let Some(target) = self.target_size_mb {
            return performance::target_plan(self, source, target, None)?.0.validate(source);
        }
        self.validate_picture(source)?;
        self.validate_delivery()?;
        let start = self.start.unwrap_or(0.0);
        ensure!(
            start.is_finite()
                && start >= 0.0
                && self.end.is_none_or(|end| end.is_finite() && end > start)
                && source.seconds.is_none_or(|duration| start < duration
                    && self.end.is_none_or(|end| end <= duration + 0.05)),
            "The trim range must start before it ends and fit inside the source video."
        );
        ensure!(
            match (self.width, self.height) {
                (None, None) => true,
                (Some(w), Some(h)) => [w, h]
                    .into_iter()
                    .all(|x| (16..=8192).contains(&x) && x % 2 == 0),
                _ => false,
            },
            "Enter even width and height values from 16 to 8192, or leave both blank."
        );
        ensure!(
            self.fps.is_none_or(|fps| (1.0..=240.0).contains(&fps)),
            "Frame rate must be between 1 and 240."
        );
        if self.codec == Codec::Copy {
            ensure!(
                source.can_keep(),
                "Keeping source encoding requires H.264, HEVC or AV1 with even dimensions, square pixels and no rotation."
            );
            ensure!(
                self.width.is_none() && self.fps.is_none() && start == 0.0 && self.end.is_none(),
                "Choose an encoder to resize, change frame rate or trim."
            );
        }
        ensure!(
            self.quality
                .is_none_or(|q| self.quality_range().contains(&q)),
            "Quality is outside the encoder’s range."
        );
        ensure!(
            self.bitrate.is_none_or(|v| (100..=150000).contains(&v)),
            "Set a video bitrate between 100 and 150,000 kbps."
        );
        ensure!(
            self.peak
                .is_none_or(|v| self.can_limit_rate() && (self.min_peak()..=150000).contains(&v)),
            "Choose a supported rate mode and a peak bitrate at least as high as the target."
        );
        ensure!(
            self.buffer
                .is_none_or(|v| (100..=300000).contains(&v)
                    && (self.peak.is_some() || self.rate == Rate::Cbr)),
            "The rate-control buffer requires a peak bitrate or constant bitrate mode."
        );
        ensure!(
            !self.software_av1() || (self.rate != Rate::Cbr && self.peak.is_none()),
            "Software AV1 supports quality or variable bitrate without a peak limit."
        );
        ensure!(
            self.gop.is_none_or(|v| (1..=100000).contains(&v)),
            "Keyframe interval must be between 1 and 100,000 frames."
        );
        ensure!(
            self.bframes.is_none_or(|v| v <= self.bframe_limit()
                && self.codec != Codec::Av1
                && self.device != Device::Amf),
            "This B-frame count isn’t supported by the selected encoder."
        );
        ensure!(
            ["", "p1", "p2", "p3", "p4", "p5", "p6", "p7"].contains(&self.nv_preset.as_str())
                && self.lookahead.is_none_or(|v| v <= 32),
            "Invalid NVENC preset or lookahead."
        );
        let track = match self.audio_index {
            Some(index) if self.audio != Audio::Mute => Some(
                source
                    .audio
                    .iter()
                    .find(|track| track.index == index)
                    .context("The audio track is unavailable.")?,
            ),
            _ => source.audio.first(),
        };
        let looping = LoopPlan::new(self, source)?;
        if self.audio == Audio::Copy && (looping.is_none() || track.is_some()) {
            ensure!(
                looping.is_none(),
                "Choose encoded audio or mute when constructing a loop."
            );
            ensure!(
                (!self.retimed() || track.is_none())
                    && track.is_none_or(|track| track.codec_name == "aac")
                    && start == 0.0
                    && self.end.is_none(),
                "Copy audio requires a source AAC track, normal speed and the full clip."
            );
        }
        ensure!(
            self.audio_bitrate.is_none_or(|v| (48..=320).contains(&v)),
            "Set an AAC bitrate between 48 and 320 kbps."
        );
        self.thumbnail_plan(source)?;
        ensure!(
            self.title.chars().count() <= 120 && !self.title.contains(['\n', '\r', '\0']),
            "Project name must fit on one line and be at most 120 characters."
        );
        Ok(track)
    }

    fn automatic(&self) -> bool {
        self.codec == Codec::Auto
            && self.device == Device::Cpu
            && self.rate == Rate::Quality
            && self.quality.is_none()
            && self.peak.is_none()
            && self.speed == Speed::Fast
            && self.gop.is_none()
            && self.bframes.is_none()
            && self.width.is_none()
            && self.upscale.is_none()
            && self.stabilization.is_none()
            && !self.picture.active()
            && !self.color.active()
            && self.advanced == Advanced::default()
            && !self.standard_mp4
            && self.sample_rate == AudioRate::Auto
            && self.channels == Channels::Auto
            && !self.ten_bit
            && self.fps.is_none()
            && self.start.unwrap_or(0.0) == 0.0
            && self.end.is_none()
            && self.looping.mode == looping::LoopMode::Off
            && !self.retimed()
            && self.crop.is_none()
            && self.audio == Audio::Auto
            && self.audio_index.is_none()
            && self.audio_bitrate.unwrap_or(192) == 192
    }

    fn append_encoder(&self, process: &mut Command) {
        let codec = self.codec.actual();
        let n = match self.speed {
            Speed::Fast => 0,
            Speed::Balanced => 1,
            Speed::Slow => 2,
            Speed::VerySlow => 3,
        };
        let (encoder, speed) = match self.device {
            Device::Cpu if codec == Codec::Av1 => ("libsvtav1".into(), ["10", "8", "5", "3"][n]),
            Device::Cpu => (
                if codec == Codec::Hevc {
                    "libx265"
                } else {
                    "libx264"
                }
                .into(),
                ["fast", "medium", "slow", "veryslow"][n],
            ),
            Device::Nvenc => (
                format!("{}{}", codec.id(), self.device.suffix()),
                if self.nv_preset.is_empty() {
                    ["p2", "p4", "p6", "p7"][n]
                } else {
                    self.nv_preset.as_str()
                },
            ),
            Device::Qsv => (
                format!("{}{}", codec.id(), self.device.suffix()),
                ["veryfast", "medium", "slow", "veryslow"][n],
            ),
            Device::Amf => (
                format!("{}{}", codec.id(), self.device.suffix()),
                ["speed", "balanced", "quality", "quality"][n],
            ),
        };
        process.args(["-c:v", &encoder, "-preset", speed]);
        let target = self.bitrate.unwrap_or(6000);
        if self.rate == Rate::Quality {
            let quality = self
                .quality
                .unwrap_or_else(|| self.default_quality())
                .to_string();
            match self.device {
                Device::Cpu => process.args(["-crf", &quality]),
                Device::Nvenc => process.args(["-rc", "vbr", "-cq", &quality, "-b:v", "0"]),
                Device::Qsv => process.args(["-global_quality", &quality]),
                Device::Amf => process.args(["-rc", "cqp", "-qp_i", &quality, "-qp_p", &quality]),
            };
        } else {
            let target = format!("{target}k");
            process.args(["-b:v", &target]);
            let constant = self.rate == Rate::Cbr;
            if constant {
                process.args(["-minrate", &target]);
            }
            match self.device {
                Device::Nvenc => {
                    process.args(["-rc", if constant { "cbr" } else { "vbr" }]);
                }
                Device::Amf => {
                    process.args(["-rc", if constant { "cbr" } else { "vbr_peak" }]);
                }
                _ => {}
            }
        }
        if let Some(peak) = if self.rate == Rate::Cbr {
            Some(target)
        } else {
            self.peak
        } {
            process.args([
                "-maxrate",
                &format!("{peak}k"),
                "-bufsize",
                &format!("{}k", self.buffer.unwrap_or(peak * 2)),
            ]);
        }
        if let Some(gop) = self.gop {
            process.args(["-g", &gop.to_string()]);
        }
        if let Some(frames) = self.bframes {
            process.args(["-bf", &frames.to_string()]);
        }
        if self.device == Device::Nvenc {
            match self.multipass {
                Multipass::Qres => {
                    process.args(["-multipass", "qres"]);
                }
                Multipass::Fullres => {
                    process.args(["-multipass", "fullres"]);
                }
                Multipass::Disabled => {}
            }
            if let Some(frames) = self.lookahead {
                process.args(["-rc-lookahead", &frames.to_string()]);
            }
            if self.spatial_aq {
                process.args(["-spatial-aq", "1"]);
            }
        }
    }
}

#[cfg(test)]
fn encode(
    input: &Path,
    output: &Path,
    source: &Source,
    options: &Encode,
    cancel: &AtomicBool,
    report: &mut impl FnMut(&str, f32),
) -> Result<()> {
    encode_with_layers(input, output, source, options, None, cancel, report)
}

fn encode_with_layers(
    input: &Path,
    output: &Path,
    source: &Source,
    options: &Encode,
    lossless_audio: Option<&Path>,
    cancel: &AtomicBool,
    report: &mut impl FnMut(&str, f32),
) -> Result<()> {
    encode_range(input, output, source, options, lossless_audio, None, cancel, report).map(|_| ())
}

fn encode_range(
    input: &Path,
    output: &Path,
    source: &Source,
    options: &Encode,
    lossless_audio: Option<&Path>,
    sample: Option<(f64, f64)>,
    cancel: &AtomicBool,
    report: &mut impl FnMut(&str, f32),
) -> Result<Duration> {
    let track = options.validate(source)?;
    let stabilization = stabilization::Plan::new(options, source)?;
    let pass = stabilization.as_ref().map(|plan| {
        report("Analyzing stabilization motion", 0.05);
        plan.prepare(input, cancel)
    }).transpose()?;
    if let Some(plan) = LoopPlan::new(options, source)? {
        let work = tempfile::Builder::new()
            .prefix(".creator-loop-")
            .tempdir_in(output.parent().context("Missing output folder.")?)?;
        let size = options.output_size(source);
        report("Preparing loop frames", 0.08);
        let mut filters = options.picture_filters(source, Some(plan.sampling()));
        if let Some(pass) = &pass {
            filters.insert(0, pass.filter.clone());
        }
        filters.push(format!("scale={}:{}", size.0, size.1));
        let mut raw = plan.stage_video(
            input,
            work.path(),
            &filters,
            size,
            options.ten_bit,
            source.video.index,
            stabilization.as_ref(),
            cancel,
        )?;
        let video = work.path().join("loop.raw");
        report("Constructing the loop", 0.18);
        plan.write_video(
            &mut raw,
            &video,
            &[0..plan.frames()],
            options.ten_bit,
            cancel,
        )?;
        drop(raw);
        fs::remove_file(work.path().join("video.raw"))?;
        let pcm = track
            .filter(|_| options.audio != Audio::Mute)
            .map(|track| {
                plan.stage_audio(
                    input,
                    work.path(),
                    track,
                    options.sample_rate,
                    options.channels,
                    cancel,
                )
            })
            .transpose()?;
        let mut cmd = ffmpeg();
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-n"]);
        looping::video_input(&mut cmd, &video, plan.timing.fps, size, options.ten_bit);
        if let Some(pcm) = &pcm {
            pcm.input(&mut cmd);
            cmd.args([
                "-map",
                "1:a:0",
                "-c:a",
                "aac",
                "-aac_coder",
                AAC_CODER,
                "-b:a",
                &format!("{}k", options.audio_bitrate.unwrap_or(192)),
            ]);
        }
        let format = pixel_format(options.device, options.ten_bit);
        let mut filters = vec![format!("format={format}"), "setsar=1".into()];
        options.color.metadata(&source.video, &mut filters);
        cmd.args([
            "-map",
            "0:v:0",
            "-vf",
            &filters.join(","),
            "-pix_fmt",
            format,
        ]);
        options.append_encoder(&mut cmd);
        options.append_advanced(&mut cmd);
        if options.codec == Codec::Hevc {
            cmd.args(["-tag:v", "hvc1"]);
        }
        if !options.standard_mp4 {
            cmd.args(["-movflags", "+faststart"]);
        }
        if let Some((start, length)) = sample {
            cmd.args(["-ss", &start.to_string(), "-t", &length.to_string()]);
        }
        cmd.args(["-progress", "pipe:1", "-nostats"]).arg(output);
        let started = Instant::now();
        run(cmd, cancel, None, |progress| {
            if let Some(time) = progress
                .strip_prefix("out_time_us=")
                .and_then(positive_number)
            {
                let fraction = (time / 1_000_000.0 / plan.duration()).clamp(0.0, 1.0);
                report("Encoding the loop", 0.30 + fraction as f32 * 0.31);
            }
        })?;
        let encode_time = started.elapsed();
        if let Some((pcm, path)) = pcm.as_ref().zip(lossless_audio) {
            fs::create_dir_all(path.parent().unwrap())?;
            pcm.flac(path, cancel)?;
        }
        return Ok(encode_time);
    }
    if sample.is_none()
        && options.automatic()
        && source.can_copy_directly(input)
        && fs::metadata(input)?.len() <= MAX_TEXTURE
    {
        let started = Instant::now();
        transfer(input, &mut File::create(output)?, cancel, |fraction| {
            report("Copying the source MP4", 0.06 + fraction * 0.54)
        })?;
        return Ok(started.elapsed());
    }
    let mut process = ffmpeg();
    process.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-n"]);
    let start = options.start.unwrap_or(0.0);
    if start > 0.0 {
        process.args(["-ss", &start.to_string()]);
    }
    if let Some(plan) = &stabilization {
        stabilization::configure(&mut process);
        process.args(["-t", &plan.length.to_string()]);
    } else if options.retimed() && let Some(end) = options.end {
        process.args(["-t", &(end - start).to_string()]);
    }
    process.arg("-i").arg(input).args([
        "-map",
        &format!("0:{}", source.video.index),
        "-map_metadata",
        "-1",
        "-map_chapters",
        "-1",
    ]);
    if let Some((start, length)) = sample {
        process.args(["-ss", &start.to_string(), "-t", &length.to_string()]);
    } else if !options.retimed() && let Some(end) = options.end {
        process.args(["-t", &(end - start).to_string()]);
    }
    if options.codec == Codec::Copy {
        process.args(["-c:v", "copy"]);
    } else {
        let mut filters =
            options.picture_filters(source, options.fps.map(|fps| format!("fps={fps}")));
        if let Some(pass) = &pass {
            filters.insert(0, pass.filter.clone());
        }
        let format = pixel_format(options.device, options.ten_bit);
        filters.push(format!("format={format}"));
        options.color.metadata(&source.video, &mut filters);
        process.args(["-pix_fmt", format]);
        process.args(["-vf", &filters.join(",")]);
        if options.retimed() && options.fps.is_none() {
            // setpts moves frame timestamps but leaves packet durations at source speed.
            // Retain distinct PTS/DTS for reordered frames and scale the final sample too.
            process.args([
                "-fps_mode", "vfr", "-enc_time_base", "filter", "-bsf:v",
                &format!("setts=pts=PTS:dts=DTS:duration=DURATION/{}", options.playback_rate()),
            ]);
        }
        options.append_encoder(&mut process);
        options.append_advanced(&mut process);
    }
    if options.codec == Codec::Hevc
        || options.codec == Codec::Copy && source.video.codec_name == "hevc"
    {
        process.args(["-tag:v", "hvc1"]);
    }
    if let Some(track) = track.filter(|_| options.audio != Audio::Mute) {
        process.args(["-map", &format!("0:{}", track.index)]);
        if options.audio == Audio::Copy
            || options.audio == Audio::Auto
                && options.codec == Codec::Copy
                && track.codec_name == "aac"
                && options.channels == Channels::Auto
                && options.sample_rate == AudioRate::Auto
                && options.audio_bitrate.is_none()
        {
            process.args(["-c:a", "copy"]);
        } else {
            if options.retimed() {
                let mut filters = format!("aresample=async=1:first_pts=0,{}", framing::tempo(options.playback_rate()));
                if let Some(length) = options.clip_length(source) {
                    filters.push_str(&format!(",apad,atrim=duration={length}"));
                }
                process.args(["-af", &filters]);
            }
            if options.channels != Channels::Auto {
                process.args([
                    "-ac",
                    if options.channels == Channels::Mono {
                        "1"
                    } else {
                        "2"
                    },
                ]);
            }
            if options.sample_rate != AudioRate::Auto {
                process.args([
                    "-ar",
                    if options.sample_rate == AudioRate::Cd {
                        "44100"
                    } else {
                        "48000"
                    },
                ]);
            }
            process.args([
                "-c:a",
                "aac",
                "-aac_coder",
                AAC_CODER,
                "-b:a",
                &format!("{}k", options.audio_bitrate.unwrap_or(192)),
            ]);
        }
    } else {
        process.arg("-an");
    }
    if !options.standard_mp4 {
        process.args(["-movflags", "+faststart"]);
    }
    process
        .args(["-progress", "pipe:1", "-nostats"])
        .arg(output);
    let title = if options.codec == Codec::Copy {
        "Packaging the source video".into()
    } else {
        format!(
            "Encoding {} with {}",
            options.codec.actual().label(),
            options.device.label()
        )
    };
    report(&title, 0.06);
    let started = Instant::now();
    run(process, cancel, None, |progress| {
        if let Some((time, length)) = progress
            .strip_prefix("out_time_us=")
            .and_then(positive_number)
            .zip(if options.retimed() { options.clip_length(source) } else { options.end.or(source.seconds).map(|end| end - start) })
        {
            let fraction = (time / 1_000_000.0 / length).clamp(0.0, 1.0);
            report(&title, 0.06 + fraction as f32 * 0.55);
        }
    })?;
    Ok(started.elapsed())
}

fn transfer(
    input: &Path,
    output: &mut File,
    cancel: &AtomicBool,
    mut progress: impl FnMut(f32),
) -> Result<()> {
    let mut file = File::open(input)?;
    let size = file.metadata()?.len().max(1);
    let mut buffer = vec![0; 1024 * 1024];
    let mut total = 0;
    loop {
        check_cancel(cancel)?;
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        output.write_all(&buffer[..read])?;
        total += read as u64;
        progress(total as f32 / size as f32);
    }
    Ok(())
}

/// Encodes the picture of a clip, without separate sound.
pub(crate) fn encode_plain(
    input: &Path,
    output: &Path,
    source: &Source,
    options: &Encode,
    cancel: &AtomicBool,
    report: &mut impl FnMut(&str, f32),
) -> Result<()> {
    encode_with_layers(input, output, source, options, None, cancel, report)
}

pub(crate) fn texture(
    video: &Path,
    file: &Path,
    width: u32,
    height: u32,
    cancel: &AtomicBool,
    report: &mut impl FnMut(&str, f32),
) -> Result<()> {
    let size = fs::metadata(video)?.len();
    ensure!(
        (1..=MAX_TEXTURE).contains(&size),
        "The prepared MP4 must be smaller than 2 GB."
    );
    let mut header = [0; 91];
    header[..9].copy_from_slice(b"TEXV0005\0");
    header[9..18].copy_from_slice(b"TEXI0001\0");
    header[46..55].copy_from_slice(b"TEXB0004\0");
    for (offset, number) in [
        (22, 0x22),
        (26, width),
        (30, height),
        (34, width),
        (38, height),
        (55, 1),
        (59, u32::MAX),
        (67, 1),
        (71, width),
        (75, height),
        (87, size as u32),
    ] {
        header[offset..offset + 4].copy_from_slice(&number.to_le_bytes());
    }
    let mut output = File::create(file)?;
    output.write_all(&header)?;
    transfer(video, &mut output, cancel, |fraction| {
        report(
            "Writing Wallpaper Engine video texture",
            0.64 + fraction * 0.24,
        )
    })
}

#[derive(Debug, PartialEq, Clone)]
pub struct ThumbnailPlan {
    image: Option<PathBuf>,
    seek: f64,
    clip_start: f64,
    filters: Vec<String>,
    animation: Option<(f64, u32)>,
    rate: f64,
    stabilization: Option<stabilization::Plan>,
}

impl Encode {
    pub fn clip_length(&self, source: &Source) -> Option<f64> {
        self.source_clip_length(source).map(|length| length / self.playback_rate())
    }

    pub fn source_clip_length(&self, source: &Source) -> Option<f64> {
        let duration = source.video.seconds()
            .or_else(|| if self.retimed() { looping::tagged_duration(&source.video) } else { None })
            .or(source.seconds);
        if self.codec == Codec::Copy {
            return duration;
        }
        self.end
            .or(duration)
            .map(|end| end.min(duration.unwrap_or(end)) - self.start.unwrap_or_default())
    }

    pub fn thumbnail_plan(&self, source: &Source) -> Result<ThumbnailPlan> {
        if self.thumbnail_mode == ThumbnailMode::Custom {
            let path = self
                .thumbnail_image
                .as_ref()
                .context("Choose a custom thumbnail image.")?;
            ensure!(path.is_file(), "The custom thumbnail image is missing.");
            return Ok(ThumbnailPlan {
                image: Some(path.clone()),
                seek: 0.0,
                clip_start: 0.0,
                filters: vec![],
                animation: None,
                rate: 1.0,
                stabilization: None,
            });
        }
        self.validate_framing(source)?;
        let length = self.clip_length(source);
        let requested = self.thumbnail.unwrap_or_default();
        ensure!(
            requested.is_finite()
                && requested >= 0.0
                && length.is_none_or(|len| len > 0.0 && requested <= len + 0.05),
            "Thumbnail time must fall inside the output clip."
        );
        let step = source.video.fps().map_or(0.25, |fps| 1.0 / fps) / self.playback_rate();
        let offset = length.map_or(requested, |len| requested.min((len - step).max(0.0)));
        let duration = if self.thumbnail_mode == ThumbnailMode::Gif {
            let seconds = self.gif_duration.unwrap_or(3.0);
            ensure!(
                (0.2..=10.0).contains(&seconds),
                "Choose a GIF length from 0.2 to 10 seconds."
            );
            let available = length.map_or(seconds, |len| seconds.min(len - offset));
            ensure!(
                available >= 0.19999,
                "Choose an earlier GIF start with at least 0.2 seconds left."
            );
            Some(available)
        } else {
            None
        };
        let copy = self.codec == Codec::Copy;
        let clip_start = if copy {
            0.0
        } else {
            self.start.unwrap_or_default()
        };
        let mut gif = duration
            .map(|seconds| self.gif.filters(seconds))
            .transpose()?
            .unwrap_or_default()
            .into_iter();
        let sample = gif.next();
        let mut filters = if copy {
            sample.into_iter().collect::<Vec<_>>()
        } else {
            self.validate_picture(source)?;
            self.picture_filters(source, sample)
        };
        filters.extend(gif);
        Ok(ThumbnailPlan {
            image: None,
            seek: offset * self.playback_rate() + clip_start,
            clip_start,
            filters,
            animation: duration.map(|seconds| (seconds, self.gif.fps)),
            rate: self.playback_rate(),
            stabilization: stabilization::Plan::new(self, source)?,
        })
    }
}

impl ThumbnailPlan {
    pub fn filename(&self) -> &'static str {
        if self.animation.is_some() {
            "preview.gif"
        } else {
            "preview.jpg"
        }
    }

    pub fn render(&self, video: &Path, folder: &Path, cancel: &AtomicBool) -> Result<()> {
        self.render_at_size(video, folder, cancel, 512)
    }

    pub(crate) fn render_at_size(
        &self, video: &Path, folder: &Path, cancel: &AtomicBool, size: u32,
    ) -> Result<()> {
        let output = folder.join(self.filename());
        self.capture(video, &output, cancel, false, size)?;
        // Container duration can include audio beyond the last decodable video frame.
        if self.animation.is_none() && self.seek > self.clip_start && !output.is_file() {
            self.capture(video, &output, cancel, true, size)?;
        }
        ensure!(
            output.metadata().is_ok_and(|info| info.len() > 0),
            "No thumbnail found. Choose an earlier time or a different image."
        );
        Ok(())
    }
    fn capture(
        &self,
        video: &Path,
        output: &Path,
        cancel: &AtomicBool,
        previous: bool,
        size: u32,
    ) -> Result<()> {
        let mut process = ffmpeg();
        process.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-n"]);
        let seek = if previous {
            (self.seek - 1.0).max(self.clip_start)
        } else {
            self.seek
        };
        let pass = self.stabilization.as_ref().map(|plan| plan.prepare(video, cancel)).transpose()?;
        let input_seek = self.stabilization.as_ref().map_or(seek, |plan| plan.start);
        if input_seek > 0.0 {
            process.args(["-ss", &input_seek.to_string()]);
        }
        if let Some(plan) = &self.stabilization {
            stabilization::configure(&mut process);
            process.args(["-t", &plan.length.to_string()]);
        } else if previous {
            process.args(["-t", &format!("{:.6}", self.seek - seek)]);
        } else if let Some((seconds, _)) = self.animation {
            process.args(["-t", &format!("{:.6}", seconds * self.rate)]);
        }
        if self.image.is_some() {
            process.args(["-f", "image2", "-pattern_type", "none"]);
        }
        process
            .arg("-i")
            .arg(self.image.as_deref().unwrap_or(video))
            .args(["-map", "0:V:0", "-an", "-map_metadata", "-1"]);
        let mut filters = self.filters.clone();
        if let Some(pass) = &pass {
            let start = seek - input_seek;
            let mut trim = format!("trim=start={start}");
            if previous {
                trim.push_str(&format!(":end={}", self.seek - input_seek));
            } else if let Some((seconds, _)) = self.animation {
                trim.push_str(&format!(":duration={}", seconds * self.rate));
            }
            filters.splice(0..0, [pass.filter.clone(), trim, "setpts=PTS-STARTPTS".into()]);
        }
        if let Some((_, fps)) = self.animation {
            let delay = (100.0 / fps as f64).round() as u32;
            process.args([
                "-fps_mode",
                "passthrough",
                "-enc_time_base",
                "1:100",
                "-loop",
                "0",
                "-final_delay",
                &delay.to_string(),
            ]);
        } else {
            // Convert video levels to full range before handing the pixels to MJPEG.
            filters.push(format!(
                "scale={size}:{size}:force_original_aspect_ratio=decrease:out_range=full,format=yuvj420p"
            ));
            if previous {
                filters.push("reverse".into());
            }
            process.args([
                "-color_range",
                "pc",
                "-frames:v",
                "1",
                "-q:v",
                "3",
                "-update",
                "1",
            ]);
        }
        process.args(["-vf", &filters.join(",")]).arg(output);
        run(process, cancel, Some(Duration::from_secs(120)), |_| {})?;
        Ok(())
    }
}

pub fn prepare_layers(
    mp4: &Path,
    ready: &Source,
    folder: &Path,
    stage: &Path,
    kit: &Kit,
    cancel: &AtomicBool,
    report: &mut impl FnMut(&str, f32),
) -> Result<()> {
    // Keep the prepared MP4 intact. Only the sound layer should play audio.
    let mut texture_input = mp4.to_owned();
    if kit.has_audio_layer() && !ready.audio.is_empty() {
        report("Preparing the wallpaper sound layer", 0.62);
        texture_input = stage.join("silent.mp4");
        let audio = folder.join(project::AUDIO_FILE);
        fs::create_dir_all(audio.parent().unwrap())?;
        let mut process = ffmpeg();
        process
            .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-n", "-i"])
            .arg(mp4)
            .args(["-map", "0:V:0", "-c:v", "copy", "-an"])
            .arg(&texture_input);
        if !audio.is_file() {
            process.args(["-map", "0:a:0", "-vn", "-c:a", "flac", "-ac", "2"]);
            if let Some(duration) = ready.video.seconds() {
                process.args([
                    "-af",
                    "aresample=async=1:first_pts=0,apad",
                    "-t",
                    &duration.to_string(),
                ]);
            }
            process.arg(audio);
        }
        run(process, cancel, None, |_| {}).context("Preparing the wallpaper sound layer")?;
    }
    texture(
        &texture_input,
        &folder.join("materials/wallpaper_video.tex"),
        ready.video.width,
        ready.video.height,
        cancel,
        report,
    )?;
    Ok(())
}

pub fn build(
    input: &Path,
    destination: &Path,
    kit: &Kit,
    control: bool,
    options: &Encode,
    values: &Values,
    cancel: &AtomicBool,
    report: impl FnMut(&str, f32),
) -> Result<BuiltProject> {
    build_with_safe_area(input, destination, kit, control, options, values, None, cancel, report)
}

pub fn build_with_safe_area(
    input: &Path,
    destination: &Path,
    kit: &Kit,
    control: bool,
    options: &Encode,
    values: &Values,
    safe: Option<[f32; 4]>,
    cancel: &AtomicBool,
    report: impl FnMut(&str, f32),
) -> Result<BuiltProject> {
    build_project(input, destination, kit, control, options, values, safe, None, cancel, report)
}

pub struct BatchOutput<'a> {
    pub name: &'a str,
    pub size: (u32, u32),
    pub video_budget: Option<u64>,
}

pub fn build_batch(
    input: &Path,
    destination: &Path,
    kit: &Kit,
    control: bool,
    options: &Encode,
    values: &Values,
    output: BatchOutput<'_>,
    cancel: &AtomicBool,
    report: impl FnMut(&str, f32),
) -> Result<BuiltProject> {
    build_project(input, destination, kit, control, options, values, None, Some(output), cancel, report)
}

fn build_project(
    input: &Path,
    destination: &Path,
    kit: &Kit,
    control: bool,
    options: &Encode,
    values: &Values,
    safe: Option<[f32; 4]>,
    output: Option<BatchOutput<'_>>,
    cancel: &AtomicBool,
    mut report: impl FnMut(&str, f32),
) -> Result<BuiltProject> {
    let source_kit = kit;
    let mut composed = kit.clone();
    kit.composition.ensure_writable()?;
    kit.composition.apply(&mut composed.data);
    if let Some(insets) = safe {
        crate::monitors::apply_safe_frame(&mut composed, insets)?;
    }
    let kit = &composed;
    let compatibility = project::performance::check_kit(source_kit);
    ensure!(compatibility.errors.is_empty(), "{}", compatibility.errors.join("\n"));
    report("Reading video details", 0.02);
    let source = probe(input, cancel)?;
    let stage = tempfile::Builder::new()
        .prefix(".wallpaper-creator-")
        .tempdir_in(destination)
        .with_context(|| format!("Creating a temporary project in {}", destination.display()))?;
    let folder = stage.path().join("project");
    fs::create_dir_all(folder.join("materials"))?;
    let batch_budget = output.as_ref().and_then(|output| output.video_budget);
    let target_plan = options.target_size_mb
        .map(|target| performance::target_plan(options, &source, target, batch_budget))
        .transpose()?;
    let options = target_plan.as_ref().map_or(options, |(options, _)| options);
    options.validate(&source)?;
    report("Creating the thumbnail", 0.04);
    let thumbnail = options.thumbnail_plan(&source)?;
    thumbnail.render(input, &folder, cancel)?;
    let mp4 = folder.join("materials/wallpaper_video.mp4");
    let lossless_audio = kit
        .has_audio_layer()
        .then(|| folder.join(project::AUDIO_FILE));
    encode_with_layers(
        input,
        &mp4,
        &source,
        options,
        lossless_audio.as_deref(),
        cancel,
        &mut report,
    )?;
    let bytes = fs::metadata(&mp4)?.len();
    if let Some((_, budget)) = &target_plan {
        performance::check_target_size(bytes, *budget, options.bitrate.unwrap())?;
    }
    performance::check_mp4_size(bytes, options.mp4_budget_mb, batch_budget)?;
    let ready = probe(&mp4, cancel)?;
    if let Some(output) = &output {
        ensure!(
            (ready.video.width, ready.video.height) == output.size,
            "The encoded dimensions do not match the batch output."
        );

    }
    if let Some(plan) = LoopPlan::new(options, &source)? {
        ensure!(
            ready.video.nb_frames.parse::<u64>().ok() == Some(plan.frames())
                && ready.video.seconds().is_some_and(|duration| {
                    (duration - plan.duration()).abs() < 0.5 / plan.timing.fps
                }),
            "The encoded frame count or duration does not match the loop."
        );
    }
    if options.ten_bit {
        ensure!(
            matches!(ready.video.pix_fmt.as_str(), "yuv420p10le" | "p010le"),
            "The selected encoder did not output 10-bit video. Try CPU encoding or disable 10-bit output."
        );
    }
    prepare_layers(
        &mp4,
        &ready,
        &folder,
        stage.path(),
        kit,
        cancel,
        &mut report,
    )?;
    let title = if options.title.trim().is_empty() {
        input
            .file_stem()
            .and_then(OsStr::to_str)
            .unwrap_or("My wallpaper")
    } else {
        options.title.trim()
    };
    let metadata = project::new_scene(
        &folder,
        title,
        ready.video.width,
        ready.video.height,
        thumbnail.filename(),
        control,
    )?;
    report("Installing wallpaper features", 0.95);
    project::install_generated(&metadata, source_kit, kit, control)?;
    let values = values
        .iter()
        .filter(|(key, _)| {
            project::clocks::shareable_key(key)
                && (!source_kit.specs().contains_key(*key) || kit.specs().contains_key(*key))
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    project::edit(&metadata, kit, &values)?;
    project::performance::apply_staged(&folder, kit, &options.performance)?;
    project::prune_generated(&metadata, source_kit)?;
    let compatibility = project::performance::check_project(&metadata);
    ensure!(compatibility.errors.is_empty(), "{}", compatibility.errors.join("\n"));
    check_cancel(cancel)?;
    if let Some(output) = output {
        let mut built = BuiltProject::open(metadata, kit)?;
        check_cancel(cancel)?;
        let target = destination.join(output.name);
        ensure!(!target.try_exists()?, "The reserved folder already exists: {}", target.display());
        fs::rename(&folder, &target).with_context(|| format!("Saving {}", target.display()))?;
        built.path = target.join("project.json");
        built.preview = target.join(thumbnail.filename());
        return Ok(built);
    }
    let folder = project::publish(&folder, destination, title)?;
    BuiltProject::open(folder.join("project.json"), kit)
}
