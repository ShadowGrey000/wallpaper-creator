//! Shared local video-analysis primitives for Guide 17 (17.05–17.08).
//!
//! Every analysis prototype operates on short temporary scratch clips or
//! in-memory synthetic frames, tracks processing time and peak working memory,
//! supports cooperative cancellation via `AtomicBool`, preserves original
//! sources read-only, and explicitly labels whether a deterministic local
//! baseline prototype or a neural model ran.

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::Path,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BackendKind {
    /// Deterministic local Rust/FFmpeg prototype (no neural weights bundled).
    BaselinePrototype,
    /// Local neural inference runtime with licensed model weights.
    NeuralModel,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModelCandidate {
    pub name: String,
    pub license: String,
    pub commercial_ok: bool,
    pub runtime_requirement: String,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AnalysisMetrics {
    pub backend_kind: BackendKind,
    pub backend_label: String,
    pub processing_time_micros: u128,
    pub peak_memory_bytes: usize,
    pub frames_processed: usize,
    pub cancelled: bool,
    pub source_preserved: bool,
}

#[derive(Debug, Default, Clone)]
pub struct PeakMemoryTracker {
    current: usize,
    peak: usize,
}

impl PeakMemoryTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn alloc(&mut self, bytes: usize) {
        self.current = self.current.saturating_add(bytes);
        if self.current > self.peak {
            self.peak = self.current;
        }
    }

    pub fn free(&mut self, bytes: usize) {
        self.current = self.current.saturating_sub(bytes);
    }

    pub fn record_snapshot(&mut self, bytes: usize) {
        if bytes > self.peak {
            self.peak = bytes;
        }
    }

    pub fn peak_bytes(&self) -> usize {
        self.peak
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbFrame {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl RgbFrame {
    pub fn new_solid(width: u32, height: u32, rgb: [u8; 3]) -> Self {
        let mut data = vec![0u8; (width as usize) * (height as usize) * 3];
        for px in data.as_chunks_mut::<3>().0 {
            px.copy_from_slice(&rgb);
        }
        Self {
            width,
            height,
            data,
        }
    }

    pub fn byte_len(&self) -> usize {
        self.data.len()
    }

    #[inline]
    pub fn get_rgb(&self, x: u32, y: u32) -> [u8; 3] {
        let x = x.min(self.width.saturating_sub(1)) as usize;
        let y = y.min(self.height.saturating_sub(1)) as usize;
        let idx = (y * self.width as usize + x) * 3;
        [self.data[idx], self.data[idx + 1], self.data[idx + 2]]
    }

    #[inline]
    pub fn set_rgb(&mut self, x: u32, y: u32, rgb: [u8; 3]) {
        if x < self.width && y < self.height {
            let idx = (y as usize * self.width as usize + x as usize) * 3;
            self.data[idx] = rgb[0];
            self.data[idx + 1] = rgb[1];
            self.data[idx + 2] = rgb[2];
        }
    }

    pub fn fill_rect(&mut self, x0: u32, y0: u32, x1: u32, y1: u32, rgb: [u8; 3]) {
        let max_x = x1.min(self.width);
        let max_y = y1.min(self.height);
        for y in y0.min(max_y)..max_y {
            for x in x0.min(max_x)..max_x {
                self.set_rgb(x, y, rgb);
            }
        }
    }

    pub fn luma_at(&self, x: u32, y: u32) -> f32 {
        let [r, g, b] = self.get_rgb(x, y);
        0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32
    }

    pub fn to_luma(&self) -> Vec<f32> {
        let mut out = Vec::with_capacity((self.width as usize) * (self.height as usize));
        for px in self.data.as_chunks::<3>().0 {
            out.push(0.2126 * px[0] as f32 + 0.7152 * px[1] as f32 + 0.0722 * px[2] as f32);
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaFrame {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl RgbaFrame {
    pub fn from_rgb_and_alpha(rgb: &RgbFrame, alpha: &[u8]) -> Self {
        let pixels = (rgb.width as usize) * (rgb.height as usize);
        let mut data = vec![0u8; pixels * 4];
        for i in 0..pixels {
            data[i * 4] = rgb.data[i * 3];
            data[i * 4 + 1] = rgb.data[i * 3 + 1];
            data[i * 4 + 2] = rgb.data[i * 3 + 2];
            data[i * 4 + 3] = alpha.get(i).copied().unwrap_or(255);
        }
        Self {
            width: rgb.width,
            height: rgb.height,
            data,
        }
    }

    pub fn byte_len(&self) -> usize {
        self.data.len()
    }
}

/// Computes normalized frame-to-frame difference in `[0.0, 1.0]` and flags a scene cut.
pub fn is_scene_cut(prev: &RgbFrame, curr: &RgbFrame, threshold: f32) -> (bool, f32) {
    if prev.width != curr.width || prev.height != curr.height || prev.data.is_empty() {
        return (true, 1.0);
    }
    let mut sum_diff: u64 = 0;
    let mut hist_a = [0u32; 16];
    let mut hist_b = [0u32; 16];
    let pixels = (prev.width as usize) * (prev.height as usize);
    for i in 0..pixels {
        let base = i * 3;
        let dr = prev.data[base].abs_diff(curr.data[base]) as u64;
        let dg = prev.data[base + 1].abs_diff(curr.data[base + 1]) as u64;
        let db = prev.data[base + 2].abs_diff(curr.data[base + 2]) as u64;
        sum_diff += dr + dg + db;
        let la = ((prev.data[base] as u16 + prev.data[base + 1] as u16 + prev.data[base + 2] as u16)
            / 3) as usize
            >> 4;
        let lb = ((curr.data[base] as u16 + curr.data[base + 1] as u16 + curr.data[base + 2] as u16)
            / 3) as usize
            >> 4;
        hist_a[la.min(15)] += 1;
        hist_b[lb.min(15)] += 1;
    }
    let mad = sum_diff as f32 / (pixels as f32 * 3.0 * 255.0);
    let hist_l1: f32 = hist_a
        .iter()
        .zip(hist_b.iter())
        .map(|(a, b)| a.abs_diff(*b) as f32)
        .sum::<f32>()
        / (2.0 * pixels as f32);
    let score = (0.55 * mad + 0.45 * hist_l1).clamp(0.0, 1.0);
    (score >= threshold, score)
}

pub fn check_cancelled(cancel: &AtomicBool) -> bool {
    cancel.load(Ordering::Relaxed)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFingerprint {
    pub len: u64,
    pub sha256_hex: String,
}

pub fn fingerprint_file(path: &Path) -> Result<FileFingerprint> {
    let bytes = fs::read(path).with_context(|| format!("Failed to read {}", path.display()))?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    Ok(FileFingerprint {
        len: bytes.len() as u64,
        sha256_hex: hex,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VideoProbeStats {
    pub width: u32,
    pub height: u32,
    pub duration_secs: f64,
    pub frame_count: u64,
    pub pix_fmt: String,
    pub codec_name: String,
    pub has_alpha: bool,
}

pub fn probe_video_stats(path: &Path) -> Result<VideoProbeStats> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-count_frames",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height,pix_fmt,codec_name,nb_read_frames,duration:stream_tags=alpha_mode:format=duration",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .context("Failed to execute ffprobe")?;
    if !output.status.success() {
        bail!(
            "ffprobe failed for {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let parsed: serde_json::Value =
        serde_json::from_slice(&output.stdout).context("Invalid ffprobe JSON output")?;
    let stream = parsed["streams"]
        .as_array()
        .and_then(|arr| arr.first())
        .ok_or_else(|| anyhow!("No video stream found in {}", path.display()))?;
    let width = stream["width"].as_u64().unwrap_or(0) as u32;
    let height = stream["height"].as_u64().unwrap_or(0) as u32;
    let pix_fmt = stream["pix_fmt"].as_str().unwrap_or_default().to_string();
    let codec_name = stream["codec_name"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let frame_count = stream["nb_read_frames"]
        .as_str()
        .and_then(|v| v.parse::<u64>().ok())
        .or_else(|| stream["nb_read_frames"].as_u64())
        .unwrap_or(0);
    let duration_secs = stream["duration"]
        .as_str()
        .and_then(|v| v.parse::<f64>().ok())
        .or_else(|| {
            parsed["format"]["duration"]
                .as_str()
                .and_then(|v| v.parse::<f64>().ok())
        })
        .unwrap_or(0.0);
    let alpha_mode = stream["tags"]["alpha_mode"]
        .as_str()
        .is_some_and(|v| v == "1");
    let has_alpha = pix_fmt_has_alpha(&pix_fmt) || alpha_mode;
    let effective_pix_fmt = if alpha_mode && !pix_fmt_has_alpha(&pix_fmt) {
        format!("{pix_fmt}+alpha_mode=1")
    } else {
        pix_fmt
    };
    Ok(VideoProbeStats {
        width,
        height,
        duration_secs,
        frame_count,
        pix_fmt: effective_pix_fmt,
        codec_name,
        has_alpha,
    })
}

pub fn pix_fmt_has_alpha(pix_fmt: &str) -> bool {
    let lower = pix_fmt.to_ascii_lowercase();
    lower.contains("alpha_mode=1")
        || lower.contains("yuva")
        || lower.contains("rgba")
        || lower.contains("bgra")
        || lower.contains("argb")
        || lower.contains("abgr")
        || lower.contains("gbrap")
        || lower.contains("ya8")
        || lower.contains("ya16")
}

pub fn encode_rgb_frames_to_mp4(frames: &[RgbFrame], fps: u32, output: &Path) -> Result<()> {
    if frames.is_empty() {
        bail!("Cannot encode an empty frame sequence");
    }
    let width = frames[0].width;
    let height = frames[0].height;
    let mut raw = Vec::with_capacity(frames.len() * frames[0].data.len());
    for frame in frames {
        if frame.width != width || frame.height != height {
            bail!("Inconsistent frame dimensions in RGB sequence");
        }
        raw.extend_from_slice(&frame.data);
    }
    let raw_path = output.with_extension("rgb24.raw");
    fs::write(&raw_path, &raw)?;
    let status = Command::new("ffmpeg")
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-s",
            &format!("{width}x{height}"),
            "-r",
            &fps.to_string(),
            "-i",
        ])
        .arg(&raw_path)
        .args([
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "18",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(output)
        .output()
        .context("Failed to run ffmpeg for RGB->MP4 scratch clip")?;
    let _ = fs::remove_file(&raw_path);
    if !status.status.success() {
        bail!(
            "ffmpeg RGB->MP4 failed: {}",
            String::from_utf8_lossy(&status.stderr)
        );
    }
    Ok(())
}

pub fn encode_rgba_frames_to_webm_alpha(
    frames: &[RgbaFrame],
    fps: u32,
    output: &Path,
) -> Result<()> {
    if frames.is_empty() {
        bail!("Cannot encode an empty RGBA sequence");
    }
    let width = frames[0].width;
    let height = frames[0].height;
    let mut raw = Vec::with_capacity(frames.len() * frames[0].data.len());
    for frame in frames {
        if frame.width != width || frame.height != height {
            bail!("Inconsistent frame dimensions in RGBA sequence");
        }
        raw.extend_from_slice(&frame.data);
    }
    let raw_path = output.with_extension("rgba.raw");
    fs::write(&raw_path, &raw)?;
    let status = Command::new("ffmpeg")
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            &format!("{width}x{height}"),
            "-r",
            &fps.to_string(),
            "-i",
        ])
        .arg(&raw_path)
        .args([
            "-c:v",
            "libvpx-vp9",
            "-deadline",
            "realtime",
            "-cpu-used",
            "8",
            "-pix_fmt",
            "yuva420p",
            "-auto-alt-ref",
            "0",
        ])
        .arg(output)
        .output()
        .context("Failed to run ffmpeg for RGBA->WebM alpha scratch clip")?;
    let _ = fs::remove_file(&raw_path);
    if !status.status.success() {
        bail!(
            "ffmpeg RGBA->WebM alpha failed: {}",
            String::from_utf8_lossy(&status.stderr)
        );
    }
    Ok(())
}

pub fn decode_video_to_rgb_frames(path: &Path, cancel: &AtomicBool) -> Result<Vec<RgbFrame>> {
    if check_cancelled(cancel) {
        return Ok(Vec::new());
    }
    let stats = probe_video_stats(path)?;
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .context("Failed to decode video via ffmpeg")?;
    if !output.status.success() {
        bail!(
            "ffmpeg decode failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let frame_bytes = (stats.width as usize) * (stats.height as usize) * 3;
    if frame_bytes == 0 {
        return Ok(Vec::new());
    }
    let mut frames = Vec::new();
    for chunk in output.stdout.chunks_exact(frame_bytes) {
        if check_cancelled(cancel) {
            break;
        }
        frames.push(RgbFrame {
            width: stats.width,
            height: stats.height,
            data: chunk.to_vec(),
        });
    }
    Ok(frames)
}

pub fn run_ffmpeg_lanczos_2x(
    input: &Path,
    output: &Path,
    cancel: &AtomicBool,
) -> Result<(u128, VideoProbeStats)> {
    if check_cancelled(cancel) {
        bail!("Cancelled before Lanczos encode");
    }
    let start = std::time::Instant::now();
    let status = Command::new("ffmpeg")
        .args(["-y", "-v", "error", "-i"])
        .arg(input)
        .args([
            "-vf",
            "scale=iw*2:ih*2:flags=lanczos",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "18",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(output)
        .output()
        .context("Failed to run FFmpeg Lanczos 2x baseline")?;
    let elapsed = start.elapsed().as_micros();
    if !status.status.success() {
        bail!(
            "FFmpeg Lanczos 2x failed: {}",
            String::from_utf8_lossy(&status.stderr)
        );
    }
    let stats = probe_video_stats(output)?;
    Ok((elapsed, stats))
}
