//! 17.11 Keyframe editor prototype.
//!
//! Position, opacity, and scale tracks with times stored in seconds,
//! supporting hold, linear, and eased (cubic smoothstep) interpolation,
//! project save/reopen persistence (`keyframes.json`), undoable drag/delete
//! integration with the visual editor, and SceneScript + Web runtime export.

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub const KEYFRAMES_FILE: &str = "keyframes.json";
const TIME_EPSILON: f64 = 1e-4;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Interpolation {
    Hold,
    #[default]
    Linear,
    EaseInOut,
}

impl Interpolation {
    pub const ALL: [Self; 3] = [Self::Hold, Self::Linear, Self::EaseInOut];

    pub fn label(self) -> &'static str {
        match self {
            Self::Hold => "Hold",
            Self::Linear => "Linear",
            Self::EaseInOut => "Ease in-out",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    Position,
    Opacity,
    Scale,
}

impl TrackKind {
    pub const ALL: [Self; 3] = [Self::Position, Self::Opacity, Self::Scale];

    pub fn label(self) -> &'static str {
        match self {
            Self::Position => "Position",
            Self::Opacity => "Opacity",
            Self::Scale => "Scale",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ScalarKeyframe {
    pub time_secs: f64,
    pub value: f64,
    #[serde(default)]
    pub interpolation: Interpolation,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PositionKeyframe {
    pub time_secs: f64,
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub interpolation: Interpolation,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct KeyframeTrackSet {
    pub duration_secs: f64,
    pub looping: bool,
    #[serde(default)]
    pub position: Vec<PositionKeyframe>,
    #[serde(default)]
    pub opacity: Vec<ScalarKeyframe>,
    #[serde(default)]
    pub scale: Vec<ScalarKeyframe>,
}

impl Default for KeyframeTrackSet {
    fn default() -> Self {
        Self {
            duration_secs: 4.0,
            looping: false,
            position: Vec::new(),
            opacity: Vec::new(),
            scale: Vec::new(),
        }
    }
}

impl KeyframeTrackSet {
    pub fn is_empty(&self) -> bool {
        self.position.is_empty() && self.opacity.is_empty() && self.scale.is_empty()
    }

    pub fn normalize(&mut self) {
        if !self.duration_secs.is_finite() || self.duration_secs < 0.0 {
            self.duration_secs = 0.0;
        }
        self.position.retain(|k| k.time_secs.is_finite() && k.x.is_finite() && k.y.is_finite());
        for k in &mut self.position {
            k.time_secs = k.time_secs.max(0.0);
        }
        self.position
            .sort_by(|a, b| a.time_secs.total_cmp(&b.time_secs));

        self.opacity.retain(|k| k.time_secs.is_finite() && k.value.is_finite());
        for k in &mut self.opacity {
            k.time_secs = k.time_secs.max(0.0);
            k.value = k.value.clamp(0.0, 1.0);
        }
        self.opacity
            .sort_by(|a, b| a.time_secs.total_cmp(&b.time_secs));

        self.scale.retain(|k| k.time_secs.is_finite() && k.value.is_finite());
        for k in &mut self.scale {
            k.time_secs = k.time_secs.max(0.0);
            k.value = k.value.clamp(0.05, 10.0);
        }
        self.scale
            .sort_by(|a, b| a.time_secs.total_cmp(&b.time_secs));
    }

    fn effective_time(&self, time_secs: f64) -> f64 {
        let t = if time_secs.is_finite() {
            time_secs.max(0.0)
        } else {
            0.0
        };
        if self.looping && self.duration_secs > 0.0 {
            t % self.duration_secs
        } else {
            t
        }
    }

    pub fn evaluate_opacity(&self, time_secs: f64) -> Option<f64> {
        eval_scalar_track(&self.opacity, self.effective_time(time_secs))
    }

    pub fn evaluate_scale(&self, time_secs: f64) -> Option<f64> {
        eval_scalar_track(&self.scale, self.effective_time(time_secs))
    }

    pub fn evaluate_position(&self, time_secs: f64) -> Option<(f64, f64)> {
        eval_position_track(&self.position, self.effective_time(time_secs))
    }

    pub fn evaluate(&self, time_secs: f64) -> EvaluatedTransform {
        EvaluatedTransform {
            position: self.evaluate_position(time_secs),
            opacity: self.evaluate_opacity(time_secs),
            scale: self.evaluate_scale(time_secs),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Default)]
pub struct EvaluatedTransform {
    pub position: Option<(f64, f64)>,
    pub opacity: Option<f64>,
    pub scale: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct KeyframeTimeline {
    pub version: u32,
    #[serde(default)]
    pub tracks: BTreeMap<String, KeyframeTrackSet>,
}

impl Default for KeyframeTimeline {
    fn default() -> Self {
        Self {
            version: 1,
            tracks: BTreeMap::new(),
        }
    }
}

impl KeyframeTimeline {
    pub fn is_empty(&self) -> bool {
        self.tracks.values().all(KeyframeTrackSet::is_empty)
    }

    pub fn keyframe_count(&self) -> usize {
        self.tracks
            .values()
            .map(|t| t.position.len() + t.opacity.len() + t.scale.len())
            .sum()
    }

    pub fn track_mut(&mut self, target: &str) -> &mut KeyframeTrackSet {
        self.tracks.entry(target.to_owned()).or_default()
    }

    pub fn set_opacity_key(
        &mut self,
        target: &str,
        time_secs: f64,
        value: f64,
        interpolation: Interpolation,
    ) {
        let t = time_secs.max(0.0);
        let v = value.clamp(0.0, 1.0);
        let track = self.track_mut(target);
        if let Some(existing) = track
            .opacity
            .iter_mut()
            .find(|k| (k.time_secs - t).abs() <= TIME_EPSILON)
        {
            existing.value = v;
            existing.interpolation = interpolation;
        } else {
            track.opacity.push(ScalarKeyframe {
                time_secs: t,
                value: v,
                interpolation,
            });
        }
        track.duration_secs = track.duration_secs.max(t);
        track.normalize();
    }

    pub fn set_scale_key(
        &mut self,
        target: &str,
        time_secs: f64,
        value: f64,
        interpolation: Interpolation,
    ) {
        let t = time_secs.max(0.0);
        let v = value.clamp(0.05, 10.0);
        let track = self.track_mut(target);
        if let Some(existing) = track
            .scale
            .iter_mut()
            .find(|k| (k.time_secs - t).abs() <= TIME_EPSILON)
        {
            existing.value = v;
            existing.interpolation = interpolation;
        } else {
            track.scale.push(ScalarKeyframe {
                time_secs: t,
                value: v,
                interpolation,
            });
        }
        track.duration_secs = track.duration_secs.max(t);
        track.normalize();
    }

    pub fn set_position_key(
        &mut self,
        target: &str,
        time_secs: f64,
        x: f64,
        y: f64,
        interpolation: Interpolation,
    ) {
        let t = time_secs.max(0.0);
        let track = self.track_mut(target);
        if let Some(existing) = track
            .position
            .iter_mut()
            .find(|k| (k.time_secs - t).abs() <= TIME_EPSILON)
        {
            existing.x = x;
            existing.y = y;
            existing.interpolation = interpolation;
        } else {
            track.position.push(PositionKeyframe {
                time_secs: t,
                x,
                y,
                interpolation,
            });
        }
        track.duration_secs = track.duration_secs.max(t);
        track.normalize();
    }

    /// Moves a keyframe's timestamp (and optionally value) as a drag operation.
    /// Returns the new sorted index if the keyframe existed.
    pub fn drag_keyframe(
        &mut self,
        target: &str,
        kind: TrackKind,
        index: usize,
        new_time_secs: f64,
        new_scalar_or_x: Option<f64>,
        new_y: Option<f64>,
    ) -> Option<usize> {
        let track = self.tracks.get_mut(target)?;
        let t = new_time_secs.max(0.0);
        match kind {
            TrackKind::Opacity => {
                let key = track.opacity.get_mut(index)?;
                key.time_secs = t;
                if let Some(v) = new_scalar_or_x {
                    key.value = v.clamp(0.0, 1.0);
                }
                let target_v = key.value;
                track.duration_secs = track.duration_secs.max(t);
                track.normalize();
                track
                    .opacity
                    .iter()
                    .position(|k| (k.time_secs - t).abs() <= TIME_EPSILON && (k.value - target_v).abs() <= 1e-6)
            }
            TrackKind::Scale => {
                let key = track.scale.get_mut(index)?;
                key.time_secs = t;
                if let Some(v) = new_scalar_or_x {
                    key.value = v.clamp(0.05, 10.0);
                }
                let target_v = key.value;
                track.duration_secs = track.duration_secs.max(t);
                track.normalize();
                track
                    .scale
                    .iter()
                    .position(|k| (k.time_secs - t).abs() <= TIME_EPSILON && (k.value - target_v).abs() <= 1e-6)
            }
            TrackKind::Position => {
                let key = track.position.get_mut(index)?;
                key.time_secs = t;
                if let Some(x) = new_scalar_or_x {
                    key.x = x;
                }
                if let Some(y) = new_y {
                    key.y = y;
                }
                let (tx, ty) = (key.x, key.y);
                track.duration_secs = track.duration_secs.max(t);
                track.normalize();
                track.position.iter().position(|k| {
                    (k.time_secs - t).abs() <= TIME_EPSILON
                        && (k.x - tx).abs() <= 1e-6
                        && (k.y - ty).abs() <= 1e-6
                })
            }
        }
    }

    pub fn delete_keyframe(&mut self, target: &str, kind: TrackKind, index: usize) -> bool {
        let Some(track) = self.tracks.get_mut(target) else {
            return false;
        };
        let removed = match kind {
            TrackKind::Opacity => {
                if index < track.opacity.len() {
                    track.opacity.remove(index);
                    true
                } else {
                    false
                }
            }
            TrackKind::Scale => {
                if index < track.scale.len() {
                    track.scale.remove(index);
                    true
                } else {
                    false
                }
            }
            TrackKind::Position => {
                if index < track.position.len() {
                    track.position.remove(index);
                    true
                } else {
                    false
                }
            }
        };
        if track.is_empty() {
            self.tracks.remove(target);
        }
        removed
    }

    pub fn set_keyframe_interpolation(
        &mut self,
        target: &str,
        kind: TrackKind,
        index: usize,
        interpolation: Interpolation,
    ) -> bool {
        let Some(track) = self.tracks.get_mut(target) else {
            return false;
        };
        match kind {
            TrackKind::Opacity => {
                let Some(k) = track.opacity.get_mut(index) else {
                    return false;
                };
                k.interpolation = interpolation;
                true
            }
            TrackKind::Scale => {
                let Some(k) = track.scale.get_mut(index) else {
                    return false;
                };
                k.interpolation = interpolation;
                true
            }
            TrackKind::Position => {
                let Some(k) = track.position.get_mut(index) else {
                    return false;
                };
                k.interpolation = interpolation;
                true
            }
        }
    }

    pub fn set_track_timing(&mut self, target: &str, duration_secs: f64, looping: bool) {
        let track = self.track_mut(target);
        track.duration_secs = if duration_secs.is_finite() {
            duration_secs.clamp(0.1, 3600.0)
        } else {
            4.0
        };
        track.looping = looping;
        track.normalize();
    }

    /// Exports `keyframes.json` plus one self-contained SceneScript `.js` file
    /// under `scripts/` per non-empty target track without modifying `scene.json`.
    pub fn export_scene_scripts(&self, project_dir: &Path) -> Result<Vec<PathBuf>> {
        self.save_to_project(project_dir)?;
        if self.is_empty() {
            return Ok(Vec::new());
        }
        let scripts_dir = project_dir.join("scripts");
        fs::create_dir_all(&scripts_dir)
            .with_context(|| format!("Failed to create {}", scripts_dir.display()))?;
        let mut written = Vec::new();
        for (target, track) in &self.tracks {
            if track.is_empty() {
                continue;
            }
            let safe: String = target
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
                .collect();
            let file_name = if safe.is_empty() {
                "creator_keyframes_target.js".to_owned()
            } else {
                format!("creator_keyframes_{safe}.js")
            };
            let script_path = scripts_dir.join(file_name);
            let script = self.export_scenescript(target)?;
            fs::write(&script_path, script)
                .with_context(|| format!("Failed to write {}", script_path.display()))?;
            written.push(script_path);
        }
        Ok(written)
    }

    pub fn evaluate(&self, target: &str, time_secs: f64) -> EvaluatedTransform {
        self.tracks
            .get(target)
            .map(|t| t.evaluate(time_secs))
            .unwrap_or_default()
    }

    pub fn project_file(project_dir: &Path) -> PathBuf {
        project_dir.join(KEYFRAMES_FILE)
    }

    /// Saves `keyframes.json` inside `project_dir` (or removes it if empty so
    /// projects without keyframes stay completely clean).
    pub fn save_to_project(&self, project_dir: &Path) -> Result<()> {
        let path = Self::project_file(project_dir);
        if self.is_empty() {
            if path.exists() {
                fs::remove_file(&path)
                    .with_context(|| format!("Failed to remove empty {}", path.display()))?;
            }
            return Ok(());
        }
        let mut normalized = self.clone();
        for track in normalized.tracks.values_mut() {
            track.normalize();
        }
        let payload = serde_json::to_string_pretty(&normalized)?;
        fs::write(&path, payload)
            .with_context(|| format!("Failed to write {}", path.display()))?;
        Ok(())
    }

    pub fn load_from_project(project_dir: &Path) -> Result<Self> {
        let path = Self::project_file(project_dir);
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(&path)
            .with_context(|| format!("Failed to read {}", path.display()))?;
        let mut parsed: Self = serde_json::from_str(&raw)
            .with_context(|| format!("Invalid keyframes JSON in {}", path.display()))?;
        ensure!(parsed.version == 1, "Unsupported keyframes version {}", parsed.version);
        for track in parsed.tracks.values_mut() {
            track.normalize();
        }
        Ok(parsed)
    }

    /// Generates a self-contained Wallpaper Engine SceneScript runtime snippet
    /// that evaluates the target's position, opacity, and scale keyframes in seconds.
    pub fn export_scenescript(&self, target: &str) -> Result<String> {
        let track = self.tracks.get(target).cloned().unwrap_or_default();
        let data_json = serde_json::to_string(&track)?;
        Ok(format!(
            r#"'use strict';
// Generated by Wallpaper Creator 17.11 Keyframe Editor (times in seconds).
const CREATOR_KEYFRAMES = {data_json};

function _ease(mode, u) {{
    if (mode === 'hold') return 0;
    if (mode === 'ease_in_out') return u * u * (3 - 2 * u);
    return u;
}}

function _effectiveTime(t) {{
    const clamped = Number.isFinite(t) ? Math.max(0, t) : 0;
    if (CREATOR_KEYFRAMES.looping && CREATOR_KEYFRAMES.duration_secs > 0) {{
        return clamped % CREATOR_KEYFRAMES.duration_secs;
    }}
    return clamped;
}}

function _evalScalar(keys, t) {{
    if (!keys || keys.length === 0) return null;
    if (t <= keys[0].time_secs) return keys[0].value;
    const last = keys[keys.length - 1];
    if (t >= last.time_secs) return last.value;
    for (let i = 0; i < keys.length - 1; i++) {{
        const a = keys[i];
        const b = keys[i + 1];
        if (t >= a.time_secs && t <= b.time_secs) {{
            const span = b.time_secs - a.time_secs;
            if (span <= 1e-9 || a.interpolation === 'hold') return a.value;
            const u = _ease(a.interpolation, (t - a.time_secs) / span);
            return a.value + (b.value - a.value) * u;
        }}
    }}
    return last.value;
}}

function _evalPosition(keys, t) {{
    if (!keys || keys.length === 0) return null;
    if (t <= keys[0].time_secs) return [keys[0].x, keys[0].y];
    const last = keys[keys.length - 1];
    if (t >= last.time_secs) return [last.x, last.y];
    for (let i = 0; i < keys.length - 1; i++) {{
        const a = keys[i];
        const b = keys[i + 1];
        if (t >= a.time_secs && t <= b.time_secs) {{
            const span = b.time_secs - a.time_secs;
            if (span <= 1e-9 || a.interpolation === 'hold') return [a.x, a.y];
            const u = _ease(a.interpolation, (t - a.time_secs) / span);
            return [a.x + (b.x - a.x) * u, a.y + (b.y - a.y) * u];
        }}
    }}
    return [last.x, last.y];
}}

export function evaluateKeyframes(timeSecs) {{
    const t = _effectiveTime(timeSecs);
    return {{
        position: _evalPosition(CREATOR_KEYFRAMES.position, t),
        opacity: _evalScalar(CREATOR_KEYFRAMES.opacity, t),
        scale: _evalScalar(CREATOR_KEYFRAMES.scale, t)
    }};
}}

export function update(value) {{
    const state = evaluateKeyframes(typeof engine !== 'undefined' ? engine.runtime : 0);
    if (typeof thisLayer !== 'undefined' && thisLayer) {{
        if (state.opacity !== null) thisLayer.alpha = state.opacity;
        if (state.scale !== null && thisLayer.scale) {{
            thisLayer.scale = new Vec3(state.scale, state.scale, 1);
        }}
        if (state.position !== null && thisLayer.origin) {{
            thisLayer.origin = new Vec3(state.position[0], state.position[1], thisLayer.origin.z || 0);
        }}
    }}
    return state.opacity !== null ? state.opacity : value;
}}
"#
        ))
    }
}

fn interpolate_u(mode: Interpolation, u: f64) -> f64 {
    let clamped = u.clamp(0.0, 1.0);
    match mode {
        Interpolation::Hold => 0.0,
        Interpolation::Linear => clamped,
        Interpolation::EaseInOut => clamped * clamped * (3.0 - 2.0 * clamped),
    }
}

fn eval_scalar_track(keys: &[ScalarKeyframe], t: f64) -> Option<f64> {
    let first = keys.first()?;
    if t <= first.time_secs {
        return Some(first.value);
    }
    let last = keys.last()?;
    if t >= last.time_secs {
        return Some(last.value);
    }
    for pair in keys.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if t >= a.time_secs && t <= b.time_secs {
            let span = b.time_secs - a.time_secs;
            if span <= 1e-9 || a.interpolation == Interpolation::Hold {
                return Some(a.value);
            }
            let u = interpolate_u(a.interpolation, (t - a.time_secs) / span);
            return Some(a.value + (b.value - a.value) * u);
        }
    }
    Some(last.value)
}

fn eval_position_track(keys: &[PositionKeyframe], t: f64) -> Option<(f64, f64)> {
    let first = keys.first()?;
    if t <= first.time_secs {
        return Some((first.x, first.y));
    }
    let last = keys.last()?;
    if t >= last.time_secs {
        return Some((last.x, last.y));
    }
    for pair in keys.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if t >= a.time_secs && t <= b.time_secs {
            let span = b.time_secs - a.time_secs;
            if span <= 1e-9 || a.interpolation == Interpolation::Hold {
                return Some((a.x, a.y));
            }
            let u = interpolate_u(a.interpolation, (t - a.time_secs) / span);
            return Some((a.x + (b.x - a.x) * u, a.y + (b.y - a.y) * u));
        }
    }
    Some((last.x, last.y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn opacity_linear_reaches_half_at_one_second_and_matches_after_reopen() -> Result<()> {
        let dir = tempdir()?;
        let mut timeline = KeyframeTimeline::default();
        timeline.set_opacity_key("clock", 0.0, 0.0, Interpolation::Linear);
        timeline.set_opacity_key("clock", 2.0, 1.0, Interpolation::Linear);

        let mid = timeline.evaluate("clock", 1.0).opacity.unwrap();
        assert!((mid - 0.5).abs() < 1e-9, "expected 0.5 at 1.0s, got {mid}");

        timeline.save_to_project(dir.path())?;
        let reopened = KeyframeTimeline::load_from_project(dir.path())?;
        assert_eq!(reopened, timeline);
        let mid_reopened = reopened.evaluate("clock", 1.0).opacity.unwrap();
        assert!(
            (mid_reopened - 0.5).abs() < 1e-9,
            "expected 0.5 after reopen, got {mid_reopened}"
        );
        Ok(())
    }

    #[test]
    fn supports_hold_linear_eased_position_scale_drag_delete_and_scenescript_export() -> Result<()> {
        let mut timeline = KeyframeTimeline::default();
        // Hold interpolation on scale
        timeline.set_scale_key("clock", 0.0, 1.0, Interpolation::Hold);
        timeline.set_scale_key("clock", 2.0, 1.5, Interpolation::Hold);
        assert!((timeline.evaluate("clock", 1.5).scale.unwrap() - 1.0).abs() < 1e-9);
        assert!((timeline.evaluate("clock", 2.0).scale.unwrap() - 1.5).abs() < 1e-9);

        // EaseInOut interpolation on position
        timeline.set_position_key("clock", 0.0, 0.0, 0.0, Interpolation::EaseInOut);
        timeline.set_position_key("clock", 2.0, 100.0, 200.0, Interpolation::EaseInOut);
        let q = timeline.evaluate("clock", 0.5).position.unwrap();
        // u=0.25 -> smoothstep = 0.25^2 * (3 - 0.5) = 0.15625
        assert!((q.0 - 15.625).abs() < 1e-6);
        assert!((q.1 - 31.25).abs() < 1e-6);

        // Drag keyframe to a new timestamp and value
        let new_idx = timeline
            .drag_keyframe("clock", TrackKind::Scale, 1, 4.0, Some(2.0), None)
            .expect("dragged index");
        assert_eq!(new_idx, 1);
        assert!((timeline.evaluate("clock", 4.0).scale.unwrap() - 2.0).abs() < 1e-9);

        // Delete keyframe
        assert!(timeline.delete_keyframe("clock", TrackKind::Scale, 1));
        assert_eq!(timeline.tracks["clock"].scale.len(), 1);

        // Export SceneScript contains evaluateKeyframes and update
        let script = timeline.export_scenescript("clock")?;
        assert!(script.contains("export function evaluateKeyframes"));
        assert!(script.contains("export function update"));
        Ok(())
    }
}
