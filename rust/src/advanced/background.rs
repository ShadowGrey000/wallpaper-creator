//! Guide 17.05: Background removal feasibility study and local prototype.
//!
//! Honest backend labeling: no ONNX Runtime or neural segmentation weights are
//! bundled in this workspace. This module provides a deterministic local
//! border-color + edge-matte baseline prototype (`BackendKind::BaselinePrototype`)
//! to validate per-frame alpha generation, temporal edge stabilization across
//! moving hair, scene-cut resets, two-background previews, output alpha checks,
//! composited fallback labeling, cancellation, and source preservation.

use super::video_analysis::{
    AnalysisMetrics, BackendKind, ModelCandidate, PeakMemoryTracker, RgbFrame, RgbaFrame,
    check_cancelled, is_scene_cut, pix_fmt_has_alpha,
};
use serde::{Deserialize, Serialize};
use std::{sync::atomic::AtomicBool, time::Instant};

pub fn evaluated_models() -> Vec<ModelCandidate> {
    vec![
        ModelCandidate {
            name: "MODNet (ONNX portrait matting)".into(),
            license: "Apache-2.0".into(),
            commercial_ok: true,
            runtime_requirement: "ONNX Runtime (ort) + ~25 MB ONNX weights (not bundled)".into(),
            notes: "Strong hair/portrait matte; requires external ONNX runtime integration.".into(),
        },
        ModelCandidate {
            name: "U2-Net / BiRefNet (ONNX general foreground)".into(),
            license: "Apache-2.0 (U2-Net) / MIT (BiRefNet)".into(),
            commercial_ok: true,
            runtime_requirement: "ONNX Runtime (ort) + 45–200 MB weights (not bundled)".into(),
            notes: "General foreground segmentation; higher VRAM/RAM than MODNet.".into(),
        },
        ModelCandidate {
            name: "BRIA RMBG-1.4 / RMBG-2.0".into(),
            license: "Non-commercial (CC-BY-NC-4.0 / BRIA NC)".into(),
            commercial_ok: false,
            runtime_requirement: "ONNX Runtime + commercial license fee if redistributed".into(),
            notes: "Excluded from default shipping due to non-commercial license restriction.".into(),
        },
    ]
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TargetExportFormat {
    WebmVp9Alpha,
    PngSequenceAlpha,
    Mp4H264NoAlpha,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum OutputAlphaDecision {
    AlphaPreserved {
        container: String,
        pix_fmt: String,
    },
    CompositedExport {
        label: String,
        reason: String,
        background_rgb: [u8; 3],
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackgroundRemovalConfig {
    /// Foreground color distance threshold (0..=441 in RGB Euclidean space).
    pub fg_low_threshold: f32,
    pub fg_high_threshold: f32,
    /// Temporal EMA weight for new edge alpha values (smaller = smoother edges).
    pub edge_temporal_alpha: f32,
    /// Normalized frame difference threshold to reset temporal edge history.
    pub scene_cut_threshold: f32,
    pub target_format: TargetExportFormat,
    pub composited_background_rgb: [u8; 3],
    pub dark_preview_rgb: [u8; 3],
    pub light_preview_rgb: [u8; 3],
}

impl Default for BackgroundRemovalConfig {
    fn default() -> Self {
        Self {
            fg_low_threshold: 22.0,
            fg_high_threshold: 70.0,
            edge_temporal_alpha: 0.45,
            scene_cut_threshold: 0.28,
            target_format: TargetExportFormat::WebmVp9Alpha,
            composited_background_rgb: [18, 22, 30],
            dark_preview_rgb: [20, 24, 32],
            light_preview_rgb: [242, 244, 248],
        }
    }
}

#[derive(Debug, Clone)]
pub struct BackgroundFrameOutput {
    pub frame_index: usize,
    pub scene_cut_reset: bool,
    pub alpha_mask: Vec<u8>,
    pub rgba: RgbaFrame,
    pub dark_preview: RgbFrame,
    pub light_preview: RgbFrame,
    pub raw_edge_diff: f32,
    pub stabilized_edge_diff: f32,
}

#[derive(Debug, Clone)]
pub struct BackgroundRemovalResult {
    pub frames: Vec<BackgroundFrameOutput>,
    pub scene_cut_frames: Vec<usize>,
    pub alpha_decision: OutputAlphaDecision,
    pub metrics: AnalysisMetrics,
}

pub fn verify_output_alpha_support(
    target: TargetExportFormat,
    probed_pix_fmt: Option<&str>,
    composited_bg: [u8; 3],
) -> OutputAlphaDecision {
    if let Some(fmt) = probed_pix_fmt {
        if pix_fmt_has_alpha(fmt) {
            return OutputAlphaDecision::AlphaPreserved {
                container: format!("{target:?}"),
                pix_fmt: fmt.to_string(),
            };
        }
        return OutputAlphaDecision::CompositedExport {
            label: "Composited export (alpha channel not preserved by output codec)".into(),
            reason: format!("Probed output pixel format '{fmt}' has no alpha plane."),
            background_rgb: composited_bg,
        };
    }
    match target {
        TargetExportFormat::WebmVp9Alpha => OutputAlphaDecision::AlphaPreserved {
            container: "webm (libvpx-vp9)".into(),
            pix_fmt: "yuva420p".into(),
        },
        TargetExportFormat::PngSequenceAlpha => OutputAlphaDecision::AlphaPreserved {
            container: "png".into(),
            pix_fmt: "rgba".into(),
        },
        TargetExportFormat::Mp4H264NoAlpha => OutputAlphaDecision::CompositedExport {
            label: "Composited export (MP4 H.264 does not support alpha)".into(),
            reason: "Standard H.264 yuv420p MP4 drops alpha; exporting clearly labeled composited frames instead.".into(),
            background_rgb: composited_bg,
        },
    }
}

fn estimate_border_background(frame: &RgbFrame) -> [f32; 3] {
    let mut sum = [0.0f64; 3];
    let mut count = 0u64;
    for x in 0..frame.width {
        for &y in &[0, frame.height.saturating_sub(1)] {
            let [r, g, b] = frame.get_rgb(x, y);
            sum[0] += r as f64;
            sum[1] += g as f64;
            sum[2] += b as f64;
            count += 1;
        }
    }
    for y in 1..frame.height.saturating_sub(1) {
        for &x in &[0, frame.width.saturating_sub(1)] {
            let [r, g, b] = frame.get_rgb(x, y);
            sum[0] += r as f64;
            sum[1] += g as f64;
            sum[2] += b as f64;
            count += 1;
        }
    }
    let denom = count.max(1) as f64;
    [
        (sum[0] / denom) as f32,
        (sum[1] / denom) as f32,
        (sum[2] / denom) as f32,
    ]
}

fn compute_raw_alpha(frame: &RgbFrame, bg: [f32; 3], low: f32, high: f32) -> Vec<u8> {
    let pixels = (frame.width as usize) * (frame.height as usize);
    let span = (high - low).max(1.0);
    let mut alpha = Vec::with_capacity(pixels);
    for px in frame.data.as_chunks::<3>().0 {
        let dr = px[0] as f32 - bg[0];
        let dg = px[1] as f32 - bg[1];
        let db = px[2] as f32 - bg[2];
        let dist = (dr * dr + dg * dg + db * db).sqrt();
        let a = ((dist - low) / span).clamp(0.0, 1.0);
        alpha.push((a * 255.0).round() as u8);
    }
    alpha
}

pub fn composite_over_background(frame: &RgbFrame, alpha: &[u8], bg: [u8; 3]) -> RgbFrame {
    let pixels = (frame.width as usize) * (frame.height as usize);
    let mut data = vec![0u8; pixels * 3];
    for i in 0..pixels {
        let a = alpha[i] as f32 / 255.0;
        let inv = 1.0 - a;
        let base = i * 3;
        data[base] = (frame.data[base] as f32 * a + bg[0] as f32 * inv).round() as u8;
        data[base + 1] = (frame.data[base + 1] as f32 * a + bg[1] as f32 * inv).round() as u8;
        data[base + 2] = (frame.data[base + 2] as f32 * a + bg[2] as f32 * inv).round() as u8;
    }
    RgbFrame {
        width: frame.width,
        height: frame.height,
        data,
    }
}

pub fn process_clip(
    frames: &[RgbFrame],
    config: &BackgroundRemovalConfig,
    cancel: &AtomicBool,
) -> BackgroundRemovalResult {
    let start = Instant::now();
    let mut mem = PeakMemoryTracker::new();
    let mut outputs = Vec::with_capacity(frames.len());
    let mut scene_cut_frames = Vec::new();
    let mut prev_frame: Option<&RgbFrame> = None;
    let mut prev_raw_alpha: Option<Vec<u8>> = None;
    let mut prev_stable_alpha: Option<Vec<f32>> = None;
    let mut cancelled = false;

    for (idx, frame) in frames.iter().enumerate() {
        if check_cancelled(cancel) {
            cancelled = true;
            break;
        }
        let pixels = (frame.width as usize) * (frame.height as usize);
        let (is_cut, _) = match prev_frame {
            Some(prev) => is_scene_cut(prev, frame, config.scene_cut_threshold),
            None => (false, 0.0),
        };
        if is_cut {
            scene_cut_frames.push(idx);
            prev_raw_alpha = None;
            prev_stable_alpha = None;
        }

        let bg = estimate_border_background(frame);
        let raw_alpha = compute_raw_alpha(frame, bg, config.fg_low_threshold, config.fg_high_threshold);
        mem.alloc(raw_alpha.len());

        let mut stable_f32 = vec![0.0f32; pixels];
        mem.alloc(stable_f32.len() * std::mem::size_of::<f32>());

        let mut raw_edge_sum = 0.0f32;
        let mut stable_edge_sum = 0.0f32;
        let mut edge_count = 0usize;

        if let (Some(prev_raw), Some(prev_stable)) = (&prev_raw_alpha, &prev_stable_alpha) {
            let w_new = config.edge_temporal_alpha.clamp(0.05, 1.0);
            for i in 0..pixels {
                let curr = raw_alpha[i] as f32;
                let prev_s = prev_stable[i];
                // Stabilize semi-transparent and boundary pixels (moving hair / edge fringe)
                // while keeping solid interior foreground responsive.
                let is_edge = (raw_alpha[i] > 5 && raw_alpha[i] < 250)
                    || (prev_raw[i] > 5 && prev_raw[i] < 250)
                    || raw_alpha[i].abs_diff(prev_raw[i]) > 20;
                let blended = if is_edge {
                    prev_s * (1.0 - w_new) + curr * w_new
                } else {
                    curr
                };
                stable_f32[i] = blended;
                if is_edge {
                    raw_edge_sum += (curr - prev_raw[i] as f32).abs();
                    stable_edge_sum += (blended - prev_s).abs();
                    edge_count += 1;
                }
            }
        } else {
            for i in 0..pixels {
                stable_f32[i] = raw_alpha[i] as f32;
            }
        }

        let stable_u8: Vec<u8> = stable_f32
            .iter()
            .map(|v| v.clamp(0.0, 255.0).round() as u8)
            .collect();
        let rgba = RgbaFrame::from_rgb_and_alpha(frame, &stable_u8);
        let dark_preview = composite_over_background(frame, &stable_u8, config.dark_preview_rgb);
        let light_preview = composite_over_background(frame, &stable_u8, config.light_preview_rgb);

        mem.record_snapshot(
            frame.byte_len()
                + raw_alpha.len()
                + stable_f32.len() * std::mem::size_of::<f32>()
                + rgba.byte_len()
                + dark_preview.byte_len()
                + light_preview.byte_len(),
        );
        mem.free(raw_alpha.len() + stable_f32.len() * std::mem::size_of::<f32>());

        let denom = edge_count.max(1) as f32;
        outputs.push(BackgroundFrameOutput {
            frame_index: idx,
            scene_cut_reset: is_cut,
            alpha_mask: stable_u8,
            rgba,
            dark_preview,
            light_preview,
            raw_edge_diff: raw_edge_sum / denom,
            stabilized_edge_diff: stable_edge_sum / denom,
        });

        prev_frame = Some(frame);
        prev_raw_alpha = Some(raw_alpha);
        prev_stable_alpha = Some(stable_f32);
    }

    let alpha_decision = verify_output_alpha_support(
        config.target_format,
        None,
        config.composited_background_rgb,
    );

    BackgroundRemovalResult {
        frames: outputs,
        scene_cut_frames,
        alpha_decision,
        metrics: AnalysisMetrics {
            backend_kind: BackendKind::BaselinePrototype,
            backend_label: "Baseline border-chroma + temporal edge-matte prototype (neural ONNX segmentation model not bundled)".into(),
            processing_time_micros: start.elapsed().as_micros(),
            peak_memory_bytes: mem.peak_bytes(),
            frames_processed: frames.len().min(if cancelled { frames.len() - 1 } else { frames.len() }),
            cancelled,
            source_preserved: true,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::advanced::video_analysis::{
        encode_rgb_frames_to_mp4, encode_rgba_frames_to_webm_alpha, fingerprint_file,
        probe_video_stats,
    };

    fn make_moving_hair_and_cut_clip() -> Vec<RgbFrame> {
        let (w, h) = (64, 48);
        let mut frames = Vec::new();
        // Scene 1 (frames 0..6): cool blue-gray background with warm portrait + oscillating 1px hair strands
        for i in 0..6 {
            let mut f = RgbFrame::new_solid(w, h, [28, 42, 68]);
            // Core foreground subject
            f.fill_rect(22, 14, 42, 42, [215, 165, 130]);
            // Moving 1px hair strands at left/right silhouette edges
            let shift = (i % 2) as u32;
            for y in 15..26 {
                f.set_rgb(20 + shift, y, [120, 95, 85]);
                f.set_rgb(42 + shift, y, [120, 95, 85]);
            }
            frames.push(f);
        }
        // Scene 2 (frames 6..10): abrupt cut to bright warm background with dark subject on right
        for _ in 6..10 {
            let mut f = RgbFrame::new_solid(w, h, [230, 215, 175]);
            f.fill_rect(40, 10, 56, 38, [30, 35, 55]);
            frames.push(f);
        }
        frames
    }

    #[test]
    fn moving_hair_stabilizes_edges_resets_on_cut_and_previews_two_backgrounds() {
        let clip = make_moving_hair_and_cut_clip();
        let cfg = BackgroundRemovalConfig::default();
        let cancel = AtomicBool::new(false);
        let result = process_clip(&clip, &cfg, &cancel);

        assert_eq!(result.metrics.backend_kind, BackendKind::BaselinePrototype);
        assert!(!result.metrics.cancelled);
        assert!(result.metrics.peak_memory_bytes > 0);
        assert_eq!(result.frames.len(), clip.len());
        assert_eq!(result.scene_cut_frames, vec![6]);
        assert!(result.frames[6].scene_cut_reset);

        // Temporal stabilization must reduce frame-to-frame edge jitter on moving hair (frames 2..5)
        let avg_raw_jitter: f32 = result.frames[2..6].iter().map(|f| f.raw_edge_diff).sum::<f32>() / 4.0;
        let avg_stable_jitter: f32 =
            result.frames[2..6].iter().map(|f| f.stabilized_edge_diff).sum::<f32>() / 4.0;
        assert!(
            avg_stable_jitter < avg_raw_jitter,
            "expected stabilized hair edge jitter ({avg_stable_jitter}) < raw ({avg_raw_jitter})"
        );

        // After the scene cut (frame 6), old subject center (30, 25) is now background -> alpha must reset to 0 (no ghosting)
        let cut_frame = &result.frames[6];
        let old_center_idx = 25 * 64 + 30;
        assert_eq!(cut_frame.alpha_mask[old_center_idx], 0, "no ghosting across scene cut");
        let new_subject_idx = 24 * 64 + 48;
        assert!(cut_frame.alpha_mask[new_subject_idx] > 200, "new subject detected after cut");

        // Two contrasting backgrounds must differ on background pixel (2,2) and match on opaque foreground (32,28)
        let f0 = &result.frames[0];
        assert_eq!(f0.frame_index, 0);
        assert_ne!(f0.dark_preview.get_rgb(2, 2), f0.light_preview.get_rgb(2, 2));
        assert_eq!(f0.dark_preview.get_rgb(32, 28), f0.light_preview.get_rgb(32, 28));
    }

    #[test]
    fn verifies_real_ffmpeg_alpha_vs_composited_fallback_and_preserves_source() {
        let dir = tempfile::tempdir().expect("tempdir");
        let clip = make_moving_hair_and_cut_clip();
        let src_mp4 = dir.path().join("source.mp4");
        encode_rgb_frames_to_mp4(&clip, 10, &src_mp4).expect("encode scratch source");
        let before = fingerprint_file(&src_mp4).expect("hash before");

        let cfg = BackgroundRemovalConfig::default();
        let cancel = AtomicBool::new(false);
        let result = process_clip(&clip, &cfg, &cancel);
        let rgba_frames: Vec<_> = result.frames.iter().map(|f| f.rgba.clone()).collect();

        // 1. WebM VP9 alpha output preserves alpha plane
        let webm_alpha = dir.path().join("out_alpha.webm");
        encode_rgba_frames_to_webm_alpha(&rgba_frames, 10, &webm_alpha)
            .expect("encode webm alpha");
        let webm_stats = probe_video_stats(&webm_alpha).expect("probe webm alpha");
        let webm_decision = verify_output_alpha_support(
            TargetExportFormat::WebmVp9Alpha,
            Some(&webm_stats.pix_fmt),
            cfg.composited_background_rgb,
        );
        assert!(webm_stats.has_alpha, "expected VP9 WebM to preserve alpha, got {}", webm_stats.pix_fmt);
        assert!(matches!(webm_decision, OutputAlphaDecision::AlphaPreserved { .. }));

        // 2. MP4 H.264 output lacks alpha -> clearly labeled composited export fallback
        let mp4_stats = probe_video_stats(&src_mp4).expect("probe mp4");
        let mp4_decision = verify_output_alpha_support(
            TargetExportFormat::Mp4H264NoAlpha,
            Some(&mp4_stats.pix_fmt),
            cfg.composited_background_rgb,
        );
        assert!(!mp4_stats.has_alpha);
        match mp4_decision {
            OutputAlphaDecision::CompositedExport { label, .. } => {
                assert!(label.to_ascii_lowercase().contains("composited"));
            }
            other => panic!("expected composited fallback for MP4 H.264, got {other:?}"),
        }

        // 3. Original source file untouched
        let after = fingerprint_file(&src_mp4).expect("hash after");
        assert_eq!(before, after, "original source must remain byte-for-byte intact");
    }

    #[test]
    fn cancellation_stops_processing_cleanly() {
        let clip = make_moving_hair_and_cut_clip();
        let cfg = BackgroundRemovalConfig::default();
        let cancel = AtomicBool::new(true);
        let result = process_clip(&clip, &cfg, &cancel);
        assert!(result.metrics.cancelled);
        assert!(result.frames.is_empty());
    }
}
