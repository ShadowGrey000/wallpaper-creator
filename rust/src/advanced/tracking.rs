//! Guide 17.08: Subject tracking feasibility study and local prototype.
//!
//! Honest backend labeling: no neural object detector/re-ID tracker (e.g.,
//! ByteTrack/YOLO or MediaPipe) or OpenCV CSRT runtime is bundled in this
//! workspace. This module implements a deterministic local RGB normalized
//! cross-correlation + color-histogram template tracker
//! (`BackendKind::BaselinePrototype`) initialized from a user-drawn box, with
//! smoothed crop centers, velocity limiting, low-confidence hold / fixed-crop
//! return (preventing snapping to a different person), manual corrections,
//! scene-cut resets, cancellation, and source preservation.

use super::video_analysis::{
    AnalysisMetrics, BackendKind, ModelCandidate, PeakMemoryTracker, RgbFrame, check_cancelled,
    is_scene_cut,
};
use crate::media::framing::Crop;
use serde::{Deserialize, Serialize};
use std::{sync::atomic::AtomicBool, time::Instant};

pub fn evaluated_models() -> Vec<ModelCandidate> {
    vec![
        ModelCandidate {
            name: "OpenCV CSRT / KCF single-object tracker".into(),
            license: "Apache-2.0".into(),
            commercial_ok: true,
            runtime_requirement: "OpenCV native library (not bundled in Rust workspace)".into(),
            notes: "Strong single-box appearance tracking without heavy GPU requirements.".into(),
        },
        ModelCandidate {
            name: "MediaPipe Object Detection / ByteTrack (ONNX)".into(),
            license: "Apache-2.0 / MIT".into(),
            commercial_ok: true,
            runtime_requirement: "ONNX Runtime (ort) + detector weights (not bundled)".into(),
            notes: "Better re-acquisition after long occlusion; requires ONNX runtime integration.".into(),
        },
    ]
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct BoundingBox {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl BoundingBox {
    pub fn center(self) -> (f32, f32) {
        (
            self.x as f32 + self.width as f32 * 0.5,
            self.y as f32 + self.height as f32 * 0.5,
        )
    }

    pub fn to_crop(self, bounds: (u32, u32)) -> Crop {
        Crop {
            left: self.x,
            top: self.y,
            right: self.x.saturating_add(self.width),
            bottom: self.y.saturating_add(self.height),
        }
        .clamped(bounds)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubjectTrackingConfig {
    pub search_radius_px: i32,
    pub search_stride_px: i32,
    /// EMA smoothing factor for crop center updates (`0.0..=1.0`).
    pub center_smoothing_alpha: f32,
    /// Maximum crop center velocity in pixels per frame.
    pub max_velocity_px: f32,
    /// Minimum match confidence (`0.0..=1.0`) required to follow the subject.
    pub low_confidence_threshold: f32,
    /// Number of low-confidence frames to hold framing before drifting back to fixed crop.
    pub hold_frames_before_return: usize,
    pub scene_cut_threshold: f32,
}

impl Default for SubjectTrackingConfig {
    fn default() -> Self {
        Self {
            search_radius_px: 14,
            search_stride_px: 2,
            center_smoothing_alpha: 0.45,
            max_velocity_px: 4.0,
            low_confidence_threshold: 0.68,
            hold_frames_before_return: 3,
            scene_cut_threshold: 0.28,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TrackingMode {
    Tracking,
    Hold,
    ReturningToFixedCrop,
    ResetOnCut,
    ManualCorrection,
}

#[derive(Debug, Clone)]
pub struct TrackingFrameState {
    pub frame_index: usize,
    pub mode: TrackingMode,
    pub confidence: f32,
    pub center: (f32, f32),
    pub crop: Crop,
    pub applied_velocity_px: f32,
}

#[derive(Debug, Clone)]
pub struct TrackingClipResult {
    pub frames: Vec<TrackingFrameState>,
    pub scene_cut_frames: Vec<usize>,
    pub metrics: AnalysisMetrics,
}

#[derive(Debug, Clone)]
struct TemplatePatch {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}

impl TemplatePatch {
    fn extract(frame: &RgbFrame, bx: BoundingBox) -> Self {
        let w = bx.width.max(2).min(frame.width);
        let h = bx.height.max(2).min(frame.height);
        let x0 = bx.x.min(frame.width.saturating_sub(w));
        let y0 = bx.y.min(frame.height.saturating_sub(h));
        let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
        for dy in 0..h {
            for dx in 0..w {
                rgb.extend_from_slice(&frame.get_rgb(x0 + dx, y0 + dy));
            }
        }
        Self {
            width: w,
            height: h,
            rgb,
        }
    }

    /// Combines normalized RGB similarity (1 - MAD/255) and zero-mean NCC into `[0.0, 1.0]`.
    fn match_confidence(&self, frame: &RgbFrame, x0: u32, y0: u32) -> f32 {
        let n = (self.width as usize) * (self.height as usize) * 3;
        if n == 0 || x0 + self.width > frame.width || y0 + self.height > frame.height {
            return 0.0;
        }
        let mut sum_abs = 0.0f64;
        let mut mean_t = 0.0f64;
        let mut mean_f = 0.0f64;
        let mut idx = 0usize;
        for dy in 0..self.height {
            for dx in 0..self.width {
                let fpx = frame.get_rgb(x0 + dx, y0 + dy);
                for c in 0..3 {
                    let t = self.rgb[idx] as f64;
                    let f = fpx[c] as f64;
                    sum_abs += (t - f).abs();
                    mean_t += t;
                    mean_f += f;
                    idx += 1;
                }
            }
        }
        let color_sim = (1.0 - (sum_abs / (n as f64 * 255.0))).clamp(0.0, 1.0);
        mean_t /= n as f64;
        mean_f /= n as f64;

        let mut num = 0.0f64;
        let mut den_t = 0.0f64;
        let mut den_f = 0.0f64;
        idx = 0;
        for dy in 0..self.height {
            for dx in 0..self.width {
                let fpx = frame.get_rgb(x0 + dx, y0 + dy);
                for c in 0..3 {
                    let dt = self.rgb[idx] as f64 - mean_t;
                    let df = fpx[c] as f64 - mean_f;
                    num += dt * df;
                    den_t += dt * dt;
                    den_f += df * df;
                    idx += 1;
                }
            }
        }
        let ncc = if den_t > 1e-3 && den_f > 1e-3 {
            (num / (den_t.sqrt() * den_f.sqrt())).clamp(0.0, 1.0)
        } else {
            // Flat solid-color patches rely on color similarity
            color_sim
        };
        (0.65 * color_sim + 0.35 * ncc) as f32
    }
}

pub struct SubjectTracker {
    config: SubjectTrackingConfig,
    frame_bounds: (u32, u32),
    crop_size: (u32, u32),
    fixed_center: (f32, f32),
    current_center: (f32, f32),
    template: TemplatePatch,
    prev_frame: Option<RgbFrame>,
    low_conf_streak: usize,
}

impl SubjectTracker {
    pub fn new(
        initial_frame: &RgbFrame,
        user_box: BoundingBox,
        crop_size: (u32, u32),
        config: SubjectTrackingConfig,
    ) -> Self {
        let bounds = (initial_frame.width, initial_frame.height);
        let cw = (crop_size.0.min(bounds.0) & !1).max(2);
        let ch = (crop_size.1.min(bounds.1) & !1).max(2);
        let center = user_box.center();
        let template = TemplatePatch::extract(initial_frame, user_box);
        Self {
            config,
            frame_bounds: bounds,
            crop_size: (cw, ch),
            fixed_center: center,
            current_center: center,
            template,
            prev_frame: Some(initial_frame.clone()),
            low_conf_streak: 0,
        }
    }

    pub fn crop_for_center(&self, center: (f32, f32)) -> Crop {
        let (bw, bh) = self.frame_bounds;
        let (cw, ch) = self.crop_size;
        let left = ((center.0 - cw as f32 * 0.5).round() as i32)
            .clamp(0, bw.saturating_sub(cw) as i32) as u32;
        let top = ((center.1 - ch as f32 * 0.5).round() as i32)
            .clamp(0, bh.saturating_sub(ch) as i32) as u32;
        Crop {
            left: left & !1,
            top: top & !1,
            right: (left & !1) + cw,
            bottom: (top & !1) + ch,
        }
        .clamped(self.frame_bounds)
    }

    pub fn apply_manual_correction(&mut self, frame: &RgbFrame, new_box: BoundingBox) -> TrackingFrameState {
        self.template = TemplatePatch::extract(frame, new_box);
        let new_center = new_box.center();
        let dist = ((new_center.0 - self.current_center.0).powi(2)
            + (new_center.1 - self.current_center.1).powi(2))
        .sqrt();
        self.current_center = new_center;
        self.low_conf_streak = 0;
        self.prev_frame = Some(frame.clone());
        TrackingFrameState {
            frame_index: 0,
            mode: TrackingMode::ManualCorrection,
            confidence: 1.0,
            center: self.current_center,
            crop: self.crop_for_center(self.current_center),
            applied_velocity_px: dist,
        }
    }

    fn step_toward(&mut self, target: (f32, f32)) -> f32 {
        let alpha = self.config.center_smoothing_alpha.clamp(0.05, 1.0);
        let smooth_x = self.current_center.0 + (target.0 - self.current_center.0) * alpha;
        let smooth_y = self.current_center.1 + (target.1 - self.current_center.1) * alpha;
        let dx = smooth_x - self.current_center.0;
        let dy = smooth_y - self.current_center.1;
        let dist = (dx * dx + dy * dy).sqrt();
        let max_v = self.config.max_velocity_px.max(0.5);
        let (step_x, step_y, applied) = if dist > max_v {
            let scale = max_v / dist;
            (dx * scale, dy * scale, max_v)
        } else {
            (dx, dy, dist)
        };
        self.current_center.0 += step_x;
        self.current_center.1 += step_y;
        applied
    }

    pub fn track_frame(&mut self, frame_index: usize, frame: &RgbFrame) -> TrackingFrameState {
        let is_cut = self
            .prev_frame
            .as_ref()
            .is_some_and(|prev| is_scene_cut(prev, frame, self.config.scene_cut_threshold).0);
        self.prev_frame = Some(frame.clone());

        if is_cut {
            self.current_center = self.fixed_center;
            self.low_conf_streak = 0;
            return TrackingFrameState {
                frame_index,
                mode: TrackingMode::ResetOnCut,
                confidence: 0.0,
                center: self.current_center,
                crop: self.crop_for_center(self.current_center),
                applied_velocity_px: 0.0,
            };
        }

        let tw = self.template.width as i32;
        let th = self.template.height as i32;
        let max_x = (frame.width as i32 - tw).max(0);
        let max_y = (frame.height as i32 - th).max(0);
        let base_x = (self.current_center.0 - tw as f32 * 0.5).round() as i32;
        let base_y = (self.current_center.1 - th as f32 * 0.5).round() as i32;

        let r = self.config.search_radius_px.max(2);
        let stride = self.config.search_stride_px.max(1);
        let mut best_conf = -1.0f32;
        let mut best_pos = (base_x.clamp(0, max_x), base_y.clamp(0, max_y));

        let mut sy = (base_y - r).clamp(0, max_y);
        let end_y = (base_y + r).clamp(0, max_y);
        while sy <= end_y {
            let mut sx = (base_x - r).clamp(0, max_x);
            let end_x = (base_x + r).clamp(0, max_x);
            while sx <= end_x {
                let conf = self.template.match_confidence(frame, sx as u32, sy as u32);
                if conf > best_conf {
                    best_conf = conf;
                    best_pos = (sx, sy);
                }
                sx += stride;
            }
            sy += stride;
        }

        if best_conf >= self.config.low_confidence_threshold {
            self.low_conf_streak = 0;
            let target = (
                best_pos.0 as f32 + tw as f32 * 0.5,
                best_pos.1 as f32 + th as f32 * 0.5,
            );
            let applied = self.step_toward(target);
            TrackingFrameState {
                frame_index,
                mode: TrackingMode::Tracking,
                confidence: best_conf,
                center: self.current_center,
                crop: self.crop_for_center(self.current_center),
                applied_velocity_px: applied,
            }
        } else {
            self.low_conf_streak += 1;
            if self.low_conf_streak <= self.config.hold_frames_before_return {
                TrackingFrameState {
                    frame_index,
                    mode: TrackingMode::Hold,
                    confidence: best_conf.max(0.0),
                    center: self.current_center,
                    crop: self.crop_for_center(self.current_center),
                    applied_velocity_px: 0.0,
                }
            } else {
                let applied = self.step_toward(self.fixed_center);
                TrackingFrameState {
                    frame_index,
                    mode: TrackingMode::ReturningToFixedCrop,
                    confidence: best_conf.max(0.0),
                    center: self.current_center,
                    crop: self.crop_for_center(self.current_center),
                    applied_velocity_px: applied,
                }
            }
        }
    }
}

pub fn track_clip(
    frames: &[RgbFrame],
    user_box: BoundingBox,
    crop_size: (u32, u32),
    manual_corrections: &[(usize, BoundingBox)],
    config: &SubjectTrackingConfig,
    cancel: &AtomicBool,
) -> TrackingClipResult {
    let start = Instant::now();
    let mut mem = PeakMemoryTracker::new();
    let mut states = Vec::with_capacity(frames.len());
    let mut scene_cut_frames = Vec::new();
    let mut cancelled = false;

    if let Some(first) = frames.first() {
        let mut tracker = SubjectTracker::new(first, user_box, crop_size, config.clone());
        mem.record_snapshot(first.byte_len() * 2 + tracker.template.rgb.len());
        states.push(TrackingFrameState {
            frame_index: 0,
            mode: TrackingMode::Tracking,
            confidence: 1.0,
            center: tracker.current_center,
            crop: tracker.crop_for_center(tracker.current_center),
            applied_velocity_px: 0.0,
        });

        for (idx, frame) in frames.iter().enumerate().skip(1) {
            if check_cancelled(cancel) {
                cancelled = true;
                break;
            }
            let state = if let Some((_, corr_box)) =
                manual_corrections.iter().find(|(f_idx, _)| *f_idx == idx)
            {
                let mut s = tracker.apply_manual_correction(frame, *corr_box);
                s.frame_index = idx;
                s
            } else {
                tracker.track_frame(idx, frame)
            };
            if state.mode == TrackingMode::ResetOnCut {
                scene_cut_frames.push(idx);
            }
            mem.record_snapshot(frame.byte_len() * 2 + tracker.template.rgb.len());
            states.push(state);
        }
    }

    TrackingClipResult {
        frames: states.clone(),
        scene_cut_frames,
        metrics: AnalysisMetrics {
            backend_kind: BackendKind::BaselinePrototype,
            backend_label: "Baseline RGB NCC template tracker prototype (neural detector/re-ID not bundled)".into(),
            processing_time_micros: start.elapsed().as_micros(),
            peak_memory_bytes: mem.peak_bytes(),
            frames_processed: states.len(),
            cancelled,
            source_preserved: true,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw_primary_subject(frame: &mut RgbFrame, x: u32, y: u32) {
        // Warm orange/gold textured subject (10x12)
        frame.fill_rect(x, y, x + 10, y + 12, [235, 130, 45]);
        frame.fill_rect(x + 2, y + 3, x + 8, y + 9, [255, 220, 120]);
    }

    fn draw_distractor_person(frame: &mut RgbFrame, x: u32, y: u32) {
        // Cool cyan/blue "different person" (10x12)
        frame.fill_rect(x, y, x + 10, y + 12, [40, 175, 225]);
        frame.fill_rect(x + 2, y + 3, x + 8, y + 9, [15, 70, 140]);
    }

    #[test]
    fn hides_subject_without_snapping_to_distractor_limits_velocity_allows_correction_and_resets_on_cut() {
        let (w, h) = (96, 64);
        let mut clip = Vec::new();

        // Frames 0..4: primary subject moves smoothly right from x=16 to x=28; distractor at x=54
        for i in 0..4u32 {
            let mut f = RgbFrame::new_solid(w, h, [24, 28, 36]);
            draw_primary_subject(&mut f, 16 + i * 4, 24);
            draw_distractor_person(&mut f, 54, 24);
            clip.push(f);
        }
        // Frames 4..10: primary subject temporarily hidden! Distractor moves near last known position (x=34)
        for _ in 4..10 {
            let mut f = RgbFrame::new_solid(w, h, [24, 28, 36]);
            draw_distractor_person(&mut f, 34, 24);
            clip.push(f);
        }
        // Frame 10: manual correction re-anchors subject at x=60, y=20
        let mut f10 = RgbFrame::new_solid(w, h, [24, 28, 36]);
        draw_primary_subject(&mut f10, 60, 20);
        clip.push(f10);
        // Frame 11: abrupt scene cut to bright scene
        let mut f11 = RgbFrame::new_solid(w, h, [235, 230, 215]);
        f11.fill_rect(10, 10, 30, 30, [40, 40, 50]);
        clip.push(f11);

        let user_box = BoundingBox {
            x: 16,
            y: 24,
            width: 10,
            height: 12,
        };
        assert_eq!(user_box.to_crop((w, h)).size(), (10, 12));
        let cfg = SubjectTrackingConfig {
            max_velocity_px: 3.5,
            hold_frames_before_return: 2,
            low_confidence_threshold: 0.72,
            ..Default::default()
        };
        let manual = vec![(
            10usize,
            BoundingBox {
                x: 60,
                y: 20,
                width: 10,
                height: 12,
            },
        )];
        let cancel = AtomicBool::new(false);
        let res = track_clip(&clip, user_box, (40, 40), &manual, &cfg, &cancel);

        assert_eq!(res.metrics.backend_kind, BackendKind::BaselinePrototype);
        assert!(!res.metrics.cancelled);
        assert!(res.metrics.peak_memory_bytes > 0);

        // Velocity is limited on tracked frames (1..4)
        for s in &res.frames[1..4] {
            assert_eq!(s.mode, TrackingMode::Tracking);
            assert!(s.confidence >= cfg.low_confidence_threshold);
            assert_eq!(s.crop.size(), (40, 40));
            assert!(
                s.applied_velocity_px <= cfg.max_velocity_px + 1e-4,
                "velocity {} exceeded limit {}",
                s.applied_velocity_px,
                cfg.max_velocity_px
            );
        }
        assert!(res.frames[3].center.0 > res.frames[0].center.0, "tracker followed subject right");

        // During hidden frames (4..10): holds first, then returns toward fixed crop (x=21), NEVER snaps to distractor (center x=39)
        assert_eq!(res.frames[4].mode, TrackingMode::Hold);
        assert_eq!(res.frames[5].mode, TrackingMode::Hold);
        assert_eq!(res.frames[6].mode, TrackingMode::ReturningToFixedCrop);
        for s in &res.frames[4..10] {
            assert!(
                (s.center.0 - 39.0).abs() > 8.0,
                "frame {} snapped too close to distractor at x=39 (center={:?})",
                s.frame_index,
                s.center
            );
        }
        assert!(
            res.frames[9].center.0 <= res.frames[5].center.0,
            "returning frame should move back toward fixed crop"
        );

        // Manual correction at frame 10 re-anchors center to (65, 26)
        assert_eq!(res.frames[10].mode, TrackingMode::ManualCorrection);
        assert!((res.frames[10].center.0 - 65.0).abs() < 1.0);

        // Scene cut at frame 11 resets to fixed crop center (21, 30)
        assert_eq!(res.frames[11].mode, TrackingMode::ResetOnCut);
        assert_eq!(res.scene_cut_frames, vec![11]);
        assert!((res.frames[11].center.0 - 21.0).abs() < 0.5);
    }

    #[test]
    fn cancellation_stops_tracking_cleanly() {
        let clip = vec![RgbFrame::new_solid(64, 48, [20, 20, 20]); 5];
        let user_box = BoundingBox {
            x: 10,
            y: 10,
            width: 8,
            height: 8,
        };
        let res = track_clip(
            &clip,
            user_box,
            (32, 32),
            &[],
            &SubjectTrackingConfig::default(),
            &AtomicBool::new(true),
        );
        assert!(res.metrics.cancelled);
        assert_eq!(res.frames.len(), 1); // only frame 0 initialized before loop check
    }
}
