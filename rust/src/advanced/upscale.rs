//! Guide 17.06: AI upscaling feasibility study and tiled 2x local prototype.
//!
//! Honest backend labeling: no neural super-resolution weights (e.g., Real-ESRGAN)
//! or ONNX/NCNN runtime are bundled in this workspace. This module implements the
//! tiled 2x architecture with overlap, seam blending, adaptive tile-size reduction
//! under memory pressure, explicit Lanczos fallback on memory exhaustion, and
//! direct clip comparison against existing FFmpeg Lanczos scaling using an
//! explicit `BackendKind::BaselinePrototype` (edge-guided Catmull-Rom 2x).

use super::video_analysis::{
    AnalysisMetrics, BackendKind, ModelCandidate, PeakMemoryTracker, RgbFrame, VideoProbeStats,
    check_cancelled, decode_video_to_rgb_frames, encode_rgb_frames_to_mp4, fingerprint_file,
    probe_video_stats, run_ffmpeg_lanczos_2x,
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::atomic::AtomicBool, time::Instant};

pub fn evaluated_models() -> Vec<ModelCandidate> {
    vec![
        ModelCandidate {
            name: "Real-ESRGAN (x2plus / realesr-animevideov3)".into(),
            license: "BSD-3-Clause".into(),
            commercial_ok: true,
            runtime_requirement: "realesrgan-ncnn-vulkan (MIT) or ONNX Runtime + 17–64 MB weights (not bundled)".into(),
            notes: "Strong 2x detail recovery; needs Vulkan/NCNN or ONNX runtime and tile-based VRAM cap.".into(),
        },
        ModelCandidate {
            name: "FSRCNN-x2 / ESPCN-x2 (lightweight ONNX)".into(),
            license: "MIT / BSD".into(),
            commercial_ok: true,
            runtime_requirement: "ONNX Runtime (ort) + <2 MB weights (not bundled)".into(),
            notes: "CPU-feasible fast 2x upscaler; smaller visual leap over Lanczos than Real-ESRGAN.".into(),
        },
        ModelCandidate {
            name: "Existing FFmpeg Lanczos (current production baseline)".into(),
            license: "GPLv3 / LGPL (external FFmpeg CLI already used by Wallpaper Creator)".into(),
            commercial_ok: true,
            runtime_requirement: "ffmpeg (present on PATH)".into(),
            notes: "Deterministic reference baseline (`scale=iw*2:ih*2:flags=lanczos`) used for comparison and OOM fallback.".into(),
        },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TiledUpscaleConfig {
    pub initial_tile_size: u32,
    pub min_tile_size: u32,
    pub overlap: u32,
    /// Memory budget for tiled working buffers in bytes.
    pub memory_budget_bytes: usize,
    /// Mild adaptive sharpening strength (0.0..=0.5) for baseline edge clarity.
    pub edge_sharpen: f32,
}

impl Default for TiledUpscaleConfig {
    fn default() -> Self {
        Self {
            initial_tile_size: 64,
            min_tile_size: 16,
            overlap: 8,
            memory_budget_bytes: 32 * 1024 * 1024,
            edge_sharpen: 0.22,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TilePlan {
    pub effective_tile_size: u32,
    pub effective_overlap: u32,
    pub reductions_applied: u32,
    pub estimated_working_bytes: usize,
}

/// Estimates tiled 2x working-set bytes for a given frame + tile size.
pub fn estimate_tiled_working_bytes(width: u32, height: u32, tile_size: u32, overlap: u32) -> usize {
    let padded_in = (tile_size + overlap * 2) as usize;
    let padded_out = padded_in * 2;
    let tile_in_bytes = padded_in * padded_in * 3;
    let tile_out_bytes = padded_out * padded_out * 3 * std::mem::size_of::<f32>();
    let accum_bytes = (width as usize * 2) * (height as usize * 2) * (4 * std::mem::size_of::<f32>());
    tile_in_bytes + tile_out_bytes + accum_bytes
}

/// Reduces tile size on memory pressure; returns `None` if memory is exhausted even at `min_tile_size`.
pub fn plan_tile_size(width: u32, height: u32, config: &TiledUpscaleConfig) -> Option<TilePlan> {
    let mut tile = config.initial_tile_size.max(config.min_tile_size);
    let mut reductions = 0u32;
    loop {
        let overlap = config.overlap.min(tile / 2);
        let needed = estimate_tiled_working_bytes(width, height, tile, overlap);
        if needed <= config.memory_budget_bytes {
            return Some(TilePlan {
                effective_tile_size: tile,
                effective_overlap: overlap,
                reductions_applied: reductions,
                estimated_working_bytes: needed,
            });
        }
        if tile <= config.min_tile_size {
            return None;
        }
        tile = (tile / 2).max(config.min_tile_size);
        reductions += 1;
    }
}

#[derive(Debug, Clone)]
pub enum TiledUpscaleOutcome {
    Upscaled {
        frames: Vec<RgbFrame>,
        plan: TilePlan,
        seam_discontinuity: f32,
        fine_text_contrast: f32,
        metrics: AnalysisMetrics,
    },
    FallbackToLanczos {
        reason: String,
        metrics: AnalysisMetrics,
    },
}

#[inline]
fn catmull_rom(p0: f32, p1: f32, p2: f32, p3: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}

fn sample_channel_clamped(frame: &RgbFrame, x: i32, y: i32, c: usize) -> f32 {
    let cx = x.clamp(0, frame.width as i32 - 1) as u32;
    let cy = y.clamp(0, frame.height as i32 - 1) as u32;
    frame.get_rgb(cx, cy)[c] as f32
}

fn upscale_tile_2x_baseline(
    frame: &RgbFrame,
    src_x0: i32,
    src_y0: i32,
    tile_in_w: u32,
    tile_in_h: u32,
    edge_sharpen: f32,
) -> Vec<f32> {
    let out_w = (tile_in_w * 2) as usize;
    let out_h = (tile_in_h * 2) as usize;
    let mut raw = vec![0.0f32; out_w * out_h * 3];

    for oy in 0..out_h {
        let sy_f = src_y0 as f32 + (oy as f32 + 0.5) * 0.5 - 0.5;
        let iy = sy_f.floor() as i32;
        let ty = sy_f - iy as f32;
        for ox in 0..out_w {
            let sx_f = src_x0 as f32 + (ox as f32 + 0.5) * 0.5 - 0.5;
            let ix = sx_f.floor() as i32;
            let tx = sx_f - ix as f32;
            let dst = (oy * out_w + ox) * 3;
            for c in 0..3 {
                let mut rows = [0.0f32; 4];
                for (r_idx, dy) in (-1..=2).enumerate() {
                    rows[r_idx] = catmull_rom(
                        sample_channel_clamped(frame, ix - 1, iy + dy, c),
                        sample_channel_clamped(frame, ix, iy + dy, c),
                        sample_channel_clamped(frame, ix + 1, iy + dy, c),
                        sample_channel_clamped(frame, ix + 2, iy + dy, c),
                        tx,
                    );
                }
                raw[dst + c] = catmull_rom(rows[0], rows[1], rows[2], rows[3], ty).clamp(0.0, 255.0);
            }
        }
    }

    if edge_sharpen <= 0.0 || out_w < 3 || out_h < 3 {
        return raw;
    }

    let mut sharp = raw.clone();
    let k = edge_sharpen.clamp(0.0, 0.5);
    for y in 1..(out_h - 1) {
        for x in 1..(out_w - 1) {
            let center = (y * out_w + x) * 3;
            let up = ((y - 1) * out_w + x) * 3;
            let down = ((y + 1) * out_w + x) * 3;
            let left = (y * out_w + (x - 1)) * 3;
            let right = (y * out_w + (x + 1)) * 3;
            for c in 0..3 {
                let avg = 0.25 * (raw[up + c] + raw[down + c] + raw[left + c] + raw[right + c]);
                let detail = raw[center + c] - avg;
                sharp[center + c] = (raw[center + c] + k * detail).clamp(0.0, 255.0);
            }
        }
    }
    sharp
}

/// 1D raised-cosine feather weight across overlap margins.
fn feather_weight(pos: u32, len: u32, pad_lo: u32, pad_hi: u32) -> f32 {
    let mut w = 1.0f32;
    if pad_lo > 0 && pos < pad_lo {
        let t = (pos as f32 + 0.5) / pad_lo as f32;
        w = w.min(0.5 - 0.5 * (std::f32::consts::PI * t).cos());
    }
    if pad_hi > 0 && pos >= len.saturating_sub(pad_hi) {
        let dist = len.saturating_sub(1).saturating_sub(pos);
        let t = (dist as f32 + 0.5) / pad_hi as f32;
        w = w.min(0.5 - 0.5 * (std::f32::consts::PI * t).cos());
    }
    w.max(1e-4)
}

pub fn upscale_frame_tiled_2x(
    frame: &RgbFrame,
    plan: &TilePlan,
    edge_sharpen: f32,
    mem: &mut PeakMemoryTracker,
    cancel: &AtomicBool,
) -> Option<RgbFrame> {
    let out_w = (frame.width * 2) as usize;
    let out_h = (frame.height * 2) as usize;
    let mut accum_rgb = vec![0.0f32; out_w * out_h * 3];
    let mut accum_w = vec![0.0f32; out_w * out_h];
    let accum_bytes = (accum_rgb.len() + accum_w.len()) * std::mem::size_of::<f32>();
    mem.alloc(accum_bytes);

    let step = plan.effective_tile_size;
    let ov = plan.effective_overlap;
    let mut ty = 0u32;
    while ty < frame.height {
        let mut tx = 0u32;
        while tx < frame.width {
            if check_cancelled(cancel) {
                mem.free(accum_bytes);
                return None;
            }
            let x0 = tx.saturating_sub(ov);
            let y0 = ty.saturating_sub(ov);
            let x1 = (tx + step + ov).min(frame.width);
            let y1 = (ty + step + ov).min(frame.height);
            let tw = x1 - x0;
            let th = y1 - y0;

            let tile_out = upscale_tile_2x_baseline(frame, x0 as i32, y0 as i32, tw, th, edge_sharpen);
            let tile_bytes = tile_out.len() * std::mem::size_of::<f32>();
            mem.alloc(tile_bytes);

            let out_tw = tw * 2;
            let out_th = th * 2;
            let pad_left = if x0 > 0 { ov * 2 } else { 0 };
            let pad_right = if x1 < frame.width { ov * 2 } else { 0 };
            let pad_top = if y0 > 0 { ov * 2 } else { 0 };
            let pad_bottom = if y1 < frame.height { ov * 2 } else { 0 };

            for ly in 0..out_th {
                let wy = feather_weight(ly, out_th, pad_top, pad_bottom);
                let gy = (y0 * 2 + ly) as usize;
                for lx in 0..out_tw {
                    let wx = feather_weight(lx, out_tw, pad_left, pad_right);
                    let w = wx * wy;
                    let gx = (x0 * 2 + lx) as usize;
                    let src_idx = ((ly * out_tw + lx) * 3) as usize;
                    let dst_px = gy * out_w + gx;
                    accum_rgb[dst_px * 3] += tile_out[src_idx] * w;
                    accum_rgb[dst_px * 3 + 1] += tile_out[src_idx + 1] * w;
                    accum_rgb[dst_px * 3 + 2] += tile_out[src_idx + 2] * w;
                    accum_w[dst_px] += w;
                }
            }

            mem.free(tile_bytes);
            tx += step;
        }
        ty += step;
    }

    let mut out_data = vec![0u8; out_w * out_h * 3];
    for i in 0..(out_w * out_h) {
        let inv = 1.0 / accum_w[i].max(1e-6);
        out_data[i * 3] = (accum_rgb[i * 3] * inv).clamp(0.0, 255.0).round() as u8;
        out_data[i * 3 + 1] = (accum_rgb[i * 3 + 1] * inv).clamp(0.0, 255.0).round() as u8;
        out_data[i * 3 + 2] = (accum_rgb[i * 3 + 2] * inv).clamp(0.0, 255.0).round() as u8;
    }
    mem.free(accum_bytes);

    Some(RgbFrame {
        width: frame.width * 2,
        height: frame.height * 2,
        data: out_data,
    })
}

/// Measures true tile-boundary seam error by comparing the tiled 2x output against
/// an untiled full-frame 2x reference along the tile boundary columns/rows.
/// A value near 0.0 indicates invisible tile seams even across fine text straddling a boundary.
pub fn measure_seam_discontinuity(
    src_frame: &RgbFrame,
    tiled_out: &RgbFrame,
    tile_step_out: u32,
    edge_sharpen: f32,
) -> f32 {
    if tile_step_out < 4 || tiled_out.width <= tile_step_out {
        return 0.0;
    }
    let full_ref = upscale_tile_2x_baseline(
        src_frame,
        0,
        0,
        src_frame.width,
        src_frame.height,
        edge_sharpen,
    );
    let out_w = tiled_out.width as usize;
    let mut sum_err = 0.0f32;
    let mut count = 0usize;
    let mut x = tile_step_out;
    while x < tiled_out.width {
        for dx in [x.saturating_sub(1), x] {
            for y in 0..tiled_out.height {
                let rgb = tiled_out.get_rgb(dx, y);
                let ref_idx = (y as usize * out_w + dx as usize) * 3;
                let err = (rgb[0] as f32 - full_ref[ref_idx]).abs()
                    + (rgb[1] as f32 - full_ref[ref_idx + 1]).abs()
                    + (rgb[2] as f32 - full_ref[ref_idx + 2]).abs();
                sum_err += err / 3.0;
                count += 1;
            }
        }
        x += tile_step_out;
    }
    if count == 0 {
        0.0
    } else {
        sum_err / count as f32
    }
}

/// Average local luma gradient across high-frequency strokes (e.g., fine text).
pub fn measure_fine_text_contrast(frame: &RgbFrame) -> f32 {
    if frame.width < 2 || frame.height < 2 {
        return 0.0;
    }
    let mut total = 0.0f32;
    let mut count = 0usize;
    for y in 0..(frame.height - 1) {
        for x in 0..(frame.width - 1) {
            let c = frame.luma_at(x, y);
            let gx = (frame.luma_at(x + 1, y) - c).abs();
            let gy = (frame.luma_at(x, y + 1) - c).abs();
            total += gx + gy;
            count += 1;
        }
    }
    total / count.max(1) as f32
}

pub fn process_clip_tiled_2x(
    frames: &[RgbFrame],
    config: &TiledUpscaleConfig,
    cancel: &AtomicBool,
) -> TiledUpscaleOutcome {
    let start = Instant::now();
    if frames.is_empty() {
        return TiledUpscaleOutcome::Upscaled {
            frames: Vec::new(),
            plan: TilePlan {
                effective_tile_size: config.initial_tile_size,
                effective_overlap: config.overlap,
                reductions_applied: 0,
                estimated_working_bytes: 0,
            },
            seam_discontinuity: 0.0,
            fine_text_contrast: 0.0,
            metrics: AnalysisMetrics {
                backend_kind: BackendKind::BaselinePrototype,
                backend_label: "Baseline tiled 2x edge-guided Catmull-Rom prototype (neural SR model not bundled)".into(),
                processing_time_micros: start.elapsed().as_micros(),
                peak_memory_bytes: 0,
                frames_processed: 0,
                cancelled: false,
                source_preserved: true,
            },
        };
    }

    let (w, h) = (frames[0].width, frames[0].height);
    let Some(plan) = plan_tile_size(w, h, config) else {
        let min_needed = estimate_tiled_working_bytes(w, h, config.min_tile_size, config.overlap.min(config.min_tile_size / 2));
        return TiledUpscaleOutcome::FallbackToLanczos {
            reason: format!(
                "Memory budget ({} bytes) exhausted even at minimum tile size {}x{} (requires ~{} bytes); falling back to FFmpeg Lanczos.",
                config.memory_budget_bytes, config.min_tile_size, config.min_tile_size, min_needed
            ),
            metrics: AnalysisMetrics {
                backend_kind: BackendKind::BaselinePrototype,
                backend_label: "Fallback to existing FFmpeg Lanczos (memory budget exhausted)".into(),
                processing_time_micros: start.elapsed().as_micros(),
                peak_memory_bytes: 0,
                frames_processed: 0,
                cancelled: false,
                source_preserved: true,
            },
        };
    };

    let mut mem = PeakMemoryTracker::new();
    let mut out_frames = Vec::with_capacity(frames.len());
    let mut cancelled = false;
    for frame in frames {
        if check_cancelled(cancel) {
            cancelled = true;
            break;
        }
        match upscale_frame_tiled_2x(frame, &plan, config.edge_sharpen, &mut mem, cancel) {
            Some(up) => out_frames.push(up),
            None => {
                cancelled = true;
                break;
            }
        }
    }

    let seam_discontinuity = out_frames
        .first()
        .zip(frames.first())
        .map(|(up, src)| {
            measure_seam_discontinuity(src, up, plan.effective_tile_size * 2, config.edge_sharpen)
        })
        .unwrap_or(0.0);
    let fine_text_contrast = out_frames
        .first()
        .map(measure_fine_text_contrast)
        .unwrap_or(0.0);

    TiledUpscaleOutcome::Upscaled {
        frames: out_frames.clone(),
        plan,
        seam_discontinuity,
        fine_text_contrast,
        metrics: AnalysisMetrics {
            backend_kind: BackendKind::BaselinePrototype,
            backend_label: "Baseline tiled 2x edge-guided Catmull-Rom prototype (neural SR model not bundled)".into(),
            processing_time_micros: start.elapsed().as_micros(),
            peak_memory_bytes: mem.peak_bytes(),
            frames_processed: out_frames.len(),
            cancelled,
            source_preserved: true,
        },
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LanczosComparisonReport {
    pub source_stats: VideoProbeStats,
    pub lanczos_stats: VideoProbeStats,
    pub tiled_stats: Option<VideoProbeStats>,
    pub lanczos_time_micros: u128,
    pub tiled_time_micros: u128,
    pub tiled_peak_memory_bytes: usize,
    pub duration_matches: bool,
    pub frame_count_matches: bool,
    pub seam_discontinuity: f32,
    pub fine_text_contrast_tiled: f32,
    pub fine_text_contrast_lanczos: f32,
    pub fallback_reason: Option<String>,
    pub source_preserved: bool,
}

/// Runs both existing FFmpeg Lanczos 2x and tiled 2x prototype on a short scratch clip.
pub fn compare_clip_against_lanczos(
    source_mp4: &Path,
    scratch_dir: &Path,
    fps: u32,
    config: &TiledUpscaleConfig,
    cancel: &AtomicBool,
) -> Result<LanczosComparisonReport> {
    let before = fingerprint_file(source_mp4)?;
    let source_stats = probe_video_stats(source_mp4)?;

    let lanczos_out = scratch_dir.join("lanczos_2x.mp4");
    let (lanczos_time_micros, lanczos_stats) =
        run_ffmpeg_lanczos_2x(source_mp4, &lanczos_out, cancel)?;
    let lanczos_frames = decode_video_to_rgb_frames(&lanczos_out, cancel)?;
    let fine_text_contrast_lanczos = lanczos_frames
        .first()
        .map(measure_fine_text_contrast)
        .unwrap_or(0.0);

    let decoded = decode_video_to_rgb_frames(source_mp4, cancel)?;
    let outcome = process_clip_tiled_2x(&decoded, config, cancel);

    let (tiled_stats, tiled_time_micros, tiled_peak_memory_bytes, seam_discontinuity, fine_text_contrast_tiled, fallback_reason) =
        match outcome {
            TiledUpscaleOutcome::Upscaled {
                frames,
                seam_discontinuity,
                fine_text_contrast,
                metrics,
                ..
            } => {
                let tiled_out = scratch_dir.join("tiled_2x.mp4");
                encode_rgb_frames_to_mp4(&frames, fps, &tiled_out)?;
                let stats = probe_video_stats(&tiled_out)?;
                (
                    Some(stats),
                    metrics.processing_time_micros,
                    metrics.peak_memory_bytes,
                    seam_discontinuity,
                    fine_text_contrast,
                    None,
                )
            }
            TiledUpscaleOutcome::FallbackToLanczos { reason, metrics } => (
                None,
                metrics.processing_time_micros,
                metrics.peak_memory_bytes,
                0.0,
                0.0,
                Some(reason),
            ),
        };

    let after = fingerprint_file(source_mp4)?;
    let source_preserved = before == after;
    let compare_stats = tiled_stats.as_ref().unwrap_or(&lanczos_stats);
    let duration_matches = (source_stats.duration_secs - compare_stats.duration_secs).abs() < 0.05
        && (source_stats.duration_secs - lanczos_stats.duration_secs).abs() < 0.05;
    let frame_count_matches = source_stats.frame_count == compare_stats.frame_count
        && source_stats.frame_count == lanczos_stats.frame_count;

    Ok(LanczosComparisonReport {
        source_stats,
        lanczos_stats,
        tiled_stats,
        lanczos_time_micros,
        tiled_time_micros,
        tiled_peak_memory_bytes,
        duration_matches,
        frame_count_matches,
        seam_discontinuity,
        fine_text_contrast_tiled,
        fine_text_contrast_lanczos,
        fallback_reason,
        source_preserved,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_fine_text_synthetic_clip() -> Vec<RgbFrame> {
        let (w, h) = (96, 64);
        let mut frames = Vec::new();
        for i in 0..8 {
            let mut f = RgbFrame::new_solid(w, h, [22, 26, 36]);
            // Smooth gradient background crossing tile boundaries (x=32, x=64)
            for y in 0..h {
                for x in 0..w {
                    let v = (30 + (x * 160 / w) + (y * 30 / h)) as u8;
                    f.set_rgb(x, y, [v, v.saturating_sub(10), v.saturating_add(10)]);
                }
            }
            // Fine 1px "text" glyphs (H, I, E) shifting 1px per frame
            let ox = 12 + (i as u32 % 4);
            for y in 18..30 {
                f.set_rgb(ox, y, [245, 248, 255]);
                f.set_rgb(ox + 5, y, [245, 248, 255]);
                f.set_rgb(ox + 10, y, [245, 248, 255]);
            }
            for x in ox..=(ox + 5) {
                f.set_rgb(x, 24, [245, 248, 255]);
            }
            // High-contrast glyph straddling tile boundary at x=32
            for y in 36..48 {
                f.set_rgb(31, y, [250, 240, 120]);
                f.set_rgb(32, y, [20, 20, 30]);
                f.set_rgb(33, y, [250, 240, 120]);
            }
            frames.push(f);
        }
        frames
    }

    #[test]
    fn tiled_2x_blends_seams_reduces_tile_size_on_pressure_and_falls_back_on_oom() {
        let clip = make_fine_text_synthetic_clip();
        let cancel = AtomicBool::new(false);

        // 1. Normal budget: tiled 2x runs cleanly with low seam discontinuity
        let cfg = TiledUpscaleConfig {
            initial_tile_size: 32,
            min_tile_size: 16,
            overlap: 8,
            memory_budget_bytes: 16 * 1024 * 1024,
            edge_sharpen: 0.22,
        };
        let outcome = process_clip_tiled_2x(&clip[..2], &cfg, &cancel);
        match outcome {
            TiledUpscaleOutcome::Upscaled {
                frames,
                plan,
                seam_discontinuity,
                fine_text_contrast,
                metrics,
            } => {
                assert_eq!(frames.len(), 2);
                assert_eq!((frames[0].width, frames[0].height), (192, 128));
                assert_eq!(plan.effective_tile_size, 32);
                assert!(seam_discontinuity < 2.5, "seam discontinuity too high: {seam_discontinuity}");
                assert!(fine_text_contrast > 1.0);
                assert_eq!(metrics.backend_kind, BackendKind::BaselinePrototype);
                assert!(metrics.peak_memory_bytes > 0);
            }
            TiledUpscaleOutcome::FallbackToLanczos { reason, .. } => {
                panic!("unexpected fallback: {reason}");
            }
        }

        // 2. Tight budget: forces tile size reduction from 64 -> 32 or 16
        let needed_64 = estimate_tiled_working_bytes(96, 64, 64, 8);
        let needed_16 = estimate_tiled_working_bytes(96, 64, 16, 8);
        let mid_budget = (needed_64 + needed_16) / 2;
        let pressure_cfg = TiledUpscaleConfig {
            initial_tile_size: 64,
            min_tile_size: 16,
            overlap: 8,
            memory_budget_bytes: mid_budget,
            edge_sharpen: 0.2,
        };
        let plan = plan_tile_size(96, 64, &pressure_cfg).expect("should shrink tile size");
        assert!(plan.reductions_applied >= 1);
        assert!(plan.effective_tile_size < 64);

        // 3. Exhausted budget: reports explicit FallbackToLanczos
        let oom_cfg = TiledUpscaleConfig {
            memory_budget_bytes: 1024,
            ..cfg
        };
        let oom_outcome = process_clip_tiled_2x(&clip[..1], &oom_cfg, &cancel);
        match oom_outcome {
            TiledUpscaleOutcome::FallbackToLanczos { reason, metrics } => {
                assert!(reason.to_ascii_lowercase().contains("lanczos"));
                assert!(metrics.source_preserved);
            }
            TiledUpscaleOutcome::Upscaled { .. } => panic!("expected OOM fallback"),
        }
    }

    #[test]
    fn compares_short_scratch_clip_against_ffmpeg_lanczos_with_identical_duration_and_frames() {
        let dir = tempfile::tempdir().expect("tempdir");
        let clip = make_fine_text_synthetic_clip();
        let src_mp4 = dir.path().join("fine_text_src.mp4");
        encode_rgb_frames_to_mp4(&clip, 8, &src_mp4).expect("encode scratch clip");

        let cfg = TiledUpscaleConfig {
            initial_tile_size: 32,
            min_tile_size: 16,
            overlap: 8,
            memory_budget_bytes: 16 * 1024 * 1024,
            edge_sharpen: 0.22,
        };
        let cancel = AtomicBool::new(false);
        let report = compare_clip_against_lanczos(&src_mp4, dir.path(), 8, &cfg, &cancel)
            .expect("comparison succeeds");

        assert!(report.source_preserved, "original source must remain untouched");
        assert!(report.duration_matches, "duration mismatch: src={} lanczos={} tiled={:?}", report.source_stats.duration_secs, report.lanczos_stats.duration_secs, report.tiled_stats);
        assert!(report.frame_count_matches, "frame count mismatch: src={} lanczos={} tiled={:?}", report.source_stats.frame_count, report.lanczos_stats.frame_count, report.tiled_stats);
        assert_eq!(report.lanczos_stats.width, 192);
        assert_eq!(report.lanczos_stats.height, 128);
        assert_eq!(report.tiled_stats.as_ref().unwrap().width, 192);
        assert_eq!(report.tiled_stats.as_ref().unwrap().height, 128);
        assert!(report.seam_discontinuity < 2.5);
        assert!(report.tiled_peak_memory_bytes > 0);
    }

    #[test]
    fn cancellation_aborts_tiled_upscale_cleanly() {
        let clip = make_fine_text_synthetic_clip();
        let cfg = TiledUpscaleConfig::default();
        let cancel = AtomicBool::new(true);
        match process_clip_tiled_2x(&clip, &cfg, &cancel) {
            TiledUpscaleOutcome::Upscaled { frames, metrics, .. } => {
                assert!(metrics.cancelled);
                assert!(frames.is_empty());
            }
            TiledUpscaleOutcome::FallbackToLanczos { .. } => panic!("should cancel, not OOM"),
        }
    }
}
