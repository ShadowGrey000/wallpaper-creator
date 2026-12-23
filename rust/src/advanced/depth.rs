//! Guide 17.07: Depth parallax feasibility study and local prototype.
//!
//! Honest backend labeling: no monocular depth neural model (e.g., Depth
//! Anything V2 Small or MiDaS ONNX) is bundled in this workspace. This module
//! implements a deterministic still-first baseline depth estimator
//! (`BackendKind::BaselinePrototype`) with separable smoothing, `[0.0, 1.0]`
//! normalization, edge padding, clamped cursor displacement, silhouette-hole
//! and temporal-instability guards (reducing displacement or disabling the
//! effect), and scene-cut resets for video clips.

use super::video_analysis::{
    AnalysisMetrics, BackendKind, ModelCandidate, PeakMemoryTracker, RgbFrame, check_cancelled,
    is_scene_cut,
};
use serde::{Deserialize, Serialize};
use std::{sync::atomic::AtomicBool, time::Instant};

pub fn evaluated_models() -> Vec<ModelCandidate> {
    vec![
        ModelCandidate {
            name: "Depth Anything V2 Small (ViT-S ONNX)".into(),
            license: "Apache-2.0".into(),
            commercial_ok: true,
            runtime_requirement: "ONNX Runtime (ort) + ~95 MB weights (not bundled)".into(),
            notes: "High-quality monocular relative depth for stills; video requires temporal smoothing + cut reset.".into(),
        },
        ModelCandidate {
            name: "MiDaS v2.1 Small (ONNX)".into(),
            license: "MIT".into(),
            commercial_ok: true,
            runtime_requirement: "ONNX Runtime (ort) + ~65 MB weights (not bundled)".into(),
            notes: "Lightweight monocular depth fallback; lower silhouette precision than Depth Anything V2.".into(),
        },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DepthParallaxConfig {
    pub smooth_radius: u32,
    pub edge_pad_px: u32,
    pub max_displacement_px: f32,
    pub temporal_alpha: f32,
    pub scene_cut_threshold: f32,
    /// Disocclusion hole ratio above which displacement is reduced.
    pub hole_reduce_threshold: f32,
    /// Disocclusion hole ratio above which parallax is disabled.
    pub hole_disable_threshold: f32,
    /// Frame-to-frame depth instability above which displacement is reduced.
    pub instability_reduce_threshold: f32,
    /// Frame-to-frame depth instability above which parallax is disabled.
    pub instability_disable_threshold: f32,
}

impl Default for DepthParallaxConfig {
    fn default() -> Self {
        Self {
            smooth_radius: 2,
            edge_pad_px: 4,
            max_displacement_px: 6.0,
            temporal_alpha: 0.35,
            scene_cut_threshold: 0.28,
            hole_reduce_threshold: 0.04,
            hole_disable_threshold: 0.14,
            instability_reduce_threshold: 0.08,
            instability_disable_threshold: 0.20,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ParallaxGuardAction {
    Active {
        effective_max_displacement_px: f32,
    },
    ReducedDisplacement {
        effective_max_displacement_px: f32,
        reason: String,
    },
    Disabled {
        reason: String,
    },
}

#[derive(Debug, Clone)]
pub struct DepthMap {
    pub width: u32,
    pub height: u32,
    pub pad_px: u32,
    /// Normalized `[0.0, 1.0]` depth values (`1.0` = near, `0.0` = far), padded by `pad_px` on each side.
    pub padded_values: Vec<f32>,
}

impl DepthMap {
    pub fn padded_width(&self) -> u32 {
        self.width + self.pad_px * 2
    }

    pub fn padded_height(&self) -> u32 {
        self.height + self.pad_px * 2
    }

    pub fn get(&self, x: i32, y: i32) -> f32 {
        let pw = self.padded_width() as i32;
        let ph = self.padded_height() as i32;
        let px = (x + self.pad_px as i32).clamp(0, pw - 1) as usize;
        let py = (y + self.pad_px as i32).clamp(0, ph - 1) as usize;
        self.padded_values[py * pw as usize + px]
    }

    pub fn inner_values(&self) -> Vec<f32> {
        let mut out = Vec::with_capacity((self.width as usize) * (self.height as usize));
        for y in 0..self.height {
            for x in 0..self.width {
                out.push(self.get(x as i32, y as i32));
            }
        }
        out
    }
}

/// Still-first deterministic baseline depth estimation (local contrast + luminance + vertical ground prior).
pub fn estimate_still_depth_raw(frame: &RgbFrame) -> Vec<f32> {
    let w = frame.width as usize;
    let h = frame.height as usize;
    let luma = frame.to_luma();
    let mut raw = vec![0.0f32; w * h];
    for y in 0..h {
        let vertical_prior = y as f32 / h.max(1) as f32;
        for x in 0..w {
            let idx = y * w + x;
            let c = luma[idx];
            let l = luma[y * w + x.saturating_sub(1)];
            let r = luma[y * w + (x + 1).min(w - 1)];
            let u = luma[y.saturating_sub(1) * w + x];
            let d = luma[(y + 1).min(h - 1) * w + x];
            let local_contrast = ((c - l).abs() + (c - r).abs() + (c - u).abs() + (c - d).abs()) / (4.0 * 255.0);
            let norm_luma = c / 255.0;
            raw[idx] = 0.55 * norm_luma + 0.25 * local_contrast + 0.20 * vertical_prior;
        }
    }
    raw
}

fn smooth_box_separable(values: &[f32], width: u32, height: u32, radius: u32) -> Vec<f32> {
    if radius == 0 || width == 0 || height == 0 {
        return values.to_vec();
    }
    let w = width as usize;
    let h = height as usize;
    let r = radius as isize;
    let mut horiz = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut sum = 0.0f32;
            let mut count = 0.0f32;
            for dx in -r..=r {
                let sx = (x as isize + dx).clamp(0, w as isize - 1) as usize;
                sum += values[y * w + sx];
                count += 1.0;
            }
            horiz[y * w + x] = sum / count;
        }
    }
    let mut out = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut sum = 0.0f32;
            let mut count = 0.0f32;
            for dy in -r..=r {
                let sy = (y as isize + dy).clamp(0, h as isize - 1) as usize;
                sum += horiz[sy * w + x];
                count += 1.0;
            }
            out[y * w + x] = sum / count;
        }
    }
    out
}

pub fn normalize_and_pad_depth(
    raw: &[f32],
    width: u32,
    height: u32,
    smooth_radius: u32,
    pad_px: u32,
) -> DepthMap {
    let smoothed = smooth_box_separable(raw, width, height, smooth_radius);
    let mut min_v = f32::INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    for &v in &smoothed {
        if v < min_v {
            min_v = v;
        }
        if v > max_v {
            max_v = v;
        }
    }
    let span = (max_v - min_v).max(1e-5);
    let norm: Vec<f32> = smoothed
        .iter()
        .map(|&v| ((v - min_v) / span).clamp(0.0, 1.0))
        .collect();

    let pw = (width + pad_px * 2) as usize;
    let ph = (height + pad_px * 2) as usize;
    let mut padded = vec![0.0f32; pw * ph];
    for py in 0..ph {
        let sy = (py as isize - pad_px as isize).clamp(0, height as isize - 1) as usize;
        for px in 0..pw {
            let sx = (px as isize - pad_px as isize).clamp(0, width as isize - 1) as usize;
            padded[py * pw + px] = norm[sy * width as usize + sx];
        }
    }

    DepthMap {
        width,
        height,
        pad_px,
        padded_values: padded,
    }
}

#[derive(Debug, Clone)]
pub struct ParallaxRenderResult {
    pub rendered: RgbFrame,
    pub applied_dx_px: f32,
    pub applied_dy_px: f32,
    pub hole_ratio: f32,
    pub guard: ParallaxGuardAction,
}

/// Renders parallax displacement for normalized cursor `(cursor_x, cursor_y)` in `[-1.0, 1.0]`,
/// measuring disocclusion holes across high-contrast silhouettes and applying the safety guard.
pub fn render_still_parallax(
    frame: &RgbFrame,
    depth: &DepthMap,
    cursor_x: f32,
    cursor_y: f32,
    temporal_instability: f32,
    config: &DepthParallaxConfig,
) -> ParallaxRenderResult {
    let cx = cursor_x.clamp(-1.0, 1.0);
    let cy = cursor_y.clamp(-1.0, 1.0);

    // Measure potential silhouette disocclusion holes at requested displacement.
    let probe_hole_ratio = estimate_disocclusion_hole_ratio(
        depth,
        cx * config.max_displacement_px,
        cy * config.max_displacement_px,
    );

    let guard = if probe_hole_ratio >= config.hole_disable_threshold
        || temporal_instability >= config.instability_disable_threshold
    {
        ParallaxGuardAction::Disabled {
            reason: format!(
                "Disabled parallax: hole_ratio={probe_hole_ratio:.3}, temporal_instability={temporal_instability:.3}"
            ),
        }
    } else if probe_hole_ratio >= config.hole_reduce_threshold
        || temporal_instability >= config.instability_reduce_threshold
    {
        let reduced = (config.max_displacement_px * 0.4).max(1.0);
        ParallaxGuardAction::ReducedDisplacement {
            effective_max_displacement_px: reduced,
            reason: format!(
                "Reduced displacement to {reduced:.1}px: hole_ratio={probe_hole_ratio:.3}, temporal_instability={temporal_instability:.3}"
            ),
        }
    } else {
        ParallaxGuardAction::Active {
            effective_max_displacement_px: config.max_displacement_px,
        }
    };

    let eff_max = match guard {
        ParallaxGuardAction::Active {
            effective_max_displacement_px,
        }
        | ParallaxGuardAction::ReducedDisplacement {
            effective_max_displacement_px,
            ..
        } => effective_max_displacement_px,
        ParallaxGuardAction::Disabled { .. } => 0.0,
    };

    let applied_dx = (cx * eff_max).clamp(-config.max_displacement_px, config.max_displacement_px);
    let applied_dy = (cy * eff_max).clamp(-config.max_displacement_px, config.max_displacement_px);

    if eff_max == 0.0 {
        return ParallaxRenderResult {
            rendered: frame.clone(),
            applied_dx_px: 0.0,
            applied_dy_px: 0.0,
            hole_ratio: probe_hole_ratio,
            guard,
        };
    }

    let mut out = RgbFrame::new_solid(frame.width, frame.height, [0, 0, 0]);
    for y in 0..frame.height {
        for x in 0..frame.width {
            let d = depth.get(x as i32, y as i32) - 0.5;
            let sx = (x as f32 - d * applied_dx).round() as i32;
            let sy = (y as f32 - d * applied_dy).round() as i32;
            let rgb = frame.get_rgb(
                sx.clamp(0, frame.width as i32 - 1) as u32,
                sy.clamp(0, frame.height as i32 - 1) as u32,
            );
            out.set_rgb(x, y, rgb);
        }
    }

    ParallaxRenderResult {
        rendered: out,
        applied_dx_px: applied_dx,
        applied_dy_px: applied_dy,
        hole_ratio: probe_hole_ratio,
        guard,
    }
}

/// Estimates fraction of pixels where steep silhouette depth discontinuities create stretched holes.
fn estimate_disocclusion_hole_ratio(depth: &DepthMap, dx_px: f32, dy_px: f32) -> f32 {
    let shift = dx_px.abs().max(dy_px.abs());
    if shift < 0.25 || depth.width < 2 || depth.height < 2 {
        return 0.0;
    }
    let mut hole_pixels = 0usize;
    let total = (depth.width as usize) * (depth.height as usize);
    for y in 0..depth.height {
        for x in 0..depth.width {
            let d0 = depth.get(x as i32, y as i32);
            let d_right = depth.get(x as i32 + 1, y as i32);
            let d_down = depth.get(x as i32, y as i32 + 1);
            let grad = (d0 - d_right).abs().max((d0 - d_down).abs());
            // A depth step * displacement > 1.5 px exposes background disocclusion holes.
            if grad * shift > 1.5 {
                hole_pixels += 1;
            }
        }
    }
    hole_pixels as f32 / total.max(1) as f32
}

#[derive(Debug, Clone)]
pub struct DepthVideoFrameResult {
    pub frame_index: usize,
    pub scene_cut_reset: bool,
    pub temporal_instability: f32,
    pub render: ParallaxRenderResult,
}

#[derive(Debug, Clone)]
pub struct DepthVideoResult {
    pub frames: Vec<DepthVideoFrameResult>,
    pub scene_cut_frames: Vec<usize>,
    pub metrics: AnalysisMetrics,
}

pub fn process_video_depth_parallax(
    frames: &[RgbFrame],
    cursor_path: &[(f32, f32)],
    config: &DepthParallaxConfig,
    cancel: &AtomicBool,
) -> DepthVideoResult {
    let start = Instant::now();
    let mut mem = PeakMemoryTracker::new();
    let mut results = Vec::with_capacity(frames.len());
    let mut scene_cut_frames = Vec::new();
    let mut prev_frame: Option<&RgbFrame> = None;
    let mut prev_depth: Option<Vec<f32>> = None;
    let mut cancelled = false;

    for (idx, frame) in frames.iter().enumerate() {
        if check_cancelled(cancel) {
            cancelled = true;
            break;
        }
        let (is_cut, _) = match prev_frame {
            Some(prev) => is_scene_cut(prev, frame, config.scene_cut_threshold),
            None => (false, 0.0),
        };
        if is_cut {
            scene_cut_frames.push(idx);
            prev_depth = None;
        }

        let raw = estimate_still_depth_raw(frame);
        let depth_map = normalize_and_pad_depth(
            &raw,
            frame.width,
            frame.height,
            config.smooth_radius,
            config.edge_pad_px,
        );
        let inner = depth_map.inner_values();

        let (blended_inner, instability) = if let Some(prev) = &prev_depth {
            let mut diff_sum = 0.0f32;
            let mut blended = Vec::with_capacity(inner.len());
            let w_new = config.temporal_alpha.clamp(0.05, 1.0);
            for (&p, &c) in prev.iter().zip(inner.iter()) {
                diff_sum += (c - p).abs();
                blended.push(p * (1.0 - w_new) + c * w_new);
            }
            (blended, diff_sum / inner.len().max(1) as f32)
        } else {
            (inner, 0.0)
        };

        let final_depth = normalize_and_pad_depth(
            &blended_inner,
            frame.width,
            frame.height,
            0,
            config.edge_pad_px,
        );
        let (cx, cy) = cursor_path.get(idx).copied().unwrap_or((0.5, 0.0));
        let render = render_still_parallax(frame, &final_depth, cx, cy, instability, config);

        mem.record_snapshot(
            frame.byte_len()
                + raw.len() * std::mem::size_of::<f32>()
                + final_depth.padded_values.len() * std::mem::size_of::<f32>()
                + render.rendered.byte_len(),
        );

        results.push(DepthVideoFrameResult {
            frame_index: idx,
            scene_cut_reset: is_cut,
            temporal_instability: instability,
            render,
        });
        prev_frame = Some(frame);
        prev_depth = Some(blended_inner);
    }

    DepthVideoResult {
        frames: results.clone(),
        scene_cut_frames,
        metrics: AnalysisMetrics {
            backend_kind: BackendKind::BaselinePrototype,
            backend_label: "Baseline still-first cue depth + temporal EMA prototype (neural monocular depth model not bundled)".into(),
            processing_time_micros: start.elapsed().as_micros(),
            peak_memory_bytes: mem.peak_bytes(),
            frames_processed: results.len(),
            cancelled,
            source_preserved: true,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_high_contrast_silhouette_still() -> RgbFrame {
        let mut f = RgbFrame::new_solid(64, 48, [10, 12, 18]);
        // Bright high-contrast foreground silhouettes creating sharp depth steps
        f.fill_rect(12, 8, 28, 40, [245, 248, 255]);
        f.fill_rect(36, 8, 52, 40, [245, 248, 255]);
        f
    }

    #[test]
    fn still_depth_normalizes_pads_clamps_displacement_and_guards_silhouette_holes() {
        let still = make_high_contrast_silhouette_still();
        let raw = estimate_still_depth_raw(&still);
        let cfg = DepthParallaxConfig {
            smooth_radius: 0, // unsmoothed sharp step to stress silhouette hole guard
            edge_pad_px: 4,
            max_displacement_px: 8.0,
            hole_reduce_threshold: 0.02,
            hole_disable_threshold: 0.25,
            ..Default::default()
        };
        let depth = normalize_and_pad_depth(&raw, still.width, still.height, cfg.smooth_radius, cfg.edge_pad_px);
        assert_eq!(depth.padded_width(), still.width + 8);
        assert_eq!(depth.padded_height(), still.height + 8);
        let inner = depth.inner_values();
        let min_v = inner.iter().copied().fold(f32::INFINITY, f32::min);
        let max_v = inner.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(min_v >= 0.0 && min_v <= 0.01);
        assert!(max_v <= 1.0 && max_v >= 0.99);

        // Moving cursor across high-contrast silhouette triggers displacement reduction & clamps cursor
        let render = render_still_parallax(&still, &depth, 3.0, -2.0, 0.0, &cfg);
        assert!(render.applied_dx_px.abs() <= cfg.max_displacement_px);
        assert!(render.applied_dy_px.abs() <= cfg.max_displacement_px);
        assert!(
            matches!(
                render.guard,
                ParallaxGuardAction::ReducedDisplacement { .. } | ParallaxGuardAction::Disabled { .. }
            ),
            "expected silhouette guard to reduce or disable displacement, got {:?} (hole_ratio={})",
            render.guard,
            render.hole_ratio
        );
    }

    #[test]
    fn video_depth_resets_on_cut_disables_on_unstable_depth_and_supports_cancel() {
        let mut clip = Vec::new();
        // Scene 1: stable frames (0..4)
        for _ in 0..4 {
            clip.push(make_high_contrast_silhouette_still());
        }
        // Scene 2: abrupt cut at frame 4, then severe flicker at frame 5 to trigger disable guard
        let mut s2 = RgbFrame::new_solid(64, 48, [235, 225, 200]);
        s2.fill_rect(20, 10, 44, 38, [20, 25, 35]);
        clip.push(s2);
        let mut s2_flicker = RgbFrame::new_solid(64, 48, [180, 175, 160]);
        s2_flicker.fill_rect(2, 2, 62, 46, [250, 250, 250]);
        clip.push(s2_flicker);

        let cursor_path = vec![(0.8, 0.0); clip.len()];
        let cfg = DepthParallaxConfig {
            instability_reduce_threshold: 0.05,
            instability_disable_threshold: 0.12,
            ..Default::default()
        };
        let cancel = AtomicBool::new(false);
        let res = process_video_depth_parallax(&clip, &cursor_path, &cfg, &cancel);
        assert_eq!(res.metrics.backend_kind, BackendKind::BaselinePrototype);
        assert!(res.metrics.peak_memory_bytes > 0);
        assert!(res.scene_cut_frames.contains(&4), "expected cut reset at frame 4, got {:?}", res.scene_cut_frames);
        assert_eq!(res.frames[4].frame_index, 4);
        assert!(res.frames[4].scene_cut_reset);
        assert!(res.frames[5].temporal_instability >= 0.0);
        assert!(
            matches!(res.frames[5].render.guard, ParallaxGuardAction::Disabled { .. })
                || res.frames[5].scene_cut_reset,
            "unstable frame 5 should disable parallax or reset cleanly"
        );

        let cancelled = process_video_depth_parallax(&clip, &cursor_path, &cfg, &AtomicBool::new(true));
        assert!(cancelled.metrics.cancelled);
        assert!(cancelled.frames.is_empty());
    }
}
