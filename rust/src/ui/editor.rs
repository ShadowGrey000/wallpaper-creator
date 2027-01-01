mod canvas;
mod timeline;

use super::*;
use crate::lut::Lut3d;
#[cfg(test)]
use anyhow::Context as _;
use egui::{ColorImage, Pos2, Rect, Sense, Stroke, TextureHandle, pos2};
use std::collections::BTreeMap;

// ============================================================
// 08.01 Canvas coordinate conversion (zoom, letterbox, crop)
// ============================================================
#[derive(Clone, Debug)]
pub struct CanvasViewport {
    pub output_size: [f32; 2],
    /// Normalized crop bounds `[left, top, right, bottom]` inside `[0, 1]`.
    pub crop: [f32; 4],
    pub preview_rect: Rect,
}

impl CanvasViewport {
    pub fn new(output_w: f32, output_h: f32, container: Rect, zoom: f32) -> Self {
        let out_w = output_w.max(1.0);
        let out_h = output_h.max(1.0);
        let z = zoom.clamp(0.1, 4.0);
        let fit = (container.width() / out_w).min(container.height() / out_h);
        let draw_w = out_w * fit * z;
        let draw_h = out_h * fit * z;
        let preview_rect = Rect::from_center_size(container.center(), vec2(draw_w, draw_h));
        Self {
            output_size: [out_w, out_h],
            crop: [0.0, 0.0, 1.0, 1.0],
            preview_rect,
        }
    }

    pub fn pixels_per_output(&self) -> (f32, f32) {
        let cw = (self.crop[2] - self.crop[0]).max(0.01);
        let ch = (self.crop[3] - self.crop[1]).max(0.01);
        (
            (self.preview_rect.width() / (self.output_size[0] * cw)).max(0.0001),
            (self.preview_rect.height() / (self.output_size[1] * ch)).max(0.0001),
        )
    }

    pub fn preview_delta_to_output(&self, dx: f32, dy: f32) -> (f32, f32) {
        let (sx, sy) = self.pixels_per_output();
        (dx / sx, dy / sy)
    }

    pub fn output_to_preview(&self, ox: f32, oy: f32) -> Pos2 {
        let cw = (self.crop[2] - self.crop[0]).max(0.01);
        let ch = (self.crop[3] - self.crop[1]).max(0.01);
        let u = ((ox / self.output_size[0]) - self.crop[0]) / cw;
        let v = ((oy / self.output_size[1]) - self.crop[1]) / ch;
        pos2(
            self.preview_rect.left() + u * self.preview_rect.width(),
            self.preview_rect.top() + v * self.preview_rect.height(),
        )
    }

    pub fn preview_to_output(&self, p: Pos2) -> (f32, f32) {
        let cw = (self.crop[2] - self.crop[0]).max(0.01);
        let ch = (self.crop[3] - self.crop[1]).max(0.01);
        let u = (p.x - self.preview_rect.left()) / self.preview_rect.width().max(0.0001);
        let v = (p.y - self.preview_rect.top()) / self.preview_rect.height().max(0.0001);
        (
            (self.crop[0] + u * cw) * self.output_size[0],
            (self.crop[1] + v * ch) * self.output_size[1],
        )
    }
}

// ============================================================
// 08.02 Layer ordering, visibility, locks & dependency rules
// ============================================================
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayerKind {
    Video,
    Effect,
    Particle,
    Widget,
    Audio,
    Other,
}

#[derive(Clone, Debug)]
pub struct LayerNode {
    pub id: i64,
    pub name: String,
    pub kind: LayerKind,
    pub visible: bool,
    pub locked: bool,
    pub prop_visible: Option<String>,
    pub must_stay_before: Vec<String>,
    pub must_stay_after: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct LayerStack {
    pub nodes: Vec<LayerNode>,
    pub warning: Option<String>,
}

fn short_name(raw: &str) -> &str {
    raw.strip_prefix("Resonant Kit - ").unwrap_or(raw)
}

fn classify_node(id: i64, name: String, visible: bool, prop_visible: Option<String>) -> LayerNode {
    let base = name
        .strip_prefix(COPY_PREFIX)
        .unwrap_or_else(|| short_name(&name));
    let mut must_stay_before = Vec::new();
    let mut must_stay_after = Vec::new();
    let mut locked = false;

    let kind = if base == "Wallpaper video" {
        locked = true;
        LayerKind::Video
    } else if base.starts_with("Fog") || base.starts_with("Dust") {
        LayerKind::Particle
    } else if matches!(
        base,
        "Film grain"
            | "Breathing and camera movement"
            | "Kaleidoscope"
            | "Cinematic LUT"
            | "Selective monochrome"
            | "Dream diffusion"
            | "Depth of field"
            | "Chromatic aberration"
            | "Lens flare"
            | "Pixelation"
            | "VHS"
            | "CRT display"
            | "Letterbox"
            | "Rain on glass"
            | "Water ripples"
    ) || base.starts_with("Scene grading")
    {
        must_stay_before.extend(
            ["Custom title", "Local clock", "Weekday and date"]
                .into_iter()
                .map(str::to_owned),
        );
        LayerKind::Effect
    } else if base == "Water ripple input" {
        must_stay_after.push("Water ripples".into());
        must_stay_before.push("Custom title".into());
        LayerKind::Other
    } else if base == "Calendar heading" || base == "Calendar days" {
        must_stay_after.push("Calendar card".into());
        LayerKind::Widget
    } else if base == "Wallpaper audio" {
        LayerKind::Audio
    } else if base.contains("title")
        || base.contains("clock")
        || base.contains("date")
        || base.contains("Calendar")
        || base.contains("button")
    {
        LayerKind::Widget
    } else {
        LayerKind::Other
    };

    LayerNode {
        id,
        name,
        kind,
        visible,
        locked,
        prop_visible,
        must_stay_before,
        must_stay_after,
    }
}

const COPY_PREFIX: &str = "Wallpaper Creator copy - ";

/// Only the kit's standalone fog and dust emitters have this supported shape.
fn copyable_particle(layer: &Value) -> bool {
    let keys_match = |value: &Value, supported: &[&str]| {
        value
            .as_object()
            .is_some_and(|obj| obj.keys().all(|key| supported.contains(&key.as_str())))
    };
    matches!(
        layer["particle"].as_str(),
        Some(
            "particles/resonant_kit/presets/fog1_wind.json"
                | "particles/resonant_kit/presets/dust_motes_0_wind.json"
                | "particles/resonant_kit/presets/fog1.json"
                | "particles/resonant_kit/presets/dust_motes_0.json"
        )
    ) && keys_match(
        layer,
        &[
            "id",
            "name",
            "origin",
            "angles",
            "scale",
            "visible",
            "particle",
            "instanceoverride",
            "parallaxDepth",
            "disablepropagation",
            "solid",
        ],
    ) && keys_match(
        &layer["instanceoverride"],
        &["id", "alpha", "colorn", "count", "rate", "size", "speed"],
    ) && layer["instanceoverride"]["id"].as_i64().is_some()
        && [
            &layer["visible"],
            &layer["instanceoverride"]["alpha"],
            &layer["instanceoverride"]["colorn"],
        ]
        .into_iter()
        .all(|value| !value.is_object() || keys_match(value, &["user", "value"]))
}

fn particle_copy(source: &Value, id: i64, values: &Values) -> Option<Value> {
    if !copyable_particle(source) {
        return None;
    }
    let origin: Vec<_> = source["origin"]
        .as_str()?
        .split_whitespace()
        .map(str::parse::<f64>)
        .collect::<std::result::Result<_, _>>()
        .ok()?;
    let &[x, y, z] = origin.as_slice() else {
        return None;
    };
    if !origin.iter().all(|value| value.is_finite()) {
        return None;
    }
    let mut copy = source.clone();
    fn detach(binding: &mut Value, values: &Values) {
        if let Some(key) = binding["user"].as_str() {
            *binding = values
                .get(key)
                .or_else(|| {
                    key.strip_prefix("resonant_").map_or_else(
                        || values.get(&format!("resonant_{key}")),
                        |alias| values.get(alias),
                    )
                })
                .unwrap_or(&binding["value"])
                .clone();
        }
    }
    detach(&mut copy["visible"], values);
    detach(&mut copy["instanceoverride"]["alpha"], values);
    detach(&mut copy["instanceoverride"]["colorn"], values);
    copy["id"] = json!(id);
    copy["instanceoverride"]["id"] = json!(id.checked_add(1)?);
    let name = source["name"].as_str()?;
    let label = name
        .strip_prefix(COPY_PREFIX)
        .unwrap_or_else(|| short_name(name));
    let label = label.split(" (layer ").next()?;
    copy["name"] = json!(format!("{COPY_PREFIX}{label} (layer {id})"));
    copy["origin"] = json!(format!("{} {} {z}", x + 24.0, y - 24.0));
    Some(copy)
}

fn scene_node(layer: &Value) -> Option<LayerNode> {
    let id = layer["id"].as_i64()?;
    let name = layer["name"].as_str().unwrap_or("Layer").to_owned();
    let (visible, prop) = match &layer["visible"] {
        Value::Bool(b) => (*b, None),
        Value::Object(map) => (
            map.get("value").and_then(Value::as_bool).unwrap_or(true),
            map.get("user").and_then(Value::as_str).map(str::to_owned),
        ),
        _ => (true, None),
    };
    Some(classify_node(id, name, visible, prop))
}

impl LayerStack {
    #[cfg(test)]
    pub fn from_project(path: &Path) -> Result<Self> {
        Self::from_scene(&project::read_editor_scene(path)?).context("Missing scene layers.")
    }

    fn from_scene(scene: &Value) -> Option<Self> {
        Some(Self {
            nodes: scene["objects"]
                .as_array()?
                .iter()
                .filter_map(scene_node)
                .collect(),
            warning: None,
        })
    }

    pub fn from_kit(kit: &Kit) -> Self {
        let mut nodes = vec![classify_node(1, "Wallpaper video".into(), true, None)];
        if let Some(layers) = kit.data["layers"].as_array() {
            for layer in layers {
                let id = layer.get("id").and_then(Value::as_i64).unwrap_or(0);
                let name = layer["name"].as_str().unwrap_or("Layer").to_owned();
                let (visible, prop) = match &layer["visible"] {
                    Value::Bool(b) => (*b, None),
                    Value::Object(map) => (
                        map.get("value").and_then(Value::as_bool).unwrap_or(true),
                        map.get("user").and_then(Value::as_str).map(str::to_owned),
                    ),
                    _ => (true, None),
                };
                nodes.push(classify_node(id, name, visible, prop));
            }
        }
        Self {
            nodes,
            warning: None,
        }
    }

    pub fn ordered_ids(&self) -> Vec<i64> {
        self.nodes.iter().map(|n| n.id).collect()
    }

    pub fn locks_map(&self) -> BTreeMap<i64, bool> {
        self.nodes.iter().map(|n| (n.id, n.locked)).collect()
    }

    pub fn visibilities_map(&self) -> BTreeMap<i64, bool> {
        self.nodes.iter().map(|n| (n.id, n.visible)).collect()
    }

    pub fn apply_snapshot(
        &mut self,
        order: &[i64],
        locks: &BTreeMap<i64, bool>,
        vis: &BTreeMap<i64, bool>,
    ) {
        let mut map: BTreeMap<i64, LayerNode> = self.nodes.drain(..).map(|n| (n.id, n)).collect();
        let mut restored = Vec::with_capacity(map.len());
        for &id in order {
            if let Some(mut node) = map.remove(&id) {
                if let Some(&l) = locks.get(&id) {
                    node.locked = l;
                }
                if let Some(&v) = vis.get(&id) {
                    node.visible = v;
                }
                restored.push(node);
            }
        }
        restored.extend(map.into_values());
        self.nodes = restored;
    }

    pub fn try_move(&mut self, from: usize, to: usize) -> std::result::Result<(), String> {
        if from >= self.nodes.len() || to >= self.nodes.len() || from == to {
            return Ok(());
        }
        if self.nodes[from].locked {
            let msg = format!(
                "'{}' is locked and cannot be moved.",
                short_name(&self.nodes[from].name)
            );
            self.warning = Some(msg.clone());
            return Err(msg);
        }
        if self.nodes[to].locked {
            let msg = format!(
                "Cannot swap with locked layer '{}'.",
                short_name(&self.nodes[to].name)
            );
            self.warning = Some(msg.clone());
            return Err(msg);
        }
        if to == 0 && self.nodes[0].kind == LayerKind::Video {
            let msg = "Layers cannot move beneath 'Wallpaper video'.".to_owned();
            self.warning = Some(msg.clone());
            return Err(msg);
        }

        let mut trial = self.nodes.clone();
        let item = trial.remove(from);
        trial.insert(to, item);

        for (i, node) in trial.iter().enumerate() {
            for target in &node.must_stay_before {
                if let Some(j) = trial.iter().position(|n| short_name(&n.name) == target)
                    && i > j {
                        let msg = format!(
                            "Blocked: '{}' must stay before '{target}'.",
                            short_name(&node.name)
                        );
                        self.warning = Some(msg.clone());
                        return Err(msg);
                    }
            }
            for target in &node.must_stay_after {
                if let Some(j) = trial.iter().position(|n| short_name(&n.name) == target)
                    && i < j {
                        let msg = format!(
                            "Blocked: '{}' must stay after '{target}'.",
                            short_name(&node.name)
                        );
                        self.warning = Some(msg.clone());
                        return Err(msg);
                    }
            }
        }

        self.nodes = trial;
        self.warning = None;
        Ok(())
    }
}

// ============================================================
// 08.04 Reversible command history with gesture coalescing
// ============================================================
#[derive(Clone, Debug, PartialEq)]
pub struct EditorSnapshot {
    pub values: Values,
    pub layer_order: Vec<i64>,
    pub copies: BTreeMap<i64, Value>,
    pub locks: BTreeMap<i64, bool>,
    pub visibilities: BTreeMap<i64, bool>,
    pub keyframes: crate::keyframes::KeyframeTimeline,
}

#[derive(Clone, Debug)]
struct Command {
    #[allow(dead_code)]
    label: String,
    coalesce_id: Option<String>,
    before: EditorSnapshot,
    after: EditorSnapshot,
    states: (u64, u64),
}

#[derive(Clone, Debug)]
#[derive(Default)]
pub struct History {
    undo_stack: Vec<Command>,
    redo_stack: Vec<Command>,
    active_gesture: Option<(String, EditorSnapshot, EditorSnapshot)>,
    /// Identifies the current state. Every new edit gets an ID that was never used before,
    /// so undoing back to the saved state is clean and a different edit never is.
    state: u64,
    saved_state: u64,
    last_state: u64,
}


impl History {
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }
    pub fn is_dirty(&self) -> bool {
        self.state != self.saved_state
    }
    pub fn mark_saved(&mut self) {
        self.saved_state = self.state;
        // A saved state must stay reachable, so later edits start a new undo step.
        if let Some(last) = self.undo_stack.last_mut() {
            last.coalesce_id = None;
        }
    }

    pub fn begin_gesture(&mut self, label: impl Into<String>, before: EditorSnapshot) {
        self.active_gesture = Some((label.into(), before.clone(), before));
    }

    pub fn update_gesture(&mut self, current: EditorSnapshot) {
        if let Some((_, _, after)) = &mut self.active_gesture {
            *after = current;
        }
    }

    pub fn commit_gesture(&mut self) -> bool {
        let Some((label, before, after)) = self.active_gesture.take() else {
            return false;
        };
        if before == after {
            return false;
        }
        self.redo_stack.clear();
        self.undo_stack.push(Command {
            label,
            coalesce_id: None,
            before,
            after,
            states: (self.state, self.last_state + 1),
        });
        self.last_state += 1;
        self.state = self.last_state;
        true
    }

    pub fn record(
        &mut self,
        label: impl Into<String>,
        coalesce_id: Option<&str>,
        before: EditorSnapshot,
        after: EditorSnapshot,
    ) {
        if before == after {
            return;
        }
        self.redo_stack.clear();
        if let Some(cid) = coalesce_id
            && let Some(last) = self.undo_stack.last_mut()
            && last.coalesce_id.as_deref() == Some(cid)
        {
            last.after = after;
            self.last_state += 1;
            last.states.1 = self.last_state;
            self.state = self.last_state;
            return;
        }
        self.undo_stack.push(Command {
            label: label.into(),
            coalesce_id: coalesce_id.map(str::to_owned),
            before,
            after,
            states: (self.state, self.last_state + 1),
        });
        self.last_state += 1;
        self.state = self.last_state;
    }

    pub fn undo(&mut self) -> Option<EditorSnapshot> {
        let cmd = self.undo_stack.pop()?;
        let snap = cmd.before.clone();
        self.state = cmd.states.0;
        self.redo_stack.push(cmd);
        Some(snap)
    }

    pub fn redo(&mut self) -> Option<EditorSnapshot> {
        let cmd = self.redo_stack.pop()?;
        let snap = cmd.after.clone();
        self.state = cmd.states.1;
        self.undo_stack.push(cmd);
        Some(snap)
    }
}

// ============================================================
// 08.08 Before/after synchronized frame comparison
// ============================================================
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompareView {
    Split,
    Before,
    After,
}

pub struct DecodedPair {
    pub generation: u64,
    pub timestamp: f64,
    pub original: ColorImage,
    pub edited: ColorImage,
}

struct ReadyTextures {
    original: TextureHandle,
    edited: TextureHandle,
}

pub struct BeforeAfter {
    pub timestamp: f64,
    pub duration: f64,
    pub divider: f32,
    pub view_mode: CompareView,
    pub generation: u64,
    cancel: Option<Arc<AtomicBool>>,
    rx: Option<Receiver<Result<DecodedPair, String>>>,
    textures: Option<ReadyTextures>,
    error: Option<String>,
    last_decoded_ts: Option<f64>,
}

impl Default for BeforeAfter {
    fn default() -> Self {
        Self {
            timestamp: 0.0,
            duration: 10.0,
            divider: 0.5,
            view_mode: CompareView::Split,
            generation: 0,
            cancel: None,
            rx: None,
            textures: None,
            error: None,
            last_decoded_ts: None,
        }
    }
}

impl BeforeAfter {
    pub fn unavailable_effects(values: &Values) -> Vec<&'static str> {
        let on = |k: &str| values.get(k).and_then(Value::as_bool).unwrap_or(false);
        let mut list = Vec::new();
        if on("resonant_bloom_enabled") {
            list.push("Bloom");
        }
        if on("resonant_glitch_enabled") {
            list.push("Glitch");
        }
        if on("resonant_rain_glass_enabled") {
            list.push("Rain on glass");
        }
        if on("resonant_water_ripples_enabled") {
            list.push("Water ripples");
        }
        if on("resonant_cursor_flashlight_enabled") {
            list.push("Cursor flashlight & blur");
        }
        if on("resonant_cursor_distort_enabled") {
            list.push("Cursor distortion");
        }
        if on("resonant_crt_enabled") {
            list.push("CRT curvature");
        }
        if on("resonant_dof_enabled") {
            list.push("Depth of field");
        }
        if on("resonant_ca_enabled") {
            list.push("Chromatic aberration");
        }
        if on("resonant_flare_enabled") {
            list.push("Lens flare");
        }
        if on("resonant_selmono_enabled") {
            list.push("Selective monochrome");
        }
        if on("resonant_vhs_enabled") {
            list.push("VHS");
        }
        if on("resonant_pixel_enabled") {
            list.push("Pixelation");
        }
        if on("resonant_letterbox_enabled") {
            list.push("Letterbox");
        }
        if on("resonant_dream_enabled") {
            list.push("Dream diffusion");
        }
        if on("resonant_camera_enabled") {
            list.push("Breathing & camera movement");
        }
        if on("resonant_kaleido_enabled") {
            list.push("Kaleidoscope");
        }
        if on("resonant_visualizer_enabled") {
            list.push("Audio spectrum");
        }
        if on("resonant_show_fog") || on("resonant_show_dust") {
            list.push("Fog / Dust particles");
        }
        list
    }

    pub fn accept_result(&mut self, pair: DecodedPair, ctx: Option<&egui::Context>) -> bool {
        if pair.generation != self.generation {
            return false;
        }
        self.last_decoded_ts = Some(pair.timestamp);
        self.error = None;
        if let Some(ctx) = ctx {
            let original =
                ctx.load_texture("editor-before", pair.original, egui::TextureOptions::LINEAR);
            let edited =
                ctx.load_texture("editor-after", pair.edited, egui::TextureOptions::LINEAR);
            self.textures = Some(ReadyTextures {
                original,
                edited,
            });
        }
        true
    }

    pub fn request_decode(
        &mut self,
        video_path: PathBuf,
        timestamp: f64,
        values: Values,
        lut: Option<Lut3d>,
        ctx: egui::Context,
    ) {
        if let Some(c) = self.cancel.take() {
            c.store(true, Ordering::Relaxed);
        }
        self.generation += 1;
        let generation = self.generation;
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(cancel.clone());
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.timestamp = timestamp;

        thread::spawn(move || {
            let result = decode_and_grade(
                &video_path,
                timestamp,
                &values,
                lut.as_ref(),
                generation,
                &cancel,
            )
            .map_err(|e| format!("{e:#}"));
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(Ok(pair)) => {
                    let _ = self.accept_result(pair, Some(ctx));
                    self.rx = None;
                }
                Ok(Err(err)) => {
                    self.error = Some(err);
                    self.rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => (),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.rx = None;
                }
            }
        }
    }
}

fn decode_and_grade(
    video_path: &Path,
    timestamp: f64,
    values: &Values,
    lut: Option<&Lut3d>,
    generation: u64,
    cancel: &AtomicBool,
) -> Result<DecodedPair> {
    let dir = tempfile::tempdir()?;
    let frame_path = dir.path().join("frame.jpg");
    let mut cmd = media::command("ffmpeg");
    cmd.args([
        "-loglevel",
        "error",
        "-y",
        "-ss",
        &format!("{:.3}", timestamp.max(0.0)),
        "-i",
    ])
    .arg(video_path)
    .args([
        "-frames:v",
        "1",
        "-vf",
        "scale='min(960,iw)':-2",
        "-q:v",
        "3",
    ])
    .arg(&frame_path);
    media::run(cmd, cancel, Some(Duration::from_secs(15)), |_| {})?;
    let rgb = image::open(&frame_path)?.to_rgba8();
    let (w, h) = rgb.dimensions();
    let original = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgb.as_raw());

    let mut graded = rgb.clone();
    let f = |k: &str, d: f32| values.get(k).and_then(Value::as_f64).unwrap_or(d as f64) as f32;
    let exposure = f("resonant_scene_exposure", 0.0).exp2();
    let contrast = f("resonant_scene_contrast", 1.0);
    let saturation = f("resonant_scene_saturation", 1.0);
    let grade_mix = f("resonant_scene_grade_mix", 1.0).clamp(0.0, 1.0);
    let vignette_on = values
        .get("resonant_vignette_enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let vignette_str = if vignette_on {
        f("resonant_vignette_strength", 0.0)
    } else {
        0.0
    };
    let lut_on = values
        .get("resonant_lut_enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let lut_mix = if lut_on {
        f("resonant_lut_intensity", 0.75).clamp(0.0, 1.0)
    } else {
        0.0
    };

    for y in 0..h {
        let ny = (y as f32 / h.max(1) as f32) * 2.0 - 1.0;
        for x in 0..w {
            let nx = (x as f32 / w.max(1) as f32) * 2.0 - 1.0;
            let px = graded.get_pixel_mut(x, y);
            let orig = [
                px[0] as f32 / 255.0,
                px[1] as f32 / 255.0,
                px[2] as f32 / 255.0,
            ];
            let mut c = orig;
            for ch in &mut c {
                *ch = ((*ch * exposure - 0.45) * contrast + 0.45).max(0.0);
            }
            let luma = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            for ch in &mut c {
                *ch = (luma + (*ch - luma) * saturation).max(0.0);
            }
            for i in 0..3 {
                c[i] = orig[i] + (c[i] - orig[i]) * grade_mix;
            }
            if lut_mix > 0.001
                && let Some(table) = lut
            {
                let mapped = table.sample(c);
                for i in 0..3 {
                    c[i] = c[i] + (mapped[i] - c[i]) * lut_mix;
                }
            }
            if vignette_str > 0.001 {
                let r = (nx * nx + ny * ny).sqrt();
                let v = ((r - 0.65) / 0.85).clamp(0.0, 1.0) * vignette_str;
                for ch in &mut c {
                    *ch *= 1.0 - v;
                }
            }
            px[0] = (c[0].clamp(0.0, 1.0) * 255.0).round() as u8;
            px[1] = (c[1].clamp(0.0, 1.0) * 255.0).round() as u8;
            px[2] = (c[2].clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    let edited = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], graded.as_raw());
    Ok(DecodedPair {
        generation,
        timestamp,
        original,
        edited,
    })
}

// ============================================================
// Visual Editor UI state & 3-pane workspace
// ============================================================
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditableWidget {
    Title,
    Clock,
    Date,
    FlipClock,
}

impl EditableWidget {
    pub fn label(self) -> &'static str {
        match self {
            Self::Title => "Title",
            Self::Clock => "Clock",
            Self::Date => "Date",
            Self::FlipClock => "Flip clock",
        }
    }
    pub fn keyframe_target(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Clock => "clock",
            Self::Date => "date",
            Self::FlipClock => "flip_clock",
        }
    }
    fn offset_keys(self) -> (&'static str, &'static str) {
        match self {
            Self::Title => ("resonant_title_offset_x", "resonant_title_offset_y"),
            Self::Clock => ("resonant_clock_offset_x", "resonant_clock_offset_y"),
            Self::Date => ("resonant_date_offset_x", "resonant_date_offset_y"),
            Self::FlipClock => (
                "resonant_flip_clock_offset_x",
                "resonant_flip_clock_offset_y",
            ),
        }
    }
    fn size_key(self) -> &'static str {
        match self {
            Self::Title => "resonant_title_size",
            Self::Clock => "resonant_clock_size",
            Self::Date => "resonant_date_size",
            Self::FlipClock => "resonant_flip_clock_scale",
        }
    }
    const ALL: [Self; 4] = [Self::Title, Self::Clock, Self::Date, Self::FlipClock];

    fn layer_name(self) -> &'static str {
        match self {
            Self::Title => "Custom title",
            Self::Clock => "Local clock",
            Self::Date => "Weekday and date",
            Self::FlipClock => "Flip clock",
        }
    }

    fn visibility(self) -> &'static str {
        match self {
            Self::Title => "resonant_show_title",
            Self::Clock => "resonant_show_clock",
            Self::Date => "resonant_show_date",
            Self::FlipClock => "resonant_flip_clock_enabled",
        }
    }

    // Text metrics and wrapping in Wallpaper Engine depend on the resolved font and live text.
    fn preview_bounds(self, values: &Values, vp: &CanvasViewport) -> Rect {
        let pos_key = match self {
            Self::Title => "resonant_title_position",
            Self::Clock => "resonant_clock_position",
            Self::Date => "resonant_date_position",
            Self::FlipClock => "resonant_flip_clock_position",
        };
        let number = |key: &str, fallback: f32| {
            values
                .get(key)
                .and_then(Value::as_f64)
                .map_or(fallback, |v| v as f32)
        };
        let pos =
            values
                .get(pos_key)
                .and_then(Value::as_str)
                .unwrap_or(if self == Self::FlipClock {
                    "center"
                } else {
                    "bottomright"
                });
        let (left, top) = vp.preview_to_output(vp.preview_rect.min);
        let (right, bottom) = vp.preview_to_output(vp.preview_rect.max);
        let frame = Rect::from_min_max(pos2(left, top), pos2(right, bottom));
        let size = match self {
            Self::FlipClock => {
                let digits = if values.get("resonant_clock_seconds") == Some(&json!(true)) {
                    6.0
                } else {
                    4.0
                };
                let width: f32 = if digits == 6.0 { 1038.0 } else { 652.0 };
                let s = number(self.size_key(), 1.0)
                    * (frame.width() * 0.86 / width)
                        .min(frame.height() * 0.45 / 190.0)
                        .min(1.0);
                vec2(width, 190.0) * s.max(0.2)
            }
            _ => {
                let (default, chars) = match self {
                    Self::Title => (
                        12.0,
                        values
                            .get("resonant_title_text")
                            .and_then(Value::as_str)
                            .map_or(5, |text| {
                                text.lines()
                                    .map(|line| line.chars().count())
                                    .max()
                                    .unwrap_or(5)
                            }),
                    ),
                    Self::Clock => (
                        26.0,
                        if values.get("resonant_clock_seconds") == Some(&json!(true)) {
                            8
                        } else {
                            5
                        },
                    ),
                    _ => (9.0, 14),
                };
                let height = number(self.size_key(), default) * 5.5;
                vec2((height * 0.52 * chars.max(1) as f32).max(16.0), height)
            }
        };
        let margin_x =
            (frame.width() * if self == Self::FlipClock { 0.08 } else { 0.12 }).min(88.0);
        let x = if pos.contains("left") {
            left + margin_x + size.x / 2.0
        } else if pos.contains("right") {
            right - margin_x - size.x / 2.0
        } else {
            frame.center().x
        };
        let margin_y = (frame.height() * 0.08).min(72.0);
        let y = if self == Self::FlipClock {
            if pos.contains("top") {
                top + margin_y + size.y / 2.0
            } else if pos.contains("bottom") {
                bottom - margin_y - size.y / 2.0
            } else {
                frame.center().y
            }
        } else if pos.contains("top") {
            top + 246.0
        } else if pos.contains("bottom") {
            bottom - 112.0
        } else {
            frame.center().y + 76.0
        };
        let (kx, ky) = self.offset_keys();
        let center = vp.output_to_preview(x + number(kx, 0.0), y + number(ky, 0.0));
        let (sx, sy) = vp.pixels_per_output();
        Rect::from_center_size(center, vec2(size.x * sx, size.y * sy))
    }
}

pub struct VisualEditor {
    pub stack: LayerStack,
    pub history: History,
    pub compare: BeforeAfter,
    pub output_size: [f32; 2],
    pub zoom: f32,
    pub constrain_aspect: bool,
    pub selected_widget: EditableWidget,
    pub selected_layer: Option<usize>,
    pub layer_order_dirty: bool,
    pub keyframes: crate::keyframes::KeyframeTimeline,
    pub keyframe_playhead_secs: f64,
    pub timeline_ui: timeline::TimelineUiState,
    project_dir: Option<PathBuf>,
    lut_root: PathBuf,
    canvas: canvas::CanvasOptions,
    copy_sources: BTreeMap<i64, Value>,
    original_copies: BTreeMap<i64, Value>,
    copies: BTreeMap<i64, Value>,
    next_id: Option<i64>,
    drag_start: Option<(EditableWidget, Pos2, f64, f64)>,
}

impl VisualEditor {
    pub fn new(
        project_path: Option<&Path>,
        kit: &Kit,
        output_size: [f32; 2],
        duration: f64,
    ) -> Self {
        let scene = project_path.and_then(|path| project::read_editor_scene(path).ok());
        let stack = scene
            .as_ref()
            .and_then(LayerStack::from_scene)
            .unwrap_or_else(|| LayerStack::from_kit(kit));
        let copy_sources: BTreeMap<_, _> = scene
            .iter()
            .filter_map(|scene| scene["objects"].as_array())
            .flatten()
            .filter(|layer| copyable_particle(layer))
            .filter_map(|layer| Some((layer["id"].as_i64()?, layer.clone())))
            .collect();
        let original_copies: BTreeMap<_, _> = copy_sources
            .iter()
            .filter(|(id, layer)| {
                layer["name"].as_str().is_some_and(|name| {
                    name.starts_with(COPY_PREFIX) && name.ends_with(&format!(" (layer {id})"))
                })
            })
            .map(|(&id, layer)| (id, layer.clone()))
            .collect();
        let next_id = scene.as_ref().and_then(|scene| {
            project::scene_ids(scene)
                .last()
                .copied()
                .unwrap_or(0)
                .checked_add(1)
        });
        let project_dir = project_path
            .and_then(Path::parent)
            .map(Path::to_path_buf);
        let keyframes = project_dir
            .as_deref()
            .map(crate::keyframes::KeyframeTimeline::load_from_project)
            .transpose();
        let keyframe_error = keyframes.as_ref().err().map(|error| {
            (format!("Saved keyframes could not be read: {error:#}"), true)
        });
        let keyframes = keyframes.ok().flatten().unwrap_or_default();
        let mut compare = BeforeAfter::default();
        compare.duration = duration.max(0.1);
        Self {
            stack,
            history: History::default(),
            compare,
            output_size,
            zoom: 1.0,
            constrain_aspect: true,
            selected_widget: EditableWidget::Clock,
            selected_layer: None,
            layer_order_dirty: false,
            timeline_ui: timeline::TimelineUiState::opened(!keyframes.is_empty(), keyframe_error),
            keyframes,
            keyframe_playhead_secs: 0.0,
            lut_root: project_dir.clone().unwrap_or_else(|| kit.root.clone()),
            project_dir,
            canvas: canvas::CanvasOptions::default(),
            copy_sources,
            copies: original_copies.clone(),
            original_copies,
            next_id,
            drag_start: None,
        }
    }

    /// Continues the animation of a wallpaper that hasn't been built yet.
    pub fn load_keyframes(&mut self, keyframes: crate::keyframes::KeyframeTimeline) {
        self.timeline_ui = timeline::TimelineUiState::opened(!keyframes.is_empty(), None);
        self.keyframes = keyframes;
    }

    fn snapshot(&self, values: &Values) -> EditorSnapshot {
        EditorSnapshot {
            values: values.clone(),
            layer_order: self.stack.ordered_ids(),
            copies: self.copies.clone(),
            locks: self.stack.locks_map(),
            visibilities: self.stack.visibilities_map(),
            keyframes: self.keyframes.clone(),
        }
    }

    fn restore(&mut self, values: &mut Values, snap: EditorSnapshot) {
        *values = snap.values;
        let selection = self
            .selected_layer
            .and_then(|idx| self.stack.nodes.get(idx))
            .map(|n| n.id);
        self.stack
            .nodes
            .retain(|node| !self.copies.contains_key(&node.id));
        self.copies = snap.copies;
        self.stack
            .nodes
            .extend(self.copies.values().filter_map(scene_node));
        self.stack
            .apply_snapshot(&snap.layer_order, &snap.locks, &snap.visibilities);
        self.keyframes = snap.keyframes;
        self.selected_layer =
            selection.and_then(|id| self.stack.nodes.iter().position(|n| n.id == id));
        self.layer_order_dirty = true;
    }

    pub fn set_opacity_keyframe(
        &mut self,
        values: &Values,
        target: &str,
        time_secs: f64,
        value: f64,
        interpolation: crate::keyframes::Interpolation,
    ) {
        let before = self.snapshot(values);
        self.keyframes
            .set_opacity_key(target, time_secs, value, interpolation);
        self.history
            .record("Set opacity keyframe", None, before, self.snapshot(values));
    }

    pub fn set_scale_keyframe(
        &mut self,
        values: &Values,
        target: &str,
        time_secs: f64,
        value: f64,
        interpolation: crate::keyframes::Interpolation,
    ) {
        let before = self.snapshot(values);
        self.keyframes
            .set_scale_key(target, time_secs, value, interpolation);
        self.history
            .record("Set scale keyframe", None, before, self.snapshot(values));
    }

    pub fn set_position_keyframe(
        &mut self,
        values: &Values,
        target: &str,
        time_secs: f64,
        x: f64,
        y: f64,
        interpolation: crate::keyframes::Interpolation,
    ) {
        let before = self.snapshot(values);
        self.keyframes
            .set_position_key(target, time_secs, x, y, interpolation);
        self.history
            .record("Set position keyframe", None, before, self.snapshot(values));
    }

    pub fn drag_keyframe(
        &mut self,
        values: &Values,
        target: &str,
        kind: crate::keyframes::TrackKind,
        index: usize,
        new_time_secs: f64,
        new_scalar_or_x: Option<f64>,
        new_y: Option<f64>,
    ) -> Option<usize> {
        let before = self.snapshot(values);
        let moved = self.keyframes.drag_keyframe(
            target,
            kind,
            index,
            new_time_secs,
            new_scalar_or_x,
            new_y,
        );
        if moved.is_some() {
            self.history
                .record("Drag keyframe", None, before, self.snapshot(values));
        }
        moved
    }

    pub fn delete_keyframe(
        &mut self,
        values: &Values,
        target: &str,
        kind: crate::keyframes::TrackKind,
        index: usize,
    ) -> bool {
        let before = self.snapshot(values);
        let removed = self.keyframes.delete_keyframe(target, kind, index);
        if removed {
            self.history
                .record("Delete keyframe", None, before, self.snapshot(values));
        }
        removed
    }

    pub fn save_project(&self, path: &Path, kit: &Kit, values: &Values) -> Result<usize> {
        let ids = self.stack.ordered_ids();
        let vis: Vec<_> = self
            .stack
            .nodes
            .iter()
            .map(|node| (node.id, node.visible))
            .collect();
        let updated = project::edit_with_layers(
            path,
            kit,
            values,
            self.layer_order_dirty.then_some(project::LayerChanges {
                order: &ids,
                visibility: &vis,
                original_copies: &self.original_copies,
                copies: &self.copies,
            }),
        )?;
        project::save_keyframes(path, &self.keyframes)?;
        Ok(updated)
    }

    fn add_copy(&mut self, values: &Values, idx: usize, copy: Value) {
        let before = self.snapshot(values);
        let node = scene_node(&copy).expect("New copy has a layer ID");
        self.next_id = node.id.checked_add(2);
        self.copies.insert(node.id, copy);
        self.stack.nodes.insert(idx + 1, node);
        self.selected_layer = Some(idx + 1);
        self.layer_order_dirty = true;
        self.history
            .record("Duplicate layer", None, before, self.snapshot(values));
    }

    fn remove_copy(&mut self, values: &Values, idx: usize) {
        let before = self.snapshot(values);
        self.copies.remove(&self.stack.nodes.remove(idx).id);
        self.selected_layer = None;
        self.layer_order_dirty = true;
        self.history
            .record("Remove layer copy", None, before, self.snapshot(values));
    }

    fn copy_controls(&mut self, ui: &mut Ui, values: &Values) {
        let Some(idx) = self.selected_layer else {
            return;
        };
        let node = &self.stack.nodes[idx];
        let id = node.id;
        let locked = node.locked;
        let source = self.copies.get(&id).or_else(|| self.copy_sources.get(&id));
        let duplicate = (!locked)
            .then(|| {
                particle_copy(source?, self.next_id?, values).map(|mut copy| {
                    copy["visible"] = json!(if node.prop_visible.is_some() {
                        copy["visible"].as_bool().unwrap_or(node.visible)
                    } else {
                        node.visible
                    });
                    copy
                })
            })
            .flatten();
        if ui
            .add_enabled(duplicate.is_some(), egui::Button::new(t("Duplicate layer")))
            .on_disabled_hover_text(tip("Select an unlocked fog or dust layer in a saved scene."))
            .clicked()
            && let Some(copy) = duplicate
        {
            self.add_copy(values, idx, copy);
        } else if let Some(copy) = self.copies.get(&id) {
            let [r, g, b] =
                project::parse_color(&copy["instanceoverride"]["colorn"]).unwrap_or([1.0; 3]);
            let mut color = [r, g, b];
            let mut opacity = copy["instanceoverride"]["alpha"].as_f64().unwrap_or(1.0);
            let before = self.snapshot(values);
            let mut changed = None;
            ui.add_enabled_ui(!locked, |ui| {
                ui.horizontal(|ui| {
                    ui.label(t("Copy tint"));
                    if ui.color_edit_button_rgb(&mut color).changed() {
                        self.copies.get_mut(&id).unwrap()["instanceoverride"]["colorn"] =
                            json!(format!("{} {} {}", color[0], color[1], color[2]));
                        changed = Some(format!("copy-tint-{id}"));
                    }
                });
                if ui
                    .add(egui::Slider::new(&mut opacity, 0.0..=1.0).text("Copy opacity"))
                    .changed()
                {
                    self.copies.get_mut(&id).unwrap()["instanceoverride"]["alpha"] = json!(opacity);
                    changed = Some(format!("copy-opacity-{id}"));
                }
                if ui.button(t("Remove copy")).clicked() {
                    self.remove_copy(values, idx);
                }
            });
            if let Some(key) = changed {
                self.layer_order_dirty = true;
                self.history
                    .record("Edit layer copy", Some(&key), before, self.snapshot(values));
            }
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        values: &mut Values,
        specs: &Values,
        video_path: Option<&Path>,
    ) {
        self.compare.poll(ctx);

        // Toolbar: Undo / Redo / Zoom / Compare mode
        ui.horizontal_wrapped(|ui| {
            let key = |modifiers, key| {
                !ctx.wants_keyboard_input()
                    && ctx.input_mut(|input| input.consume_key(modifiers, key))
            };
            let command = egui::Modifiers::COMMAND;
            let redo = key(command | egui::Modifiers::SHIFT, egui::Key::Z) || key(command, egui::Key::Y);
            let undo = key(command, egui::Key::Z);
            if (ui
                .add_enabled(self.history.can_undo(), egui::Button::new(t("Undo")))
                .on_hover_text(tip("Ctrl+Z"))
                .clicked()
                || undo)
                && let Some(snap) = self.history.undo()
            {
                self.restore(values, snap);
            }
            if (ui
                .add_enabled(self.history.can_redo(), egui::Button::new(t("Redo")))
                .on_hover_text(tip("Ctrl+Y"))
                .clicked()
                || redo)
                && let Some(snap) = self.history.redo()
            {
                self.restore(values, snap);
            }
            ui.separator();
            ui.label(t("Zoom"));
            for (label, z) in [("Fit", 1.0), ("75%", 0.75), ("50%", 0.5)] {
                ui.selectable_value(&mut self.zoom, z, label);
            }
            ui.separator();
            ui.selectable_value(&mut self.compare.view_mode, CompareView::Split, t("Split"));
            ui.selectable_value(&mut self.compare.view_mode, CompareView::Before, t("Before"));
            ui.selectable_value(&mut self.compare.view_mode, CompareView::After, t("After"));
        });

        let unavailable = BeforeAfter::unavailable_effects(values);
        let warn = if unavailable.is_empty() {
            "Approximate preview — full shader effects render in Wallpaper Engine.".to_owned()
        } else {
            format!(
                "Approximate preview — not rendered here: {}.",
                unavailable.join(", ")
            )
        };
        muted(ui, warn);
        self.canvas.controls(ui, self.output_size);

        let avail = ui.available_size();
        let left_w = 260.0;
        let right_w = 240.0;
        let center_w = (avail.x - left_w - right_w - 28.0).max(260.0);
        let timeline_reserve = if self.timeline_ui.open { 230.0 } else { 52.0 };
        let panel_h = (avail.y - 68.0 - timeline_reserve).max(340.0);

        let vertical = egui::Layout::top_down(egui::Align::Min);
        ui.horizontal_top(|ui| {
            // Left pane: Layer list with visibility, lock, reorder
            ui.allocate_ui_with_layout(vec2(left_w, panel_h), vertical, |ui| {
                ui.set_width(left_w);
                card(ui, |ui| {
                    section(ui, "Layers");
                    self.copy_controls(ui, values);
                    if let Some(msg) = &self.stack.warning {
                        ui.colored_label(pal().warning, msg);
                    }
                    ScrollArea::vertical()
                        .id_salt("editor-layers")
                        .max_height((panel_h - 80.0).max(120.0))
                        .show(ui, |ui| {
                            let len = self.stack.nodes.len();
                            let mut pending_move: Option<(usize, usize)> = None;
                            for idx in 0..len {
                                let mut vis = self.stack.nodes[idx].visible;
                                let locked = self.stack.nodes[idx].locked;
                                let label = short_name(&self.stack.nodes[idx].name).to_owned();
                                let selected = self.selected_layer == Some(idx);
                                ui.horizontal(|ui| {
                                    if ui
                                        .checkbox(&mut vis, "")
                                        .on_hover_text(tip("Toggle visibility"))
                                        .changed()
                                    {
                                        let before = self.snapshot(values);
                                        self.stack.nodes[idx].visible = vis;
                                        if let Some(prop) = &self.stack.nodes[idx].prop_visible {
                                            values.insert(prop.clone(), json!(vis));
                                        }
                                        let after = self.snapshot(values);
                                        self.history.record(
                                            "Toggle visibility",
                                            None,
                                            before,
                                            after,
                                        );
                                        self.layer_order_dirty = true;
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing.x = 2.;
                                        ui.spacing_mut().button_padding.x = 6.;
                                        if ui
                                            .add_enabled(idx + 1 < len, egui::Button::new("↓").small())
                                            .on_hover_text(tip("Move down"))
                                            .clicked()
                                        {
                                            pending_move = Some((idx, idx + 1));
                                        }
                                        if ui
                                            .add_enabled(idx > 1, egui::Button::new("↑").small())
                                            .on_hover_text(tip("Move up"))
                                            .clicked()
                                        {
                                            pending_move = Some((idx, idx - 1));
                                        }
                                        if ui
                                            .add(egui::Button::new(t(if locked { "🔒" } else { "🔓" })).small().frame(locked))
                                            .on_hover_text(if locked { "Unlock layer" } else { "Lock layer" })
                                            .clicked()
                                        {
                                            let before = self.snapshot(values);
                                            self.stack.nodes[idx].locked = !locked;
                                            let after = self.snapshot(values);
                                            self.history.record("Toggle lock", None, before, after);
                                        }
                                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                            if ui
                                                .add(
                                                    egui::Label::new(RichText::new(&label).color(if selected {
                                                        pal().accent
                                                    } else {
                                                        pal().ink
                                                    }))
                                                    .truncate()
                                                    .sense(Sense::click()),
                                                )
                                                .on_hover_text(&label)
                                                .clicked()
                                            {
                                                self.selected_layer = Some(idx);
                                            }
                                        });
                                    });
                                });
                            }
                            if let Some((from, to)) = pending_move {
                                let before = self.snapshot(values);
                                if self.stack.try_move(from, to).is_ok() {
                                    let after = self.snapshot(values);
                                    self.history.record("Reorder layer", None, before, after);
                                    self.selected_layer = Some(to);
                                    self.layer_order_dirty = true;
                                }
                            }
                        });
                });
            });

            // Center pane: Canvas + Before/After + Draggable widgets
            ui.allocate_ui_with_layout(vec2(center_w, panel_h), vertical, |ui| {
                ui.set_width(center_w);
                let (canvas_rect, _) = ui.allocate_exact_size(
                    vec2(center_w, (panel_h - 46.0).max(200.0)),
                    Sense::hover(),
                );
                let vp = self
                    .canvas
                    .viewport(self.output_size, canvas_rect.shrink(6.0), self.zoom);
                let frame = vp.preview_rect;
                ui.painter().rect_filled(canvas_rect, 8, pal().background);
                let painter = ui.painter().with_clip_rect(canvas_rect.intersect(frame));
                painter.rect_filled(vp.preview_rect, 4, pal().raised);
                painter.rect_stroke(
                    vp.preview_rect,
                    4,
                    Stroke::new(1.0_f32, pal().edge),
                    egui::StrokeKind::Inside,
                );

                // Draw synchronized Before / After textures
                if let Some(tex) = &self.compare.textures {
                    let [w, h] = tex.original.size();
                    let uv_full = canvas::cover_crop(
                        [w as f32, h as f32],
                        self.canvas.target(self.output_size),
                    );
                    match self.compare.view_mode {
                        CompareView::Before => {
                            painter.image(
                                tex.original.id(),
                                vp.preview_rect,
                                uv_full,
                                Color32::WHITE,
                            );
                        }
                        CompareView::After => {
                            painter.image(
                                tex.edited.id(),
                                vp.preview_rect,
                                uv_full,
                                Color32::WHITE,
                            );
                        }
                        CompareView::Split => {
                            let div_x = vp.preview_rect.left()
                                + vp.preview_rect.width() * self.compare.divider.clamp(0.0, 1.0);
                            let left_r = Rect::from_min_max(
                                vp.preview_rect.min,
                                pos2(div_x, vp.preview_rect.bottom()),
                            );
                            let right_r = Rect::from_min_max(
                                pos2(div_x, vp.preview_rect.top()),
                                vp.preview_rect.max,
                            );
                            let split =
                                egui::lerp(uv_full.x_range(), self.compare.divider.clamp(0.0, 1.0));
                            let uv_l =
                                Rect::from_min_max(uv_full.min, pos2(split, uv_full.bottom()));
                            let uv_r = Rect::from_min_max(pos2(split, uv_full.top()), uv_full.max);
                            painter.image(tex.original.id(), left_r, uv_l, Color32::WHITE);
                            painter.image(tex.edited.id(), right_r, uv_r, Color32::WHITE);
                            painter.line_segment(
                                [
                                    pos2(div_x, vp.preview_rect.top()),
                                    pos2(div_x, vp.preview_rect.bottom()),
                                ],
                                Stroke::new(2.0_f32, pal().accent),
                            );
                        }
                    }
                } else {
                    painter.text(
                        vp.preview_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        if video_path.is_some() {
                            "Loading frame…"
                        } else {
                            "No video attached (layout preview)"
                        },
                        egui::FontId::proportional(14.0),
                        pal().muted,
                    );
                }

                self.canvas.draw_grid(&painter, &vp);
                let desktop = self
                    .canvas
                    .desktop(frame, self.canvas.target(self.output_size));
                if let Some(desktop) = &desktop {
                    desktop.paint(&painter);
                }
                let widgets = EditableWidget::ALL.map(|widget| {
                    let node = self
                        .stack
                        .nodes
                        .iter()
                        .find(|node| short_name(&node.name) == widget.layer_name());
                    let visible = values
                        .get(widget.visibility())
                        .and_then(Value::as_bool)
                        .unwrap_or_else(|| node.is_some_and(|node| node.visible));
                    let locked = node.is_some_and(|node| node.locked);
                    let eval = self
                        .keyframes
                        .evaluate(widget.keyframe_target(), self.keyframe_playhead_secs);
                    let mut rect = widget.preview_bounds(values, &vp);
                    if let Some((kx_off, ky_off)) = eval.position {
                        let (sx, sy) = vp.pixels_per_output();
                        rect = rect.translate(vec2(kx_off as f32 * sx, ky_off as f32 * sy));
                    }
                    if let Some(sc) = eval.scale {
                        let c = rect.center();
                        rect = Rect::from_center_size(c, rect.size() * sc as f32);
                    }
                    let alpha = eval.opacity.unwrap_or(1.0).clamp(0.0, 1.0) as f32;
                    (widget, rect, visible, locked, alpha)
                });
                let mut warnings = Vec::new();
                for (widget, box_rect, visible, locked, alpha) in widgets {
                    let (kx, ky) = widget.offset_keys();
                    let ox = values.get(kx).and_then(Value::as_f64).unwrap_or(0.0);
                    let oy = values.get(ky).and_then(Value::as_f64).unwrap_or(0.0);
                    let is_sel = self.selected_widget == widget;
                    let stroke_col = if visible && !frame.contains_rect(box_rect) {
                        warnings.push(format!("{} may be clipped", widget.label()));
                        pal().danger
                    } else if let Some(collision) = desktop
                        .as_ref()
                        .filter(|_| visible)
                        .and_then(|desktop| desktop.collision(box_rect))
                    {
                        warnings.push(format!("{} overlaps {collision}", widget.label()));
                        pal().warning
                    } else if is_sel {
                        pal().accent
                    } else {
                        Color32::from_white_alpha(if visible { 160 } else { 65 })
                    };
                    let fill_alpha = (100.0 * alpha.max(0.12)).round() as u8;
                    painter.rect_filled(box_rect, 4, Color32::from_black_alpha(fill_alpha));
                    painter.rect_stroke(
                        box_rect,
                        4,
                        Stroke::new(
                            if is_sel { 2.0_f32 } else { 1.0_f32 },
                            stroke_col.linear_multiply(alpha.max(0.25)),
                        ),
                        egui::StrokeKind::Inside,
                    );
                    let text_col = if visible { pal().ink } else { pal().muted };
                    painter.text(
                        box_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        if (alpha - 1.0).abs() > 1e-3 {
                            format!("{} ({:.0}%)", widget.label(), alpha * 100.0)
                        } else {
                            widget.label().to_owned()
                        },
                        egui::FontId::proportional(12.0),
                        text_col.linear_multiply(alpha.max(0.2)),
                    );
                    let resp = ui.interact(
                        box_rect.intersect(canvas_rect).intersect(frame),
                        Id::new(("editor-widget", widget.label())),
                        if locked {
                            Sense::click()
                        } else {
                            Sense::click_and_drag()
                        },
                    );
                    if resp.clicked() || resp.drag_started() {
                        self.selected_widget = widget;
                    }
                    if resp.drag_started() {
                        let ptr = ctx
                            .input(|i| i.pointer.press_origin())
                            .unwrap_or(box_rect.center());
                        self.drag_start = Some((widget, ptr, ox, oy));
                        self.history.begin_gesture(
                            format!("Move {}", widget.label()),
                            self.snapshot(values),
                        );
                    }
                    if resp.dragged()
                        && let Some((w, start_pos, start_ox, start_oy)) = self.drag_start
                        && w == widget
                        && let Some(ptr) = resp.interact_pointer_pos()
                    {
                        let (sx, sy) = vp.pixels_per_output();
                        let start_box = box_rect.translate(vec2(
                            (start_ox - ox) as f32 * sx,
                            (start_oy - oy) as f32 * sy,
                        ));
                        let neighbors: Vec<_> = widgets
                            .iter()
                            .filter(|(other, _, visible, _, _)| *other != widget && *visible)
                            .map(|(_, rect, _, _, _)| *rect)
                            .collect();
                        let pointer_delta = ptr - start_pos;
                        let (snap, guides) = self.canvas.snap(
                            start_box.translate(pointer_delta),
                            &vp,
                            &neighbors,
                            6.0 / ctx.pixels_per_point(),
                            ctx.input(|input| input.modifiers.alt),
                        );
                        let delta = pointer_delta + snap;
                        let (dx, dy) = vp.preview_delta_to_output(delta.x, delta.y);
                        let nx = (start_ox + dx as f64).clamp(-1200.0, 1200.0).round();
                        let ny = (start_oy + dy as f64).clamp(-700.0, 700.0).round();
                        let guides = [
                            guides[0].filter(|_| (nx - (start_ox + dx as f64)).abs() <= 0.5),
                            guides[1].filter(|_| (ny - (start_oy + dy as f64)).abs() <= 0.5),
                        ];
                        canvas::draw_guides(&painter, frame, guides);
                        values.insert(kx.into(), json!(nx));
                        values.insert(ky.into(), json!(ny));
                        self.history.update_gesture(self.snapshot(values));
                    }
                    if resp.drag_stopped() && self.drag_start.is_some() {
                        self.drag_start = None;
                        self.history.commit_gesture();
                    }
                }

                if !warnings.is_empty() {
                    ui.colored_label(pal().warning, warnings.join(" · "));
                }

                // Scrubber + divider controls below canvas
                ui.horizontal(|ui| {
                    let dur = self.compare.duration.max(0.1);
                    let changed = ui
                        .add(
                            egui::Slider::new(&mut self.compare.timestamp, 0.0..=dur)
                                .text("Time (s)"),
                        )
                        .changed();
                    if self.compare.view_mode == CompareView::Split {
                        ui.add(
                            egui::Slider::new(&mut self.compare.divider, 0.0..=1.0).text("Split"),
                        );
                    }
                    if let Some(video) = video_path {
                        let first = self.compare.generation == 0;
                        if ui.button(t("Refresh frame")).clicked() || changed || first {
                            let lut = (values.get("resonant_lut_enabled") == Some(&json!(true)))
                                .then(|| Lut3d::load(&self.lut_root).ok())
                                .flatten();
                            self.compare.request_decode(
                                video.to_path_buf(),
                                self.compare.timestamp,
                                values.clone(),
                                lut,
                                ctx.clone(),
                            );
                        }
                    }
                });
            });

            // Right pane: Numeric position / size properties
            ui.allocate_ui_with_layout(vec2(right_w, panel_h), vertical, |ui| {
                ui.set_width(right_w);
                card(ui, |ui| {
                    section(ui, "Properties");
                    ui.horizontal_wrapped(|ui| {
                        for w in [
                            EditableWidget::Title,
                            EditableWidget::Clock,
                            EditableWidget::Date,
                            EditableWidget::FlipClock,
                        ] {
                            ui.selectable_value(&mut self.selected_widget, w, t(w.label()));
                        }
                    });
                    ui.separator();
                    let w = self.selected_widget;
                    let (kx, ky) = w.offset_keys();
                    let ks = w.size_key();
                    let before = self.snapshot(values);
                    let mut ox = values.get(kx).and_then(Value::as_f64).unwrap_or(0.0);
                    let mut oy = values.get(ky).and_then(Value::as_f64).unwrap_or(0.0);
                    let mut changed_cid: Option<&str> = None;
                    if ui
                        .add(
                            egui::DragValue::new(&mut ox)
                                .range(-1200.0..=1200.0)
                                .prefix("X "),
                        )
                        .changed()
                    {
                        values.insert(kx.into(), json!(ox));
                        changed_cid = Some(kx);
                    }
                    if ui
                        .add(
                            egui::DragValue::new(&mut oy)
                                .range(-700.0..=700.0)
                                .prefix("Y "),
                        )
                        .changed()
                    {
                        values.insert(ky.into(), json!(oy));
                        changed_cid = Some(ky);
                    }
                    if let Some(spec) = specs.get(ks) {
                        let min = spec["min"].as_f64().unwrap_or(0.4);
                        let max = spec["max"].as_f64().unwrap_or(100.0);
                        let mut sz = values.get(ks).and_then(Value::as_f64).unwrap_or(min);
                        if ui
                            .add(egui::Slider::new(&mut sz, min..=max).text("Size"))
                            .changed()
                        {
                            values.insert(ks.into(), json!(sz));
                            changed_cid = Some(ks);
                        }
                    }
                    ui.checkbox(&mut self.constrain_aspect, t("Constrain aspect ratio"));
                    if let Some(cid) = changed_cid {
                        let after = self.snapshot(values);
                        self.history.record("Edit widget", Some(cid), before, after);
                    }
                    if let Some(ts) = self.compare.last_decoded_ts {
                        ui.separator();
                        muted(
                            ui,
                            format!(
                                "Preview frame: {ts:.2} s"
                            ),
                        );
                    }
                    if let Some(err) = &self.compare.error {
                        ui.colored_label(pal().danger, err);
                    }
                });
            });
        });

        ui.add_space(6.0);
        self.show_keyframe_timeline(ui, ctx, values);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn viewport_zoom_50_percent_doubles_output_delta() {
        let container = Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1080.0));
        let vp = CanvasViewport::new(1920.0, 1080.0, container, 0.5);
        let (ox, oy) = vp.preview_delta_to_output(50.0, 25.0);
        assert!((ox - 100.0).abs() < 1e-3, "Expected 100.0, got {ox}");
        assert!((oy - 50.0).abs() < 1e-3, "Expected 50.0, got {oy}");

        let p = vp.output_to_preview(960.0, 540.0);
        let (rx, ry) = vp.preview_to_output(p);
        assert!((rx - 960.0).abs() < 1e-3);
        assert!((ry - 540.0).abs() < 1e-3);

    }

    #[test]
    fn layer_stack_enforces_locks_and_dependencies_and_persists_order() -> Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1");
        let kit = Kit::load(root)?;
        let dir = tempfile::tempdir()?;
        fs::create_dir_all(dir.path().join("materials"))?;
        let meta = project::new_scene(dir.path(), "Layer test", 1920, 1080, "preview.jpg", true)?;
        project::install(&meta, &kit, true)?;

        let mut stack = LayerStack::from_project(&meta)?;
        let idx_fog = stack
            .nodes
            .iter()
            .position(|n| n.name.ends_with("Fog (calm)"))
            .unwrap();
        let idx_dust = stack
            .nodes
            .iter()
            .position(|n| n.name.ends_with("Dust motes"))
            .unwrap();
        let fog_id = stack.nodes[idx_fog].id;
        let dust_id = stack.nodes[idx_dust].id;

        // Lock clock -> reject moving it
        let idx_clock = stack
            .nodes
            .iter()
            .position(|n| n.name.ends_with("Local clock"))
            .unwrap();
        stack.nodes[idx_clock].locked = true;
        assert!(stack.try_move(idx_clock, idx_clock + 1).is_err());

        // Reorder Fog and Dust -> succeeds preserving IDs
        stack.try_move(idx_fog, idx_dust).unwrap();
        assert_eq!(stack.nodes[idx_fog].id, dust_id);
        assert_eq!(stack.nodes[idx_dust].id, fog_id);

        // Invalid dependency: Calendar heading before Calendar card
        let idx_card = stack
            .nodes
            .iter()
            .position(|n| n.name.ends_with("Calendar card"))
            .unwrap();
        let idx_head = stack
            .nodes
            .iter()
            .position(|n| n.name.ends_with("Calendar heading"))
            .unwrap();
        assert!(stack.try_move(idx_head, idx_card).is_err());

        // Invalid dependency: CRT display after Custom title
        let idx_crt = stack
            .nodes
            .iter()
            .position(|n| n.name.ends_with("CRT display"))
            .unwrap();
        let idx_title = stack
            .nodes
            .iter()
            .position(|n| n.name.ends_with("Custom title"))
            .unwrap();
        assert!(stack.try_move(idx_crt, idx_title).is_err());

        // Persist order and reload
        let expected_ids = stack.ordered_ids();
        project::reorder_scene_layers(&meta, &expected_ids, &[])?;
        let reloaded = LayerStack::from_project(&meta)?;
        assert_eq!(reloaded.ordered_ids(), expected_ids);
        Ok(())
    }

    #[test]
    fn duplicate_tint_remove_undo_and_save_round_trip() -> Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1");
        let kit = Kit::load(root)?;
        let temp = tempfile::tempdir()?;
        fs::create_dir_all(temp.path().join("materials"))?;
        let path = project::new_scene(temp.path(), "Copy test", 1920, 1080, "preview.jpg", true)?;
        project::install(&path, &kit, true)?;
        let mut metadata = project::read_json(&path)?;
        metadata["workshopid"] = json!("12345678");
        metadata["externalField"] = json!({"keep": true});
        project::write_json(&path, &metadata)?;
        let scene = project::read_editor_scene(&path)?;
        let project_file = fs::read(&path)?;
        let built = project::BuiltProject::open(path.clone(), &kit)?;
        let mut values = built.settings(&kit)?;
        let mut editor = VisualEditor::new(Some(&path), &kit, [1920.0, 1080.0], 10.0);
        let index = editor
            .stack
            .nodes
            .iter()
            .position(|node| node.name.ends_with("Fog (calm)"))
            .unwrap();
        let original = editor.copy_sources[&editor.stack.nodes[index].id].clone();
        let singleton = scene["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|layer| {
                layer["name"]
                    .as_str()
                    .unwrap_or("")
                    .ends_with("Custom title")
            })
            .unwrap();
        let id = editor.next_id.unwrap();
        assert!(particle_copy(singleton, id, &values).is_none());
        let copy = particle_copy(&original, id, &values).unwrap();
        assert!(project::scene_ids(&copy).is_disjoint(&project::scene_ids(&scene)));
        assert_eq!(copy["particle"], original["particle"]);
        assert_eq!(
            copy["instanceoverride"]["colorn"],
            values["resonant_fog_tint"]
        );
        assert_ne!(copy["origin"], original["origin"]);
        let asset = temp.path().join(copy["particle"].as_str().unwrap());
        let asset_bytes = fs::read(&asset)?;
        editor.add_copy(&values, index, copy);
        let before_tint = editor.snapshot(&values);
        editor.copies.get_mut(&id).unwrap()["instanceoverride"]["colorn"] = json!("0 0.5 1");
        editor.history.record(
            "Edit layer copy",
            None,
            before_tint,
            editor.snapshot(&values),
        );
        let undo_tint = editor.history.undo().unwrap();
        editor.restore(&mut values, undo_tint);
        assert_eq!(
            editor.copies[&id]["instanceoverride"]["colorn"],
            values["resonant_fog_tint"]
        );
        let undo_copy = editor.history.undo().unwrap();
        editor.restore(&mut values, undo_copy);
        assert!(!editor.stack.ordered_ids().contains(&id));
        for _ in 0..2 {
            let snap = editor.history.redo().unwrap();
            editor.restore(&mut values, snap);
        }
        editor.save_project(&path, &kit, &values)?;
        let mut reopened = VisualEditor::new(Some(&path), &kit, [1920.0, 1080.0], 10.0);
        assert_eq!(reopened.stack.ordered_ids(), editor.stack.ordered_ids());
        assert_eq!(
            reopened.copies[&id]["instanceoverride"]["colorn"],
            "0 0.5 1"
        );
        let copy_idx = reopened
            .stack
            .nodes
            .iter()
            .position(|node| node.id == id)
            .unwrap();
        reopened.remove_copy(&values, copy_idx);
        reopened.save_project(&path, &kit, &values)?;
        assert_eq!(project::read_editor_scene(&path)?, scene);
        assert_eq!(fs::read(&path)?, project_file);
        assert_eq!(fs::read(asset)?, asset_bytes);
        Ok(())
    }

    #[test]
    fn history_coalesces_100_pointer_updates_into_single_undo() {
        let mut h = History::default();
        assert!(!h.is_dirty());

        let base = EditorSnapshot {
            values: {
                let mut m = Values::new();
                m.insert("resonant_clock_offset_x".into(), json!(0));
                m
            },
            layer_order: vec![1, 2, 3],
            copies: BTreeMap::new(),
            locks: BTreeMap::new(),
            visibilities: BTreeMap::new(),
            keyframes: Default::default(),
        };

        h.begin_gesture("Move Clock", base.clone());
        for i in 1..=100 {
            let mut s = base.clone();
            s.values.insert("resonant_clock_offset_x".into(), json!(i));
            h.update_gesture(s);
        }
        assert!(h.commit_gesture());
        assert!(h.is_dirty());

        let undone = h.undo().unwrap();
        assert_eq!(undone.values["resonant_clock_offset_x"], json!(0));
        assert!(!h.is_dirty());
        assert!(h.can_redo());

        let redone = h.redo().unwrap();
        assert_eq!(redone.values["resonant_clock_offset_x"], json!(100));
        assert!(h.is_dirty());

        // Undo then make a new edit -> clears redo stack
        h.undo();
        let mut branch = base.clone();
        branch
            .values
            .insert("resonant_clock_offset_x".into(), json!(-50));
        h.record("Edit", Some("x"), base, branch);
        assert!(!h.can_redo());
    }

    #[test]
    fn before_after_rejects_stale_decode_generation() {
        let mut cmp = BeforeAfter::default();
        let make = |generation: u64, ts: f64| DecodedPair {
            generation,
            timestamp: ts,
            original: ColorImage::new([2, 2], Color32::BLACK),
            edited: ColorImage::new([2, 2], Color32::WHITE),
        };
        cmp.generation = 3;
        assert!(!cmp.accept_result(make(1, 0.5), None));
        assert!(!cmp.accept_result(make(2, 1.0), None));
        assert_eq!(cmp.last_decoded_ts, None);
        assert!(cmp.accept_result(make(3, 2.5), None));
        assert_eq!(cmp.last_decoded_ts, Some(2.5));

        let mut vals = Values::new();
        vals.insert("resonant_crt_enabled".into(), json!(true));
        vals.insert("resonant_rain_glass_enabled".into(), json!(true));
        let missing = BeforeAfter::unavailable_effects(&vals);
        assert!(missing.contains(&"CRT curvature"));
        assert!(missing.contains(&"Rain on glass"));
    }

    #[test]
    fn keyframe_editor_undo_drag_delete_and_save_reopen_round_trip() -> Result<()> {
        use crate::keyframes::{Interpolation, TrackKind};

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1");
        let kit = Kit::load(root)?;
        let temp = tempfile::tempdir()?;
        fs::create_dir_all(temp.path().join("materials"))?;
        let path = project::new_scene(temp.path(), "Keyframe test", 1920, 1080, "preview.jpg", true)?;
        project::install(&path, &kit, true)?;
        let built = project::BuiltProject::open(path.clone(), &kit)?;
        let mut values = built.settings(&kit)?;
        let mut editor = VisualEditor::new(Some(&path), &kit, [1920.0, 1080.0], 10.0);

        // Opacity 0 at 0s, 1 at 2s -> linear reaches 0.5 at 1s.
        editor.set_opacity_keyframe(&values, "clock", 0.0, 0.0, Interpolation::Linear);
        editor.set_opacity_keyframe(&values, "clock", 2.0, 1.0, Interpolation::Linear);
        assert!((editor.keyframes.evaluate("clock", 1.0).opacity.unwrap() - 0.5).abs() < 1e-9);

        // Position & scale tracks + undoable drag & delete.
        editor.set_position_keyframe(&values, "clock", 0.0, 10.0, 20.0, Interpolation::EaseInOut);
        editor.set_position_keyframe(&values, "clock", 2.0, 110.0, 220.0, Interpolation::EaseInOut);
        editor.set_scale_keyframe(&values, "clock", 0.0, 1.0, Interpolation::Hold);
        editor.set_scale_keyframe(&values, "clock", 2.0, 1.5, Interpolation::Hold);

        editor.drag_keyframe(&values, "clock", TrackKind::Opacity, 1, 4.0, Some(1.0), None);
        assert!((editor.keyframes.evaluate("clock", 1.0).opacity.unwrap() - 0.25).abs() < 1e-9);

        // Undo drag -> returns to 2.0s (opacity 0.5 at 1.0s).
        let undo_drag = editor.history.undo().unwrap();
        editor.restore(&mut values, undo_drag);
        assert!((editor.keyframes.evaluate("clock", 1.0).opacity.unwrap() - 0.5).abs() < 1e-9);

        // Delete scale keyframe then undo delete.
        assert!(editor.delete_keyframe(&values, "clock", TrackKind::Scale, 1));
        assert_eq!(editor.keyframes.tracks["clock"].scale.len(), 1);
        let undo_del = editor.history.undo().unwrap();
        editor.restore(&mut values, undo_del);
        assert_eq!(editor.keyframes.tracks["clock"].scale.len(), 2);

        // Save project and reopen -> opacity at 1.0s still matches 0.5.
        editor.save_project(&path, &kit, &values)?;
        let reopened = VisualEditor::new(Some(&path), &kit, [1920.0, 1080.0], 10.0);
        assert_eq!(reopened.keyframes, editor.keyframes);
        assert!((reopened.keyframes.evaluate("clock", 1.0).opacity.unwrap() - 0.5).abs() < 1e-9);
        Ok(())
    }
}
