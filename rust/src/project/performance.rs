use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const FOCUS: &str = "shaders/resonant_kit/effects/depth_focus.frag";
const FOCUS_EFFECT: &str = "effects/resonant_kit/depth_focus/effect.json";
const DREAM: &str = "shaders/resonant_kit/effects/dream_diffusion.frag";
const DREAM_EFFECT: &str = "effects/resonant_kit/dream_diffusion/effect.json";
const FLASHLIGHT_EFFECT: &str = "effects/resonant_kit/cursor_flashlight/effect.json";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Quality {
    Low,
    Balanced,
    High,
    #[default]
    Ultra,
}

impl Quality {
    pub const ALL: [Self; 4] = [Self::Low, Self::Balanced, Self::High, Self::Ultra];

    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Balanced => "Balanced",
            Self::High => "High",
            Self::Ultra => "Ultra",
        }
    }

    pub fn particle(self) -> f64 {
        match self {
            Self::Low => 0.25,
            Self::Balanced => 0.5,
            Self::High => 0.75,
            Self::Ultra => 1.0,
        }
    }

    pub fn blur(self) -> (f64, u32) {
        match self {
            Self::Low => (0.50, 5),
            Self::Balanced => (0.65, 9),
            Self::High => (0.85, 9),
            Self::Ultra => (1.0, 13),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Tuning {
    pub quality: Quality,
    pub reduce_particles: bool,
    pub reduce_blur: bool,
}

impl Tuning {
    pub fn particle(&self) -> f64 {
        self.quality.particle() * if self.reduce_particles { 0.5 } else { 1.0 }
    }

    pub fn blur(&self) -> (f64, u32) {
        let (scale, samples) = self.quality.blur();
        if self.reduce_blur { (scale.min(0.5), 5) } else { (scale, samples) }
    }
}

fn particle_paths(layers: &[Value]) -> BTreeSet<&str> {
    layers.iter().filter_map(|layer| layer["particle"].as_str()).collect()
}

fn tune_particle(mut particle: Value, multiplier: f64) -> Value {
    if let Some(count) = particle["maxcount"].as_u64() {
        particle["maxcount"] = json!(((count as f64) * multiplier).ceil() as u64);
    }
    if let Some(emitters) = particle["emitter"].as_array_mut() {
        for emitter in emitters {
            if let Some(rate) = emitter["rate"].as_f64() {
                emitter["rate"] = json!(rate * multiplier);
            }
        }
    }
    particle
}

pub fn apply_staged(folder: &Path, kit: &Kit, tuning: &Tuning) -> Result<()> {
    let listed = kit.data["assets"].as_array().unwrap();
    let layers = kit.data["layers"].as_array().unwrap();
    if tuning.particle() < 1.0 {
        for name in particle_paths(layers) {
            if listed.iter().any(|entry| entry == name) {
                let path = resolve_asset(folder, name)?;
                let particle = read_json(&path)?;
                write_json(&path, &tune_particle(particle, tuning.particle()))?;
            }
        }
    }
    let (scale, cap) = tuning.blur();
    if cap < 13 && listed.iter().any(|entry| entry == FOCUS) {
        let path = resolve_asset(folder, FOCUS)?;
        let shader = fs::read_to_string(&path)?;
        if shader.contains("#define CREATOR_FOCUS_SAMPLE_CAP 13")
            && shader.contains("#define CREATOR_FOCUS_KERNEL_SCALE 1.0")
        {
            fs::write(&path, shader
                .replace("#define CREATOR_FOCUS_SAMPLE_CAP 13", &format!("#define CREATOR_FOCUS_SAMPLE_CAP {cap}"))
                .replace("#define CREATOR_FOCUS_KERNEL_SCALE 1.0", &format!("#define CREATOR_FOCUS_KERNEL_SCALE {scale:.2}")))?;
        }
    }
    if cap < 9 && listed.iter().any(|entry| entry == DREAM) {
        let path = resolve_asset(folder, DREAM)?;
        let shader = fs::read_to_string(&path)?;
        if shader.contains("#define CREATOR_DREAM_SAMPLE_CAP 9")
            && shader.contains("#define CREATOR_DREAM_KERNEL_SCALE 1.0")
        {
            fs::write(&path, shader
                .replace("#define CREATOR_DREAM_SAMPLE_CAP 9", &format!("#define CREATOR_DREAM_SAMPLE_CAP {cap}"))
                .replace("#define CREATOR_DREAM_KERNEL_SCALE 1.0", &format!("#define CREATOR_DREAM_KERNEL_SCALE {scale:.2}")))?;
        }
    }
    Ok(())
}

#[derive(Debug)]
pub struct Effect {
    pub name: String,
    pub score: f64,
    pub full_frame_passes: usize,
    pub factors: String,
    pub recommendation: Option<Recommendation>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recommendation {
    Particles,
    Blur,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OptimizationAction {
    LowerParticles,
    ReduceBlur,
    SmallerOutput { width: u32, height: u32 },
}

#[derive(Clone, Debug)]
pub struct Suggestion {
    pub action: OptimizationAction,
    pub effect: String,
    pub title: String,
    pub current: String,
    pub proposed: String,
    pub score: f64,
}

pub fn blur_cost(pixels: f64, passes: usize, samples: u32, scale: f64) -> f64 {
    pixels * passes as f64 * f64::from(samples) * scale.max(0.25)
}

pub fn stepped_output(width: u32, height: u32) -> Option<(u32, u32)> {
    let long = width.max(height);
    let target_long = if long > 2560 {
        2560
    } else if long > 1920 {
        1920
    } else if long > 1280 {
        1280
    } else {
        return None;
    };
    let ratio = f64::from(target_long) / f64::from(long);
    let even = |v: f64| ((v.round() as u32) / 2 * 2).max(2);
    let w = even(f64::from(width) * ratio);
    let h = even(f64::from(height) * ratio);
    (w < width || h < height).then_some((w, h))
}

pub fn suggestions(
    effects: &[Effect],
    tuning: &Tuning,
    output: (u32, u32),
    can_resize: bool,
) -> Vec<Suggestion> {
    let mut out = Vec::new();
    if let Some(effect) = effects
        .iter()
        .find(|e| e.score > 0.0 && e.recommendation == Some(Recommendation::Particles))
        && !tuning.reduce_particles
    {
        let current_pct = tuning.particle() * 100.0;
        let next_pct = current_pct * 0.5;
        out.push(Suggestion {
            action: OptimizationAction::LowerParticles,
            effect: effect.name.clone(),
            title: "Lower particle rates and ceiling".into(),
            current: format!("{current_pct:.0}% of base"),
            proposed: format!("{next_pct:.0}% of base"),
            score: effect.score,
        });
    }
    let (scale, cap) = tuning.blur();
    if let Some(effect) = effects
        .iter()
        .find(|e| e.score > 0.0 && e.recommendation == Some(Recommendation::Blur))
        && !tuning.reduce_blur
        && (scale > 0.5 || cap > 5)
    {
        out.push(Suggestion {
            action: OptimizationAction::ReduceBlur,
            effect: effect.name.clone(),
            title: "Reduce depth blur radius and samples".into(),
            current: format!("{scale:.2}× radius, {cap} samples"),
            proposed: format!("{:.2}× radius, 5 samples", scale.min(0.5)),
            score: effect.score,
        });
    }
    if can_resize
        && let Some((w, h)) = stepped_output(output.0, output.1)
        && let Some(effect) = effects.iter().find(|e| e.score > 0.0 && e.full_frame_passes > 0)
        && (output.0.max(output.1) > 1920 || effect.score >= 9.0)
    {
        out.push(Suggestion {
            action: OptimizationAction::SmallerOutput { width: w, height: h },
            effect: effect.name.clone(),
            title: "Use smaller output dimensions".into(),
            current: format!("{} × {}", output.0, output.1),
            proposed: format!("{w} × {h}"),
            score: effect.score,
        });
    }
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    out
}

impl Effect {
    pub fn cost(&self) -> &'static str {
        match self.score {
            x if x == 0.0 => "Off",
            x if x < 3.0 => "Low",
            x if x < 9.0 => "Medium",
            _ => "High",
        }
    }
}

fn enabled(value: &Value, values: &Values) -> Option<bool> {
    if value["script"].is_string() {
        return None;
    }
    value["user"].as_str().and_then(|key| values.get(key)).and_then(Value::as_bool)
        .or_else(|| value.as_bool())
        .or_else(|| value["value"].as_bool())
        .or_else(|| value.is_null().then_some(true))
}

pub fn effects(kit: &Kit, overrides: &Values, control: bool, tuning: &Tuning, size: (u32, u32)) -> Vec<Effect> {
    let mut scene = kit.data.clone();
    kit.composition.apply(&mut scene);
    let mut values = kit.defaults(control, "");
    values.extend(overrides.clone());
    let pixels = f64::from(size.0) * f64::from(size.1) / (1920.0 * 1080.0);
    let mut effects = Vec::new();
    if scene["properties"].get("resonant_bloom_enabled").is_some() {
        let on = values["resonant_bloom_enabled"] == true;
        effects.push(Effect {
            name: "Engine bloom".into(),
            score: if on { 4.0 * pixels } else { 0.0 },
            full_frame_passes: usize::from(on),
            factors: "Built-in post-processing. Pass count, scale and target format are runtime-dependent.".into(),
            recommendation: None,
        });
    }
    let assets = kit.root.join("assets");
    let (scale, cap) = tuning.blur();
    for layer in scene["layers"].as_array().unwrap() {
        let active = enabled(&layer["visible"], &values);
        let name = layer["name"].as_str().filter(|name| !name.is_empty()).unwrap_or("Layer");
        let name = name.strip_prefix("Resonant Kit - ").unwrap_or(name);
        if let Some(path) = layer["particle"].as_str() {
            let count = resolve_asset(&assets, path).ok().and_then(|path| read_json(&path).ok())
                .and_then(|particle| particle["maxcount"].as_u64());
            effects.push(Effect {
                name: name.into(),
                score: if active == Some(false) { 0.0 } else { (count.unwrap_or(0) as f64 * tuning.particle()).ceil() / 20.0 },
                full_frame_passes: 0,
                factors: format!("{} particle ceiling at {:.0}% of base. {}", count.map_or("Unknown".into(), |n| n.to_string()), tuning.particle() * 100.0,
                    if active.is_none() { "Script-controlled visibility." } else { "Particle overdraw varies with emitter and sprite size." }),
                recommendation: (active == Some(true) && count.is_some()).then_some(Recommendation::Particles),
            });
        }
        for effect in layer["effects"].as_array().into_iter().flatten() {
            let active = match (active, enabled(&effect["visible"], &values)) {
                (Some(false), _) | (_, Some(false)) => Some(false),
                (Some(true), Some(true)) => Some(true),
                _ => None,
            };
            let focus = effect["file"] == FOCUS_EFFECT;
            let dream = effect["file"] == DREAM_EFFECT;
            let flashlight = effect["file"] == FLASHLIGHT_EFFECT;
            let name = effect["name"].as_str().filter(|name| !name.is_empty()).unwrap_or(name);
            let passes = effect["passes"].as_array().map_or(1, |passes| passes.len().max(1));
            let (samples, scale) = if focus {
                (cap, scale)
            } else if dream || flashlight {
                (cap.min(9), scale)
            } else {
                (1, 1.0)
            };
            let off = active == Some(false);
            // Effects on text only draw the text's own small texture.
            let text = layer.get("text").is_some();
            effects.push(Effect {
                name: name.into(),
                score: if off { 0.0 } else { blur_cost(pixels, passes, samples, scale) * if text { 0.1 } else { 1.0 } },
                full_frame_passes: if off || text { 0 } else { passes },
                factors: format!("{} pass configuration(s), output {} × {}. {}{}",
                    passes, size.0, size.1,
                    if focus { format!("Full-frame depth pass, up to {samples} samples, {scale:.2}× kernel radius. ") }
                    else if dream { format!("Downsampled bright-region diffusion pass, up to {samples} samples, {scale:.2}× kernel radius. ") }
                    else if flashlight { format!("Pointer-driven circular reveal/blur pass, up to {samples} samples, {scale:.2}× kernel radius. ") }
                    else if text { "Drawn on a text layer only. ".into() }
                    else { "Pass dimensions and sample counts are unverified. ".into() },
                    if active.is_none() { "Script-controlled visibility." } else { "" }),
                recommendation: ((focus || dream || flashlight) && active == Some(true)).then_some(Recommendation::Blur),
            });
        }
    }
    effects.sort_by(|a, b| b.score.total_cmp(&a.score));
    effects
}

pub fn texture_bytes(mut w: u32, mut h: u32, bpp: u64, mipmaps: bool) -> (u64, u64) {
    let bytes = |w, h| u64::from(w).saturating_mul(u64::from(h)).saturating_mul(bpp);
    let base = bytes(w, h);
    let mut mips = 0u64;
    while mipmaps && (w > 1 || h > 1) {
        w = (w / 2).max(1);
        h = (h / 2).max(1);
        mips = mips.saturating_add(bytes(w, h));
    }
    (base, mips)
}

#[derive(Default, Debug)]
pub struct Memory {
    pub textures: u64,
    pub full_mip_chains: u64,
    pub render_targets: u64,
    pub render_target_passes: usize,
    pub unknown: usize,
    pub kit_disk_bytes: u64,
}

pub fn memory(kit: &Kit, output_size: (u32, u32), active_full_frame_passes: usize) -> Memory {
    let mut result = Memory {
        render_target_passes: active_full_frame_passes,
        render_targets: texture_bytes(output_size.0, output_size.1, 4, false)
            .0
            .saturating_mul(active_full_frame_passes as u64),
        ..Default::default()
    };
    let mut seen = BTreeSet::new();
    for name in kit.data["assets"].as_array().unwrap().iter().filter_map(Value::as_str) {
        let Ok(path) = resolve_asset(&kit.root.join("assets"), name).and_then(|p| Ok(fs::canonicalize(p)?)) else { continue };
        if !seen.insert(path.clone()) {
            continue;
        }
        result.kit_disk_bytes += path.metadata().map_or(0, |m| m.len());
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
        if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif")
            && let Ok((w, h)) = image::image_dimensions(&path) {
                let (base, mips) = texture_bytes(w, h, 4, true);
                result.textures = result.textures.saturating_add(base);
                result.full_mip_chains = result.full_mip_chains.saturating_add(mips);
                continue;
            }
        if matches!(ext.as_str(), "tex" | "dds" | "tga" | "webp" | "bmp" | "png" | "jpg" | "jpeg" | "gif" | "ktx" | "ktx2") {
            result.unknown += 1;
        }
    }
    result
}
#[derive(Default)]
pub struct Compatibility {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

fn check_layers(layers: &[Value], specs: &Values, document: &Path, report: &mut Compatibility) {
    let mut ids = BTreeSet::new();
    for (index, layer) in layers.iter().enumerate() {
        let name = layer["name"].as_str().unwrap_or("Layer");
        if let Some(id) = layer["id"].as_i64()
            && !ids.insert(id) {
                report.errors.push(format!("{} / layer {index} ({name}): duplicate ID {id}. Assign a unique layer ID.", document.display()));
            }
        let mut layer = layer.clone();
        traverse(&mut layer, &mut |object| {
            if let Some(key) = object.get("user").and_then(Value::as_str)
                && !specs.contains_key(key)
            {
                report.errors.push(format!("{} / {name}: property {key} is missing. Restore the property or repair the binding.", document.display()));
            }
        });
    }
}

fn strip_shader_comments(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let bytes = source.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else {
            out.push(bytes[i] as char);
            i += 1;
        }
    }
    out
}

pub fn check_shader_file(path: &Path, report: &mut Compatibility) {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if ext != "vert" && ext != "frag" {
        return;
    }
    let Ok(raw) = fs::read_to_string(path) else {
        report.errors.push(format!("{}: unreadable shader file.", path.display()));
        return;
    };
    let clean = strip_shader_comments(&raw);
    let mut braces = 0i32;
    let mut parens = 0i32;
    for ch in clean.chars() {
        match ch {
            '{' => braces += 1,
            '}' => braces -= 1,
            '(' => parens += 1,
            ')' => parens -= 1,
            _ => {}
        }
    }
    if braces != 0 {
        report.errors.push(format!("{}: unbalanced shader braces ({braces}).", path.display()));
    }
    if parens != 0 {
        report.errors.push(format!("{}: unbalanced shader parentheses ({parens}).", path.display()));
    }
    if !clean.contains("void main") {
        report.errors.push(format!("{}: missing void main() entry point.", path.display()));
    }
    let required_out = if ext == "frag" { "gl_FragColor" } else { "gl_Position" };
    if !clean.contains(required_out) {
        report.errors.push(format!("{}: missing {required_out} assignment.", path.display()));
    }
}

pub fn check_kit(kit: &Kit) -> Compatibility {
    let mut report = Compatibility::default();
    let root = kit.root.join("assets");
    let canonical_root = fs::canonicalize(&root);
    for value in kit.data["assets"].as_array().unwrap() {
        let name = value.as_str().unwrap_or_default();
        let file = resolve_asset(&root, name).and_then(|path| Ok(fs::canonicalize(path)?));
        match (file, &canonical_root) {
            (Ok(path), Ok(root)) if path.starts_with(root) && path.is_file() => {
                if name.ends_with(".json") || name.ends_with(".tex-json") {
                    if let Err(error) = read_json(&path) {
                        report.errors.push(format!("{}: repair JSON. {error:#}", path.display()));
                    }
                } else if name.ends_with(".vert") || name.ends_with(".frag") {
                    check_shader_file(&path, &mut report);
                }
            }
            _ => report.errors.push(format!("{} / {name}: invalid or missing asset. Restore it inside the kit.", root.display())),
        }
    }
    if let Err(error) = kit.composition.ensure_writable() {
        report.errors.push(format!("{}: {error:#}", kit.root.join("modules.json").display()));
    }
    let mut data = kit.data.clone();
    kit.composition.apply(&mut data);
    check_layers(data["layers"].as_array().unwrap(), data["properties"].as_object().unwrap(),
        &kit.root.join("settings.json"), &mut report);
    report
}

pub fn check_project(path: &Path) -> Compatibility {
    let mut report = Compatibility::default();
    let validation = (|| -> Result<()> {
        let metadata = read_json(path)?;
        let file = scene_file(path, &metadata)?;
        let root = fs::canonicalize(path.parent().context("Missing project folder")?)?;
        let actual = fs::canonicalize(&file).with_context(|| format!("Missing scene {}", file.display()))?;
        ensure!(actual.starts_with(&root), "Scene points outside the project: {}", file.display());
        let scene = read_json(&file)?;
        let layers = scene["objects"].as_array().context("Scene needs an objects array.")?;
        let empty = Values::new();
        let specs = metadata.pointer("/general/properties").and_then(Value::as_object).unwrap_or(&empty);
        check_layers(layers, specs, &file, &mut report);
        for missing in library::relink::missing(path)? {
            let documents = missing.documents.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ");
            report.errors.push(format!("{documents}: missing {}. Restore or relink the asset.", missing.asset));
        }
        for (name, document) in [(path, metadata), (&file, scene)] {
            library::relink::unsafe_paths(&document).into_iter().for_each(|asset| {
                report.errors.push(format!("{}: invalid asset path {asset}. Use a project-relative path.", name.display()));
            });
        }
        let shaders_dir = root.join("shaders");
        if shaders_dir.is_dir() {
            library::walk(&shaders_dir, |shader_path, meta| {
                if meta.is_file() {
                    check_shader_file(shader_path, &mut report);
                }
                Ok(())
            })?;
        }
        Ok(())
    })();
    if let Err(error) = validation {
        report.errors.push(format!("{}: {error:#}", path.display()));
    }
    report.warnings.push("Script-generated references and engine-provided resources require a Wallpaper Engine preview.".into());
    report
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cleanup {
    pub files: Vec<(String, u64)>,
    pub limited: bool,
}

impl Cleanup {
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|(_, bytes)| bytes).sum()
    }
}

fn dynamic_json(value: &Value) -> bool {
    match value {
        Value::Array(values) => values.iter().any(dynamic_json),
        Value::Object(object) => object.iter().any(|(key, value)| {
            (matches!(key.to_ascii_lowercase().as_str(), "script" | "scripts" | "dynamicassets") && !value.is_null())
                || dynamic_json(value)
        }),
        _ => false,
    }
}

pub fn cleanup_plan(project: &Path) -> Result<Cleanup> {
    let project = fs::canonicalize(project)?;
    let folder = project.parent().context("Missing project folder.")?;
    let metadata = read_json(&project)?;
    let scene = scene_file(&project, &metadata)?;
    let mut sources = Vec::new();
    let mut limited = false;
    let mut files = Vec::new();
    library::walk(folder, |path, meta| {
        if library::linked(meta) {
            limited = true;
        }
        if !meta.is_file() {
            return Ok(());
        }
        let rel = path.strip_prefix(folder)?.to_str().context("Invalid asset path.")?.replace('\\', "/");
        let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or_default().to_ascii_lowercase();
        if path == project || path == scene || matches!(extension.as_str(), "json" | "tex-json") {
            match read_json(path) {
                Ok(data) => {
                    limited |= dynamic_json(&data);
                    sources.push(data.to_string().replace('\\', "/").to_lowercase());
                }
                Err(_) => limited = true,
            }
        } else if matches!(extension.as_str(), "txt" | "md" | "vert" | "frag" | "glsl") {
            match fs::read_to_string(path) {
                Ok(content) => sources.push(content.replace('\\', "/").to_lowercase()),
                Err(_) => limited = true,
            }
        } else if matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "dds" | "tga" | "webp" | "tex")
            && (rel.starts_with("materials/") || rel.starts_with("textures/"))
            && !rel.to_ascii_lowercase().contains("wallpaper_video")
            && !crate::workshop::credits::notice(&rel)
        {
            if extension == "tex" {
                // Packed textures can embed data whose dependencies this scanner cannot inspect.
                limited = true;
            }
            files.push((rel, meta.len()));
        } else if !matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "gif" | "mp4" | "webm" | "flac" | "ogg" | "wav" | "ttf" | "otf") {
            limited = true;
        }
        Ok(())
    })?;
    if limited {
        files.clear();
    } else {
        files.retain(|(name, _)| !modules::mentioned(name, &sources));
    }
    files.sort();
    Ok(Cleanup { files, limited })
}

pub fn cleaned_copy(project: &Path, destination: &Path, approved: &Cleanup) -> Result<PathBuf> {
    ensure!(!approved.files.is_empty(), "No cleanup candidates were approved.");
    library::duplicate_with(project, destination, |staged| {
        ensure!(&cleanup_plan(staged)? == approved, "Cleanup candidates changed. Review them again.");
        let folder = staged.parent().context("Missing staging folder.")?;
        for (name, _) in &approved.files {
            fs::remove_file(resolve_asset(folder, name)?)?;
        }
        let check = check_project(staged);
        ensure!(check.errors.is_empty(), "{}", check.errors.join("\n"));
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgba};
    use sha2::{Digest, Sha256};
    use std::collections::BTreeMap;

    fn bundled_kit() -> Result<Kit> {
        Kit::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1"))
    }

    fn tree_hashes(root: &Path) -> Result<BTreeMap<String, String>> {
        let mut hashes = BTreeMap::new();
        library::walk(root, |path, meta| {
            if meta.is_file() {
                let rel = path.strip_prefix(root)?.to_string_lossy().replace('\\', "/");
                let mut sha = Sha256::new();
                sha.update(fs::read(path)?);
                hashes.insert(rel, format!("{:x}", sha.finalize()));
            }
            Ok(())
        })?;
        Ok(hashes)
    }

    #[test]
    fn quality_profiles_derive_from_base_and_preserve_disabled_bloom() -> Result<()> {
        let kit = bundled_kit()?;
        let mut overrides = Values::new();
        overrides.insert("resonant_bloom_enabled".into(), json!(false));

        let run_stage = |quality: Quality| -> Result<(u64, String)> {
            let stage = tempfile::tempdir()?;
            let assets = kit.root.join("assets");
            for name in kit.data["assets"].as_array().unwrap().iter().filter_map(Value::as_str) {
                let src = resolve_asset(&assets, name)?;
                let dst = resolve_asset(stage.path(), name)?;
                if let Some(parent) = dst.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::copy(src, dst)?;
            }
            let tuning = Tuning { quality, reduce_particles: false, reduce_blur: false };
            apply_staged(stage.path(), &kit, &tuning)?;
            let particle_path = particle_paths(kit.data["layers"].as_array().unwrap())
                .into_iter()
                .next()
                .context("expected at least one particle layer")?;
            let maxcount = read_json(&resolve_asset(stage.path(), particle_path)?)?["maxcount"]
                .as_u64()
                .context("expected maxcount")?;
            let shader = fs::read_to_string(resolve_asset(stage.path(), FOCUS)?)?;
            Ok((maxcount, shader))
        };

        let (low_1, shader_low_1) = run_stage(Quality::Low)?;
        let (ultra, shader_ultra) = run_stage(Quality::Ultra)?;
        let (low_2, shader_low_2) = run_stage(Quality::Low)?;
        assert_eq!(low_1, low_2, "Low -> Ultra -> Low must derive from base each time");
        assert_eq!(shader_low_1, shader_low_2);
        assert!(low_1 < ultra);
        assert!(shader_low_1.contains("#define CREATOR_FOCUS_SAMPLE_CAP 5"));
        assert!(shader_ultra.contains("#define CREATOR_FOCUS_SAMPLE_CAP 13"));

        for quality in [Quality::Low, Quality::Ultra, Quality::Low] {
            let tuning = Tuning { quality, ..Default::default() };
            let list = effects(&kit, &overrides, true, &tuning, (1920, 1080));
            let bloom = list.iter().find(|e| e.name == "Engine bloom").context("missing bloom")?;
            assert_eq!(bloom.score, 0.0);
            assert_eq!(bloom.cost(), "Off");
        }
        Ok(())
    }

    #[test]
    fn texture_memory_counts_1024_rgba8_as_4_mib_and_deduplicates_shared() -> Result<()> {
        assert_eq!(texture_bytes(1024, 1024, 4, false), (4 * 1024 * 1024, 0));

        let temp = tempfile::tempdir()?;
        let assets = temp.path().join("assets");
        fs::create_dir_all(assets.join("materials"))?;
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::new(1024, 1024);
        img.save(assets.join("materials/shared.png"))?;
        fs::write(assets.join("materials/packed.tex"), b"TEXB")?;
        write_json(&temp.path().join("control-look.json"), &json!({}))?;
        write_json(&temp.path().join("fresh-settings.json"), &json!({}))?;
        write_json(
            &temp.path().join("settings.json"),
            &json!({
                "assets": [
                    "materials/shared.png",
                    "materials/shared.png",
                    "materials/packed.tex"
                ],
                "layers": [],
                "properties": {}
            }),
        )?;
        let kit = Kit::load(temp.path().to_owned())?;
        let mem = memory(&kit, (1920, 1080), 2);
        assert_eq!(mem.textures, 4 * 1024 * 1024);
        assert!(mem.full_mip_chains > 0);
        assert_eq!(mem.render_targets, 1920 * 1080 * 4 * 2);
        assert_eq!(mem.unknown, 1);
        Ok(())
    }

    #[test]
    fn effect_indicators_monotonic_blur_and_disabled_pass_is_off() -> Result<()> {
        let low = blur_cost(1.0, 1, 5, 0.5);
        let mid = blur_cost(1.0, 1, 9, 0.65);
        let high = blur_cost(1.0, 1, 13, 1.0);
        assert!(low < mid && mid < high);
        assert!(blur_cost(1.0, 1, 5, 1.0) < blur_cost(1.0, 1, 9, 1.0));
        assert!(blur_cost(1.0, 1, 9, 1.0) < blur_cost(1.0, 1, 13, 1.0));

        let kit = bundled_kit()?;
        let mut on = Values::new();
        on.insert("resonant_dof_enabled".into(), json!(true));
        let score_low = effects(&kit, &on, true, &Tuning { quality: Quality::Low, ..Default::default() }, (1920, 1080))
            .into_iter()
            .find(|e| e.recommendation == Some(Recommendation::Blur))
            .context("expected depth focus effect")?
            .score;
        let score_ultra = effects(&kit, &on, true, &Tuning { quality: Quality::Ultra, ..Default::default() }, (1920, 1080))
            .into_iter()
            .find(|e| e.recommendation == Some(Recommendation::Blur))
            .context("expected depth focus effect")?
            .score;
        assert!(score_ultra >= score_low && score_low > 0.0);

        let mut off = Values::new();
        off.insert("resonant_dof_enabled".into(), json!(false));
        let disabled = effects(&kit, &off, true, &Tuning { quality: Quality::Ultra, ..Default::default() }, (1920, 1080))
            .into_iter()
            .find(|e| e.name == "Depth of field")
            .context("expected disabled Depth of field effect")?;
        assert_eq!(disabled.score, 0.0);
        assert_eq!(disabled.cost(), "Off");
        Ok(())
    }

    #[test]
    fn asset_cleanup_removes_orphan_in_copy_and_preserves_original_hashes() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let original = temp.path().join("orig");
        fs::create_dir_all(original.join("materials"))?;
        write_json(
            &original.join("project.json"),
            &json!({
                "title": "Cleanup Fixture",
                "type": "scene",
                "file": "scene.json",
                "preview": "preview.jpg",
                "general": { "properties": {} }
            }),
        )?;
        fs::write(original.join("preview.jpg"), b"jpg")?;
        fs::write(original.join("materials/used.png"), b"used-texture")?;
        fs::write(original.join("materials/orphan.png"), b"orphan-texture-bytes")?;
        write_json(
            &original.join("scene.json"),
            &json!({
                "objects": [{
                    "id": 1,
                    "name": "Image",
                    "image": "materials/used.png"
                }]
            }),
        )?;

        let before = tree_hashes(&original)?;
        let plan = cleanup_plan(&original.join("project.json"))?;
        assert!(!plan.limited);
        assert_eq!(plan.files, vec![("materials/orphan.png".into(), 20)]);
        assert_eq!(plan.bytes(), 20);

        let dest = temp.path().join("cleaned");
        fs::create_dir(&dest)?;
        let copy = cleaned_copy(&original.join("project.json"), &dest, &plan)?;
        let copy_dir = copy.parent().unwrap();
        assert!(!copy_dir.join("materials/orphan.png").exists());
        assert!(copy_dir.join("materials/used.png").is_file());
        assert_eq!(before, tree_hashes(&original)?, "original project hashes must remain identical");

        // Dynamic script references must pause cleanup conservatively.
        let dyn_dir = temp.path().join("dynamic");
        fs::create_dir_all(dyn_dir.join("materials"))?;
        write_json(
            &dyn_dir.join("project.json"),
            &json!({ "title": "Dyn", "type": "scene", "file": "scene.json", "general": { "properties": {} } }),
        )?;
        write_json(
            &dyn_dir.join("scene.json"),
            &json!({ "objects": [{ "id": 1, "name": "Scripted", "visible": { "script": "export function update(){return true;}" } }] }),
        )?;
        fs::write(dyn_dir.join("materials/orphan.png"), b"orphan")?;
        let dyn_plan = cleanup_plan(&dyn_dir.join("project.json"))?;
        assert!(dyn_plan.limited);
        assert!(dyn_plan.files.is_empty());
        Ok(())
    }

    #[test]
    fn compatibility_checker_reports_missing_font_and_duplicate_layer_id() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let proj = temp.path().join("broken");
        fs::create_dir(&proj)?;
        write_json(
            &proj.join("project.json"),
            &json!({
                "title": "Broken",
                "type": "scene",
                "file": "scene.json",
                "preview": "preview.jpg",
                "general": { "properties": {} }
            }),
        )?;
        fs::write(proj.join("preview.jpg"), b"jpg")?;
        write_json(
            &proj.join("scene.json"),
            &json!({
                "objects": [
                    { "id": 42, "name": "Title", "font": "fonts/custom_missing.ttf" },
                    { "id": 42, "name": "Clock" }
                ]
            }),
        )?;

        let report = check_project(&proj.join("project.json"));
        assert!(
            report.errors.iter().any(|e| e.contains("fonts/custom_missing.ttf")),
            "expected missing font path in errors: {:?}",
            report.errors
        );
        assert!(
            report.errors.iter().any(|e| e.contains("scene.json") && e.contains("duplicate ID 42")),
            "expected duplicate layer ID and scene.json path in errors: {:?}",
            report.errors
        );
        assert!(!report.warnings.is_empty(), "warnings should be reported separately");
        Ok(())
    }
}
