use crate::keyframes::{self, KeyframeTimeline};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

pub mod clocks;
pub mod dynamic;
pub mod extras;
pub mod library;
pub mod modules;
pub mod performance;
mod updater;
pub use updater::{FeaturePlan, Recovery, history, plan_features, restore, update_features};

pub type Values = Map<String, Value>;
pub const AUDIO_FILE: &str = "sounds/resonant_kit/wallpaper_audio.flac";

fn audio_layer(layer: &Value) -> bool {
    layer["sound"][0] == AUDIO_FILE
}

#[derive(Clone)]
pub struct Kit {
    pub root: PathBuf,
    pub data: Value,
    pub look: Values,
    pub composition: modules::Composition,
}

impl Kit {
    pub fn has_audio_layer(&self) -> bool {
        self.data["layers"]
            .as_array()
            .unwrap()
            .iter()
            .any(audio_layer)
    }

    pub fn load(root: PathBuf) -> Result<Self> {
        let mut data = read_json(&root.join("settings.json"))?;
        let mut look = read_json(&root.join("control-look.json"))?
            .as_object()
            .context("Invalid CONTROL profile")?
            .clone();
        ensure!(
            data["properties"].is_object()
                && data["layers"].is_array()
                && data["assets"].is_array(),
            "The kit needs its property definitions, layers, and asset list."
        );
        clocks::redact(&mut look);
        if let Some(spec) = data["properties"].get_mut(clocks::PRIVATE_EVENTS) {
            spec["value"] = json!("");
        }
        for layer in data["layers"].as_array_mut().unwrap() {
            clocks::prepare(layer);
            if layer["visible"]["script"] == "/*CREATOR_DYNAMIC*/" {
                layer["visible"]["script"] = json!(include_str!("project/dynamic.js"));
            }
            if layer["visible"]["script"] == "/*CREATOR_MUSIC*/" {
                layer["visible"]["script"] = json!(include_str!("project/music.js"));
            }
            if layer["visible"]["script"] == "/*CREATOR_WEATHER*/" {
                layer["visible"]["script"] = json!(concat!(
                    include_str!("project/weather.js"),
                    "\n",
                    include_str!("project/ambient.js")
                ));
            }
            if layer["visible"]["script"] == "/*CREATOR_CURSOR_ROUTER*/" {
                layer["visible"]["script"] = json!(include_str!("project/cursor_router.js"));
            }
            if layer["alpha"]["script"] == "/*CREATOR_CURSOR_TRAIL*/" {
                layer["alpha"]["script"] = json!(include_str!("project/cursor_trail.js"));
            }
            if layer["alpha"]["script"] == "/*CREATOR_CURSOR_ART*/" {
                layer["alpha"]["script"] = json!(include_str!("project/cursor_art.js"));
            }
        }
        let composition = modules::Composition::load(&root, &data)?;
        Ok(Self {
            root,
            data,
            look,
            composition,
        })
    }

    pub fn specs(&self) -> &Values {
        self.data["properties"].as_object().unwrap()
    }

    /// Finds a file of this kit, or the font copy that all bundled looks share.
    pub(crate) fn asset(&self, name: &str) -> Result<PathBuf> {
        let root = self.root.join("assets");
        let path = resolve_asset(&root, name)?;
        if !path.is_file()
            && let Some(shared) = shared_font(&self.root, &format!("assets/{name}"))
        {
            return Ok(shared);
        }
        let root = fs::canonicalize(root).context("The kit’s assets folder is missing.")?;
        let source =
            fs::canonicalize(&path).with_context(|| format!("Missing kit asset {name}"))?;
        ensure!(source.starts_with(&root) && source.is_file(), "Invalid kit asset {name}.");
        Ok(source)
    }

    fn asset_files(&self) -> Result<Vec<(&str, PathBuf)>> {
        self.data["assets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|asset| {
                let name = asset.as_str().context("Invalid kit asset entry.")?;
                Ok((name, self.asset(name)?))
            })
            .collect()
    }

    pub fn validate_assets(&self) -> Result<()> {
        self.asset_files().map(|_| ())
    }

    pub fn copy_to(&self, folder: &Path) -> Result<()> {
        self.composition.ensure_writable()?;
        let assets = folder.join("assets");
        fs::create_dir(&assets)?;
        for (name, source) in self.asset_files()? {
            let dest = resolve_asset(&assets, name)?;
            fs::create_dir_all(dest.parent().unwrap())?;
            fs::copy(source, dest).with_context(|| format!("Copying kit asset {name}"))?;
        }
        write_json(&folder.join("settings.json"), &self.data)?;
        if crate::quotes::enabled(self) {
            ensure!(self.root.join("QUOTE-CREDITS.txt").is_file(), "Missing required quote credits.");
            fs::copy(self.root.join("quotes.json"), folder.join("quotes.json"))?;
        }
        crate::workshop::credits::copy_notices(&self.root, folder)?;
        self.composition.save(folder)?;
        write_json(&folder.join("control-look.json"), &json!(self.look))
    }

    pub fn defaults(&self, control: bool, title: &str) -> Values {
        let mut settings = spec_values(self.specs());
        self.composition.defaults(&mut settings);
        if control {
            settings.extend(
                self.look
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone())),
            );
        } else {
            for (key, value) in [
                ("resonant_show_fog", json!(false)),
                ("resonant_show_dust", json!(false)),
                ("resonant_bloom_enabled", json!(false)),
                ("resonant_bloom_strength", json!(0.39)),
                ("resonant_bloom_threshold", json!(0.6)),
                ("resonant_bloom_tint", json!("1 1 1")),
                ("resonant_mouse_parallax", json!(false)),
                ("resonant_parallax_strength", json!(0.05)),
            ] {
                if settings.contains_key(key) {
                    settings.insert(key.into(), value);
                }
            }
        }
        if settings.contains_key("resonant_title_text") {
            settings.insert("resonant_title_text".into(), json!(title));
        }
        settings
    }
}

pub fn read_json(path: &Path) -> Result<Value> {
    let text = fs::read_to_string(path).with_context(|| format!("Reading {}", path.display()))?;
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .with_context(|| format!("Invalid JSON in {}", path.display()))
}

pub fn write_json(path: &Path, data: &Value) -> Result<()> {
    let folder = path.parent().context("The file needs a parent folder.")?;
    let mut file = NamedTempFile::new_in(folder)?;
    serde_json::to_writer_pretty(&mut file, data)?;
    file.write_all(b"\n")?;
    file.as_file().sync_all()?;
    file.persist(path)
        .with_context(|| format!("Saving {}", path.display()))?;
    Ok(())
}

pub fn safe_name(title: &str) -> String {
    let mut name = String::new();
    for ch in title.trim().chars().take(80) {
        if ch.is_alphanumeric() {
            name.extend(ch.to_lowercase());
        } else if !name.is_empty() && !name.ends_with('-') {
            name.push('-');
        }
    }
    let name = name.trim_end_matches('-');
    let reserved = [
        "con", "aux", "prn", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
        "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
    ];
    if name.is_empty() {
        "wallpaper".into()
    } else if reserved.contains(&name) {
        format!("wallpaper-{name}")
    } else {
        name.into()
    }
}

fn basename(name: &str) -> bool {
    !name.is_empty() && ![".", ".."].contains(&name) && !name.contains(['/', '\\', ':', '\0'])
}

pub(crate) fn scene_file(path: &Path, metadata: &Value) -> Result<PathBuf> {
    let name = metadata["file"].as_str().unwrap_or_default();
    ensure!(
        metadata["type"] == "scene"
            && basename(name)
            && name.to_ascii_lowercase().ends_with(".json")
            && !name.eq_ignore_ascii_case("project.json"),
        "Choose an editable Wallpaper Engine Scene."
    );
    Ok(path.with_file_name(name))
}

fn properties(metadata: &Value) -> Result<&Values> {
    metadata
        .pointer("/general/properties")
        .and_then(Value::as_object)
        .context("This project has no editable properties.")
}

pub fn canonical_key(key: &str, specs: &Values) -> Option<String> {
    if specs.contains_key(key) {
        return Some(key.into());
    }
    let alias = format!("resonant_{key}");
    specs.contains_key(&alias).then_some(alias)
}

pub fn spec_values(specs: &Values) -> Values {
    specs
        .iter()
        .filter_map(|(key, spec)| spec.get("value").map(|value| (key.clone(), value.clone())))
        .collect()
}

pub fn valid(spec: &Value, value: &Value) -> bool {
    match spec["type"].as_str().unwrap_or("") {
        "bool" => value.is_boolean(),
        "textinput" => value.as_str().is_some_and(|text| {
            spec["creatorFormat"]
                .as_str()
                .is_none_or(|format| clocks::valid_text(format, text))
        }),
        "slider" => value
            .as_f64()
            .zip(spec["min"].as_f64().zip(spec["max"].as_f64()))
            .is_some_and(|(value, (min, max))| value >= min && value <= max),
        "combo" => spec["options"]
            .as_array()
            .is_some_and(|options| options.iter().any(|option| option["value"] == *value)),
        "color" => parse_color(value).is_some(),
        _ => false,
    }
}

pub fn parse_color(value: &Value) -> Option<[f32; 3]> {
    let channels = value
        .as_str()?
        .split_whitespace()
        .map(str::parse::<f32>)
        .collect::<std::result::Result<Vec<_>, _>>()
        .ok()?;
    let color: [f32; 3] = channels.try_into().ok()?;
    color
        .iter()
        .all(|v| (0.0..=1.0).contains(v))
        .then_some(color)
}

#[derive(Clone)]
pub struct BuiltProject {
    pub path: PathBuf,
    pub title: String,
    pub preview: PathBuf,
    pub width: u32,
    pub height: u32,
}

impl BuiltProject {
    pub fn open(path: PathBuf, kit: &Kit) -> Result<Self> {
        ensure!(
            path.file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("project.json")),
            "Select a project.json file."
        );
        let metadata = read_json(&path)?;
        let scene = read_json(&scene_file(&path, &metadata)?)?;
        ensure!(
            metadata["wallpaperCreatorModules"].is_array()
                || properties(&metadata)?
                    .keys()
                    .any(|key| canonical_key(key, kit.specs()).is_some()),
            "This Scene does not have the Wallpaper Settings Kit."
        );
        let preview = path.with_file_name(
            metadata["preview"]
                .as_str()
                .filter(|name| basename(name))
                .unwrap_or("preview.jpg"),
        );
        let title = metadata["title"].as_str().unwrap_or("Wallpaper").to_owned();
        let canvas = &scene["general"]["orthogonalprojection"];
        let width = canvas["width"].as_u64().unwrap_or(1920) as u32;
        let height = canvas["height"].as_u64().unwrap_or(1080) as u32;
        Ok(Self {
            path,
            title,
            preview,
            width,
            height,
        })
    }

    pub fn settings(&self, kit: &Kit) -> Result<Values> {
        Ok(properties(&read_json(&self.path)?)?
            .iter()
            .filter_map(|(key, spec)| {
                Some((canonical_key(key, kit.specs())?, spec.get("value")?.clone()))
            })
            .collect())
    }

    pub fn specs(&self, kit: &Kit) -> Result<Values> {
        Ok(properties(&read_json(&self.path)?)?
            .iter()
            .filter_map(|(key, spec)| Some((canonical_key(key, kit.specs())?, spec.clone())))
            .collect())
    }
}

fn traverse(value: &mut Value, action: &mut impl FnMut(&mut Values)) {
    match value {
        Value::Array(values) => values.iter_mut().for_each(|value| traverse(value, action)),
        Value::Object(object) => {
            action(object);
            object
                .values_mut()
                .for_each(|value| traverse(value, action));
        }
        _ => {}
    }
}

fn update_bindings(scene: &mut Value, values: &Values) {
    traverse(scene, &mut |object| {
        if let Some(value) = object
            .get("user")
            .and_then(Value::as_str)
            .and_then(|key| values.get(key))
        {
            object.insert("value".into(), value.clone());
        }
    });
}

fn set_audio_volume(layer: &mut Value, props: &Values) {
    if audio_layer(layer) {
        let muted = props
            .get("resonant_audio_mute")
            .is_some_and(|p| p["value"] == true);
        let level = props
            .get("resonant_audio_volume")
            .and_then(|p| p["value"].as_f64())
            .unwrap_or(100.0);
        layer["volume"]["value"] = json!(if muted { 0.0 } else { level / 100.0 });
    }
}

pub fn edit(path: &Path, kit: &Kit, values: &Values) -> Result<usize> {
    kit.composition.ensure_writable()?;
    edit_with_layers(path, kit, values, None)
}

pub(crate) struct LayerChanges<'a> {
    pub order: &'a [i64],
    pub visibility: &'a [(i64, bool)],
    pub original_copies: &'a BTreeMap<i64, Value>,
    pub copies: &'a BTreeMap<i64, Value>,
}

pub(crate) fn edit_with_layers(
    path: &Path,
    kit: &Kit,
    values: &Values,
    layers: Option<LayerChanges<'_>>,
) -> Result<usize> {
    kit.composition.ensure_writable()?;
    let mut metadata = read_json(path)?;
    let scene_path = scene_file(path, &metadata)?;
    let mut scene = read_json(&scene_path)?;
    let original_scene = scene.clone();
    let specs = metadata
        .pointer_mut("/general/properties")
        .and_then(Value::as_object_mut)
        .context("This scene has no editable properties.")?;
    let mut changes = Values::new();
    for (raw_key, spec) in specs.iter_mut() {
        if let Some(value) = canonical_key(raw_key, kit.specs()).and_then(|key| values.get(&key)) {
            ensure!(
                valid(spec, value),
                "Invalid setting for {}.",
                spec["text"].as_str().unwrap_or(raw_key)
            );
            if spec["value"] != *value {
                spec["value"] = value.clone();
                changes.insert(raw_key.clone(), value.clone());
            }
        }
    }
    update_bindings(&mut scene, &changes);
    if changes.contains_key("resonant_audio_mute") || changes.contains_key("resonant_audio_volume")
    {
        for layer in scene["objects"]
            .as_array_mut()
            .context("Missing scene layers.")?
        {
            set_audio_volume(layer, specs);
        }
    }
    if let Some(layers) = layers {
        let used_ids = scene_ids(&scene);
        let objects = scene["objects"]
            .as_array_mut()
            .context("Missing scene layers.")?;
        for (&id, old) in layers.original_copies {
            ensure!(
                objects.iter().any(|obj| obj == old),
                "Layer copy {id} changed on disk. Reopen the project."
            );
        }
        for (&id, copy) in layers.copies {
            if !layers.original_copies.contains_key(&id) {
                ensure!(
                    scene_ids(copy).is_disjoint(&used_ids),
                    "Layer copy {id} conflicts with an existing scene ID. Reopen the project."
                );
            }
        }
        objects.retain(|obj| {
            !obj["id"]
                .as_i64()
                .is_some_and(|id| layers.original_copies.contains_key(&id))
        });
        objects.extend(layers.copies.values().cloned());
        reorder_objects(objects, layers.order, layers.visibility)?;
    }
    if scene != original_scene {
        write_json(&scene_path, &scene)?;
    }
    if changes.is_empty() {
        return Ok(0);
    }
    if let Err(error) = write_json(path, &metadata) {
        write_json(&scene_path, &original_scene)
            .context("Project save failed and the scene could not be restored.")?;
        return Err(error);
    }
    Ok(changes.len())
}

/// Saves keyframes next to a project and attaches them to its layers.
pub fn save_keyframes(path: &Path, keyframes: &KeyframeTimeline) -> Result<()> {
    let metadata = read_json(path)?;
    let scene_path = scene_file(path, &metadata)?;
    let mut scene = read_json(&scene_path)?;
    let changed = keyframes::bind_scene(&mut scene, keyframes)?;
    keyframes.save_to_project(path.parent().context("Invalid project folder.")?)?;
    if changed {
        write_json(&scene_path, &scene)?;
    }
    Ok(())
}

pub(crate) fn read_editor_scene(path: &Path) -> Result<Value> {
    let metadata = read_json(path)?;
    read_json(&scene_file(path, &metadata)?)
}

pub(crate) fn scene_ids(scene: &Value) -> std::collections::BTreeSet<i64> {
    let mut ids = std::collections::BTreeSet::new();
    fn collect(value: &Value, ids: &mut std::collections::BTreeSet<i64>) {
        match value {
            Value::Object(object) => {
                ids.extend(object.get("id").and_then(Value::as_i64));
                for child in object.values() {
                    collect(child, ids);
                }
            }
            Value::Array(values) => {
                for child in values {
                    collect(child, ids);
                }
            }
            _ => {}
        }
    }
    collect(scene, &mut ids);
    ids
}

#[cfg(test)]
pub fn reorder_scene_layers(
    path: &Path,
    ordered_ids: &[i64],
    visibility: &[(i64, bool)],
) -> Result<()> {
    let metadata = read_json(path)?;
    let scene_path = scene_file(path, &metadata)?;
    let mut scene = read_json(&scene_path)?;
    let objects = scene["objects"]
        .as_array_mut()
        .context("Missing scene layers.")?;

    reorder_objects(objects, ordered_ids, visibility)?;
    write_json(&scene_path, &scene)
}

fn reorder_objects(
    objects: &mut Vec<Value>,
    ordered_ids: &[i64],
    visibility: &[(i64, bool)],
) -> Result<()> {
    let mut seen = std::collections::HashSet::new();
    for &id in ordered_ids {
        ensure!(seen.insert(id), "Duplicate layer ID {id} in reorder list.");
    }

    let mut by_id = std::collections::HashMap::new();
    let mut untracked = Vec::new();
    for obj in objects.drain(..) {
        if let Some(id) = obj.get("id").and_then(Value::as_i64) {
            if seen.contains(&id) {
                by_id.insert(id, obj);
            } else {
                untracked.push(obj);
            }
        } else {
            untracked.push(obj);
        }
    }

    for &id in ordered_ids {
        ensure!(
            by_id.contains_key(&id),
            "Layer ID {id} not found in scene.json."
        );
    }

    let vis_map: std::collections::HashMap<i64, bool> = visibility.iter().copied().collect();
    let mut reordered = Vec::with_capacity(by_id.len() + untracked.len());
    for &id in ordered_ids {
        let mut obj = by_id.remove(&id).unwrap();
        if let Some(&vis) = vis_map.get(&id)
            && (obj["visible"].is_boolean() || obj["visible"].is_null()) {
                obj["visible"] = json!(vis);
            }
        reordered.push(obj);
    }
    reordered.extend(untracked);
    *objects = reordered;
    Ok(())
}

fn stage_global_settings(general: &mut Value, controls: &mut Values, control: bool) {
    let hdr = general["hdr"].as_bool().unwrap_or(false);
    let bloom_strength = if hdr {
        "bloomhdrstrength"
    } else {
        "bloomstrength"
    };
    let bloom_threshold = if hdr {
        "bloomhdrthreshold"
    } else {
        "bloomthreshold"
    };
    let bloom = [
        ("bloom", "resonant_bloom_enabled"),
        (bloom_strength, "resonant_bloom_strength"),
        (bloom_threshold, "resonant_bloom_threshold"),
        ("bloomtint", "resonant_bloom_tint"),
    ];
    let parallax = [
        ("cameraparallax", "resonant_mouse_parallax"),
        ("cameraparallaxamount", "resonant_parallax_strength"),
    ];
    for group in [bloom.as_slice(), parallax.as_slice()] {
        if group.iter().any(|(field, _)| general[*field].is_object()) {
            for (_, key) in group {
                controls.remove(*key);
            }
            continue;
        }
        for (field, key) in group {
            let Some(spec) = controls.get_mut(*key) else {
                continue;
            };
            if !control && !general[*field].is_null() {
                spec["value"] = general[*field].clone();
            }
            if spec["type"] == "slider"
                && let Some(number) = spec["value"].as_f64()
            {
                spec["min"] = json!(spec["min"].as_f64().unwrap_or(number).min(number));
                spec["max"] = json!(spec["max"].as_f64().unwrap_or(number).max(number));
            }
            general[*field] = json!({"user":key,"value":spec["value"]});
        }
    }
}

fn scaled(text: &str, scale: &[f64]) -> Result<String> {
    text.split_whitespace()
        .zip(scale)
        .map(|(number, ratio)| Ok((number.parse::<f64>()? * ratio).to_string()))
        .collect::<Result<Vec<_>>>()
        .map(|items| items.join(" "))
}

/// The bundled looks use the same Arabic fonts, so `presets/shared` holds one copy.
/// Every build, export and saved preset still gets its own. A look copied to another
/// folder finds the fonts next to the app.
pub(crate) fn shared_font(kit: &Path, name: &str) -> Option<PathBuf> {
    if !name.starts_with("assets/fonts/resonant_kit/") {
        return None;
    }
    let beside = kit.with_file_name("shared").join(name);
    if beside.is_file() {
        return Some(beside);
    }
    std::env::current_exe()
        .ok()?
        .ancestors()
        .skip(1)
        .map(|folder| folder.join("presets/shared").join(name))
        .find(|path| path.is_file())
}

pub(crate) fn resolve_asset(root: &Path, asset: &str) -> Result<PathBuf> {
    ensure!(
        asset.split('/').all(|part| basename(part)
            && !part.ends_with(['.', ' '])
            && !part.contains(['<', '>', '"', '|', '?', '*'])
            && !part.chars().any(char::is_control)),
        "Invalid kit asset path."
    );
    Ok(root.join(asset))
}

pub fn install(path: &Path, kit: &Kit, control: bool) -> Result<()> {
    install_kit(path, kit, kit, control)
}

pub fn install_generated(path: &Path, source: &Kit, kit: &Kit, control: bool) -> Result<()> {
    install_kit(path, source, kit, control)?;
    if !source.composition.document.is_null() {
        let mut metadata = read_json(path)?;
        metadata["wallpaperCreatorKitVersion"] = source.composition.document["version"].clone();
        metadata["wallpaperCreatorModules"] = json!(source.composition.selected);
        metadata["wallpaperCreatorModuleRevisions"] = source.composition.project_revisions(&kit.data)?;
        write_json(path, &metadata)?;
    }
    crate::workshop::credits::copy_notices(
        &source.root,
        path.parent().context("Missing project folder")?,
    )?;
    Ok(())
}

pub fn prune_generated(path: &Path, source: &Kit) -> Result<()> {
    let metadata = read_json(path)?;
    let scene = read_json(&scene_file(path, &metadata)?)?;
    source.composition.prune(
        path.parent().context("Missing stage directory")?,
        source.data["assets"].as_array().unwrap(),
        &scene,
        &metadata,
    )
}

fn install_kit(path: &Path, source: &Kit, kit: &Kit, control: bool) -> Result<()> {
    source.composition.ensure_writable()?;
    kit.composition.ensure_writable()?;
    let mut metadata = read_json(path)?;
    let scene_path = scene_file(path, &metadata)?;
    let mut scene = read_json(&scene_path)?;
    let original_scene = scene.clone();
    let canvas = &scene["general"]["orthogonalprojection"];
    let width = canvas["width"]
        .as_f64()
        .filter(|x| *x > 0.0)
        .context("The Scene needs a 2D canvas.")?;
    let height = canvas["height"]
        .as_f64()
        .filter(|x| *x > 0.0)
        .context("The Scene needs a 2D canvas.")?;
    let existing_objects = scene["objects"]
        .as_array()
        .context("The Scene needs a layer list.")?;
    let has_layers = existing_objects.iter().any(|layer| {
        layer["name"]
            .as_str()
            .is_some_and(|name| name.starts_with("Resonant Kit - "))
    });
    let folder = path.parent().context("Invalid project folder.")?;
    let backup = folder.join(".resonant-kit-backup");
    let original_props = metadata
        .pointer("/general/properties")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if (has_layers && original_props.contains_key("resonant_colors_group"))
        || (original_props.contains_key("title_click_quotes")
            && original_props.contains_key("clock_click_stopwatch"))
    {
        return Ok(());
    }
    ensure!(
        !has_layers
            && !backup.exists()
            && !original_props
                .keys()
                .any(|key| kit.specs().contains_key(key)),
        "This project has a conflicting or partial kit installation."
    );
    let mut controls = kit.specs().clone();
    let silent = kit.has_audio_layer() && !folder.join(AUDIO_FILE).is_file();
    if silent {
        controls.retain(|key, _| !key.starts_with("resonant_audio_"));
    }
    let defaults = kit.defaults(
        control,
        metadata["title"].as_str().unwrap_or("My wallpaper"),
    );
    for (key, value) in defaults {
        if let Some(spec) = controls.get_mut(&key) {
            if spec["type"] == "slider"
                && let Some(number) = value.as_f64()
            {
                spec["min"] = json!(spec["min"].as_f64().unwrap_or(number).min(number));
                spec["max"] = json!(spec["max"].as_f64().unwrap_or(number).max(number));
            }
            spec["value"] = value;
        }
    }
    stage_global_settings(&mut scene["general"], &mut controls, control);
    let mut combined = original_props;
    let mut order = combined
        .values()
        .filter_map(|v| v["order"].as_i64())
        .max()
        .unwrap_or(99)
        .max(99);
    let mut index = combined
        .values()
        .filter_map(|v| v["index"].as_i64())
        .max()
        .unwrap_or(-1)
        .max(-1);
    let values = spec_values(&controls);
    let mut property_order: Vec<_> = source.specs().iter().collect();
    property_order.sort_by_key(|(_, spec)| spec["order"].as_i64().unwrap_or_default());
    for (key, _) in property_order {
        let spec = controls.remove(key);
        if spec.is_some() || !source.composition.document.is_null() {
            order += 1;
            index += 1;
        }
        if let Some(mut spec) = spec {
            spec["order"] = json!(order);
            spec["index"] = json!(index);
            combined.insert(key.clone(), spec);
        }
    }
    metadata["general"]["properties"] = json!(combined);
    let mut id = 0;
    traverse(&mut scene, &mut |obj| {
        id = id.max(obj.get("id").and_then(Value::as_i64).unwrap_or_default());
    });
    let x = width
        / kit.data["baseCanvas"]["width"]
            .as_f64()
            .context("Missing kit canvas width.")?;
    let y = height
        / kit.data["baseCanvas"]["height"]
            .as_f64()
            .context("Missing kit canvas height.")?;
    let mut layers = kit.data["layers"]
        .as_array()
        .context("Missing kit layers.")?
        .clone();
    if silent {
        layers.retain(|layer| !audio_layer(layer));
    }
    let quote_credits = crate::quotes::enabled(kit)
        .then(|| crate::quotes::embed(kit, &mut layers))
        .transpose()?;
    let music_bloom_field = if scene["general"]["hdr"] == true {
        "bloomhdrstrength"
    } else {
        "bloomstrength"
    };
    let modular = !source.composition.document.is_null();
    let ids = modular
        .then(|| modules::LayerIds::allocate(source.data["layers"].as_array().unwrap(), id))
        .transpose()?;
    for layer in &mut layers {
        if source.specs().contains_key("resonant_dynamic_group") {
            dynamic::prepare_layer(layer);
        }
        let mut allocation = ids.as_ref().map(|ids| {
            ids.allocation[&layer["id"].as_i64().unwrap()]
                .iter()
                .copied()
        });
        if layer["name"] == "Bass response"
            && let Some(script) = layer["visible"]["script"].as_str()
        {
            layer["visible"]["script"] =
                json!(script.replace("/*CREATOR_MUSIC_BLOOM*/", music_bloom_field));
        }
        set_audio_volume(
            layer,
            metadata["general"]["properties"].as_object().unwrap(),
        );
        if layer.get("particle").is_some() {
            layer["origin"] = json!(scaled(
                layer["origin"].as_str().unwrap_or("0 0 0"),
                &[x, y, 1.0]
            )?);
            layer["scale"] = json!(scaled(
                layer["scale"].as_str().unwrap_or("1 1 1"),
                &[x.min(y); 3]
            )?);
        }
        if matches!(
            layer["name"].as_str(),
            Some("Cursor pulse input" | "Water ripple input" | "Dynamic behavior input")
        ) {
            layer["origin"] = json!(format!("{} {} 0", width / 2.0, height / 2.0));
            layer["size"] = json!(format!("{width} {height}"));
        }
        layer["name"] = json!(format!(
            "Resonant Kit - {}",
            layer["name"].as_str().unwrap_or("Layer")
        ));
        traverse(layer, &mut |obj| {
            if let Some(ids) = &ids {
                modules::remap_references(obj, &ids.references);
            }
            if obj.get("id").and_then(Value::as_i64).is_some() {
                let new_id = if let Some(allocation) = &mut allocation {
                    allocation.next().expect("Layer shape is unchanged")
                } else {
                    id += 1;
                    id
                };
                obj.insert("id".into(), json!(new_id));
            }
        });
        update_bindings(layer, &values);
    }
    scene["objects"].as_array_mut().unwrap().extend(layers);
    let mut files = Vec::new();
    if let Some(credits) = quote_credits {
        files.push(("QUOTE-CREDITS.txt", credits));
    }
    for (name, source) in kit.asset_files()? {
        let content = fs::read(source).with_context(|| format!("Reading kit asset {name}"))?;
        files.push((name, content));
    }
    let mut pending = Vec::new();
    for (name, content) in files {
        let destination = resolve_asset(folder, name)?;
        if destination.exists() {
            ensure!(
                fs::read(&destination)? == content,
                "A different asset is already present at {name}."
            );
        } else {
            pending.push((destination, content));
        }
    }
    let original_metadata = read_json(path)?;
    fs::create_dir(&backup)?;
    let mut copied = Vec::new();
    let result = (|| -> Result<()> {
        for file in [path, &scene_path] {
            fs::copy(file, backup.join(file.file_name().unwrap()))?;
        }
        for (destination, content) in pending {
            fs::create_dir_all(destination.parent().unwrap())?;
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&destination)?;
            copied.push(destination);
            file.write_all(&content)?;
        }
        write_json(&scene_path, &scene)?;
        if let Err(error) = write_json(path, &metadata) {
            write_json(&scene_path, &original_scene)
                .context("Kit install failed and the scene could not be restored.")?;
            return Err(error);
        }
        Ok(())
    })();
    if result.is_err() {
        for file in copied {
            let _ = fs::remove_file(file);
        }
        // A leftover backup folder would block every retry. Keep it only when the
        // originals couldn't be restored.
        if read_json(path).is_ok_and(|data| data == original_metadata)
            && read_json(&scene_path).is_ok_and(|data| data == original_scene)
        {
            let _ = fs::remove_dir_all(&backup);
        }
    }
    result
}

pub fn new_scene(
    folder: &Path,
    title: &str,
    width: u32,
    height: u32,
    preview: &str,
    control: bool,
) -> Result<PathBuf> {
    let path = folder.join("project.json");
    write_json(
        &path,
        &json!({
            "title":title,"type":"scene","file":"scene.json","preview":preview,"version":2,
            "contentrating":"Everyone","description":"","tags":[],"ratingsex":"none","ratingviolence":"none",
            "snapshotformat":-1,"snapshotoverlay":"","visibility":"private","general":{"properties":{}}
        }),
    )?;
    write_json(
        &folder.join("scene.json"),
        &json!({
            "version":5,"camera":{"center":"0 0 -1","eye":"0 0 0","up":"0 1 0"},
            "general":{"bloom":false,"bloomstrength":0.39,"bloomthreshold":0.6,"bloomtint":"1 1 1",
                "cameraparallax":false,"cameraparallaxamount":0.05,"cameraparallaxdelay":0.04,"cameraparallaxmouseinfluence":-0.57,
                "clearenabled":true,"clearcolor":"0 0 0","hdr":false,"nearz":0.01,"farz":10000,
                "orthogonalprojection":{"width":width,"height":height},"zoom":1},
            "objects":[{"id":1,"name":"Wallpaper video","image":"models/wallpaper_video.json",
                "origin":format!("{} {} 0", width as f64 / 2.0, height as f64 / 2.0),"size":format!("{width} {height}"),
                "angles":"0 0 0","scale":if control {"1.0645 1.0645 1"} else {"1 1 1"},"parallaxDepth":"1 1","visible":true}]
        }),
    )?;
    fs::create_dir_all(folder.join("models"))?;
    write_json(
        &folder.join("models/wallpaper_video.json"),
        &json!({"width":width,"height":height,"material":"materials/wallpaper_video.json","nopadding":true}),
    )?;
    write_json(
        &folder.join("materials/wallpaper_video.json"),
        &json!({"passes":[{"shader":"genericimage4","textures":["wallpaper_video"],
        "blending":"translucent","cullmode":"nocull","depthtest":"disabled","depthwrite":"disabled"}]}),
    )?;
    write_json(
        &folder.join("materials/wallpaper_video.tex-json"),
        &json!({"bleedtransparentcolors":true,"clampuvs":true,"format":"rgba8888","halfmip":true,"nonpoweroftwo":true}),
    )?;
    Ok(path)
}

pub fn publish(stage: &Path, root: &Path, title: &str) -> Result<PathBuf> {
    let name = safe_name(title);
    for number in 1..=1000 {
        let folder = root.join(if number == 1 {
            name.clone()
        } else {
            format!("{name}-{number}")
        });
        if folder.exists() {
            continue;
        }
        match fs::rename(stage, &folder) {
            Ok(()) => return Ok(folder),
            Err(_) if folder.exists() => continue,
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("Saving the project in {}", root.display()));
            }
        }
    }
    bail!("Too many projects use this name.")
}

pub fn same_folder(first: &Path, second: &Path) -> bool {
    canonical_folder(first) == canonical_folder(second)
}

fn canonical_folder(path: &Path) -> String {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    resolved
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

pub fn editor_root(chosen: &Path, editor: Option<&Path>) -> PathBuf {
    if let Some(editor) = editor {
        let prefix = format!("{}\\", canonical_folder(editor));
        if canonical_folder(chosen).starts_with(&prefix) {
            return editor.to_owned();
        }
    }
    chosen.to_owned()
}

pub fn in_editor(path: &Path, root: &Path) -> bool {
    path.parent()
        .and_then(Path::parent)
        .is_some_and(|parent| same_folder(parent, root))
}

pub fn add_to_editor(project: &BuiltProject, root: &Path, kit: &Kit) -> Result<BuiltProject> {
    if in_editor(&project.path, root) {
        return Ok(project.clone());
    }
    let source = project.path.parent().context("Invalid project path.")?;
    let prefix = format!("{}\\", canonical_folder(source));
    ensure!(
        !same_folder(source, root) && !canonical_folder(root).starts_with(&prefix),
        "The editor destination is inside the source project."
    );
    let staging = tempfile::Builder::new()
        .prefix(".wallpaper-creator-")
        .tempdir_in(root)?;
    let copy = staging.path().join("project");
    copy_tree(source, &copy, true, false)?;
    let copied = copy.join("project.json");
    let mut metadata = read_json(&copied)?;
    if let Some(properties) = metadata.pointer_mut("/general/properties").and_then(Value::as_object_mut) {
        let mut changed = false;
        for (key, spec) in properties {
            if !clocks::shareable_key(key) && spec["value"] != "" {
                spec["value"] = json!("");
                changed = true;
            }
        }
        if changed {
            write_json(&copied, &metadata)?;
        }
    }
    let folder = publish(&copy, root, &project.title)?;
    BuiltProject::open(folder.join("project.json"), kit)
}

fn copy_tree(source: &Path, dest: &Path, project_root: bool, duplicate: bool) -> io::Result<()> {
    fs::create_dir(dest)?;
    for item in fs::read_dir(source)? {
        let item = item?;
        let kind = item.file_type()?;
        if duplicate && library::private_dir(&item.file_name().to_string_lossy()) {
            continue;
        }
        if kind.is_symlink() || (duplicate && library::linked(&fs::symlink_metadata(item.path())?)) {
            return Err(io::Error::other(
                "Resolve linked files before copying this project.",
            ));
        }
        if kind.is_dir() {
            if project_root
                && (item.file_name() == ".resonant-kit-backup"
                    || item.file_name() == "Wallpaper Settings Kit"
                    || item.path().join("project.json").exists())
            {
                continue;
            }
            copy_tree(&item.path(), &dest.join(item.file_name()), false, duplicate)?;
        } else if kind.is_file() {
            fs::copy(item.path(), dest.join(item.file_name()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_kit() -> Result<Kit> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1");
        Kit::load(root)
    }

    #[test]
    fn kit_validates_all_assets_and_defaults_new_features_off() -> Result<()> {
        let kit = test_kit()?;
        kit.validate_assets()?;
        for control in [true, false] {
            let defaults = kit.defaults(control, "Unit test");
            for toggle in [
                "resonant_visualizer_enabled",
                "resonant_rain_glass_enabled",
                "resonant_water_ripples_enabled",
                "resonant_flip_clock_enabled",
                "resonant_music_panel",
                "resonant_music_replace_quotes",
                "resonant_music_clock_color",
                "resonant_music_particle_color",
                "resonant_music_glow_color",
                "resonant_music_bass",
                "resonant_music_particles",
                "resonant_ca_enabled",
                "resonant_flare_enabled",
                "resonant_selmono_enabled",
                "resonant_vhs_enabled",
                "resonant_pixel_enabled",
                "resonant_letterbox_enabled",
                "resonant_dream_enabled",
                "resonant_camera_enabled",
                "resonant_kaleido_enabled",
                "resonant_cursor_force_enabled",
                "resonant_cursor_flashlight_enabled",
                "resonant_cursor_distort_enabled",
                "resonant_cursor_art_enabled",
            ] {
                assert_eq!(defaults[toggle], json!(false), "{toggle} must default off");
            }
            assert_eq!(defaults["resonant_date_calendar_mode"], json!("gregorian"));
            assert_eq!(defaults["resonant_hijri_day_offset"], json!(0));
        }
        Ok(())
    }

    #[test]
    fn clock_settings_reopen_and_local_events_stay_out_of_copies() -> Result<()> {
        let kit = test_kit()?;
        let scratch = tempfile::tempdir()?;
        let project_folder = scratch.path().join("source");
        fs::create_dir_all(project_folder.join("materials"))?;
        let metadata = new_scene(&project_folder, "Clock test", 1280, 720, "preview.jpg", true)?;
        fs::write(project_folder.join("preview.jpg"), b"fixture")?;
        install(&metadata, &kit, true)?;
        let project = BuiltProject::open(metadata, &kit)?;
        let toggles = ["analog_clock", "circular_clock", "world_clocks", "pomodoro",
            "countdown", "time_progress", "local_events"];
        let mut settings = project.settings(&kit)?;
        let mut changes = Values::new();
        for widget in toggles {
            let key = format!("resonant_{widget}_enabled");
            assert_eq!(settings[&key], false);
            changes.insert(key, json!(true));
        }
        assert_eq!(settings["resonant_pomodoro_work"], 25);
        assert_eq!(settings["resonant_pomodoro_short"], 5);
        assert_eq!(settings[clocks::PRIVATE_EVENTS], "");
        changes.extend(json!({
            "resonant_analog_clock_hour_length": 54,
            "resonant_circular_clock_thickness": 14,
            "resonant_clock_digit_motion": "roll",
            "resonant_world_clocks_cities": "Chicago|America/Chicago|UTC-06:00",
            "resonant_pomodoro_cycles": 3,
            "resonant_countdown_target": "2028-02-29 12:45",
            "resonant_countdown_zone": "UTC+05:30",
            "resonant_time_progress_style": "rings",
            "resonant_local_events_rows": "02-29|Birthday fixture|#667788;2028-02-29|One-off fixture|#aa9933"
        }).as_object().unwrap().clone());
        assert_eq!(edit(&project.path, &kit, &changes)?, changes.len());
        settings = BuiltProject::open(project.path.clone(), &kit)?.settings(&kit)?;
        for (key, value) in &changes {
            assert_eq!(settings[key], *value, "{key}");
        }
        for (key, value) in [
            ("resonant_countdown_target", "2027-02-29 12:45"),
            ("resonant_countdown_zone", "UTC+14:30"),
            (clocks::PRIVATE_EVENTS, "02-30|Invalid|#aabbcc"),
        ] {
            assert!(!valid(&kit.specs()[key], &json!(value)));
        }
        assert!(project_folder.join("shaders/resonant_kit/effects/clock_face.frag").is_file());
        let preset = crate::presets::save_new(&scratch.path().join("presets"), "Clock test", &settings, &kit)?;
        let saved = crate::presets::load(&preset.path, kit.specs())?;
        assert_eq!(saved["resonant_time_progress_style"], "rings");
        assert!(!saved.contains_key(clocks::PRIVATE_EVENTS));
        assert!(!fs::read_to_string(preset.path)?.contains("Birthday fixture"));
        let editor = scratch.path().join("editor");
        fs::create_dir(&editor)?;
        let copy = add_to_editor(&project, &editor, &kit)?;
        assert_eq!(copy.settings(&kit)?[clocks::PRIVATE_EVENTS], "");
        assert_eq!(project.settings(&kit)?[clocks::PRIVATE_EVENTS], changes[clocks::PRIVATE_EVENTS]);
        Ok(())
    }

    #[test]
    fn failed_install_restores_the_project_and_can_be_retried() -> Result<()> {
        let kit = test_kit()?;
        let dir = tempfile::tempdir()?;
        fs::create_dir_all(dir.path().join("materials"))?;
        let meta = new_scene(dir.path(), "Retry", 1920, 1080, "preview.jpg", true)?;
        let before = read_json(&meta)?;
        // Windows can't replace a read-only file, so the final write fails.
        let writable = |on: bool| -> Result<()> {
            let mut mode = fs::metadata(&meta)?.permissions();
            mode.set_readonly(!on);
            Ok(fs::set_permissions(&meta, mode)?)
        };
        writable(false)?;
        let failed = install(&meta, &kit, true);
        writable(true)?;
        ensure!(failed.is_err(), "the read-only project was replaced");
        assert_eq!(read_json(&meta)?, before);
        assert!(!dir.path().join(".resonant-kit-backup").exists());
        install(&meta, &kit, true)
    }

    #[test]
    fn install_sizes_water_input_and_keeps_visualizer_when_silent() -> Result<()> {
        let kit = test_kit()?;
        for has_audio in [true, false] {
            let dir = tempfile::tempdir()?;
            fs::create_dir_all(dir.path().join("materials"))?;
            if has_audio {
                let sound = dir.path().join(AUDIO_FILE);
                fs::create_dir_all(sound.parent().unwrap())?;
                fs::write(sound, b"placeholder")?;
            }
            let meta = new_scene(dir.path(), "Canvas test", 1920, 1080, "preview.jpg", true)?;
            install(&meta, &kit, true)?;
            let project_json = read_json(&meta)?;
            let props = properties(&project_json)?;
            assert!(props.contains_key("resonant_visualizer_enabled"));
            assert!(props.contains_key("resonant_visualizer_bins"));
            assert!(props.contains_key("resonant_rain_glass_enabled"));
            assert!(props.contains_key("resonant_water_ripples_enabled"));
            assert!(props.contains_key("resonant_flip_clock_enabled"));
            assert!(props.contains_key("resonant_date_calendar_mode"));
            assert!(props.contains_key("resonant_hijri_day_offset"));
            assert_eq!(props.contains_key("resonant_audio_mute"), has_audio);
            assert!(props.contains_key("resonant_music_gain"));
            assert!(props.contains_key("resonant_music_panel"));

            let scene = read_json(&dir.path().join("scene.json"))?;
            let controller = scene["objects"]
                .as_array()
                .unwrap()
                .iter()
                .find(|layer| layer["name"] == "Resonant Kit - Bass response")
                .context("Missing music controller")?;
            assert!(
                controller["visible"]["script"]
                    .as_str()
                    .unwrap()
                    .contains("export function mediaPlaybackChanged")
            );
            let water_input = scene["objects"]
                .as_array()
                .unwrap()
                .iter()
                .find(|l| l["name"] == "Resonant Kit - Water ripple input")
                .expect("Water ripple input layer present");
            assert_eq!(water_input["origin"], json!("960 540 0"));
            assert_eq!(water_input["size"], json!("1920 1080"));
        }
        Ok(())
    }

    #[test]
    fn edit_persists_valid_new_settings_and_rejects_invalid_values() -> Result<()> {
        let kit = test_kit()?;
        let dir = tempfile::tempdir()?;
        fs::create_dir_all(dir.path().join("materials"))?;
        let meta = new_scene(dir.path(), "Edit test", 1280, 720, "preview.jpg", true)?;
        install(&meta, &kit, true)?;

        let mut updates = Values::new();
        updates.insert("resonant_visualizer_enabled".into(), json!(true));
        updates.insert("resonant_visualizer_mode".into(), json!("ring"));
        updates.insert("resonant_visualizer_bins".into(), json!(128));
        updates.insert("resonant_rain_glass_enabled".into(), json!(true));
        updates.insert("resonant_rain_glass_refraction".into(), json!(0.5));
        updates.insert("resonant_water_ripples_enabled".into(), json!(true));
        updates.insert("resonant_water_trigger".into(), json!("click"));
        updates.insert("resonant_flip_clock_enabled".into(), json!(true));
        updates.insert("resonant_date_calendar_mode".into(), json!("dual"));
        updates.insert("resonant_hijri_day_offset".into(), json!(-1));
        updates.insert("resonant_music_replace_quotes".into(), json!(true));
        updates.insert("resonant_music_route".into(), json!("brightness"));
        updates.insert("resonant_music_cap".into(), json!(0.65));
        updates.insert("resonant_music_high_bin".into(), json!(53));
        assert_eq!(edit(&meta, &kit, &updates)?, updates.len());

        let reopened = BuiltProject::open(meta.clone(), &kit)?;
        let saved = reopened.settings(&kit)?;
        for (k, v) in &updates {
            assert_eq!(&saved[k], v, "mismatch for {k}");
        }

        for (bad_key, bad_val) in [
            ("resonant_visualizer_bins", json!(8)),
            ("resonant_visualizer_bins", json!(200)),
            ("resonant_hijri_day_offset", json!(5)),
            ("resonant_music_high_bin", json!(64)),
            ("resonant_music_attack", json!(0)),
            ("resonant_music_cap", json!(1.1)),
            ("resonant_date_calendar_mode", json!("invalid")),
        ] {
            let mut invalid = Values::new();
            invalid.insert(bad_key.into(), bad_val);
            assert!(
                edit(&meta, &kit, &invalid).is_err(),
                "{bad_key} should fail"
            );
        }
        Ok(())
    }

    #[test]
    fn cinematic_05_settings_save_reopen_module_export_and_shader_checks() -> Result<()> {
        let mut kit = test_kit()?;
        let kit_check = performance::check_kit(&kit);
        assert!(
            kit_check.errors.is_empty(),
            "kit compatibility & shader checks failed: {:?}",
            kit_check.errors
        );

        let scratch = tempfile::tempdir()?;
        let project_folder = scratch.path().join("cinematic_scene");
        fs::create_dir_all(project_folder.join("materials"))?;
        let meta = new_scene(&project_folder, "Cinematic 05", 1920, 1080, "preview.jpg", false)?;
        fs::write(project_folder.join("preview.jpg"), b"fixture")?;

        // Select only the cinematic module and export into scratch scene.
        let selected: std::collections::BTreeSet<String> = ["cinematic".to_owned()].into_iter().collect();
        kit.composition.select(selected)?;
        install(&meta, &kit, false)?;

        let proj_check = performance::check_project(&meta);
        assert!(
            proj_check.errors.is_empty(),
            "exported cinematic module failed checks: {:?}",
            proj_check.errors
        );

        let scene = read_json(&project_folder.join("scene.json"))?;
        let names: Vec<&str> = scene["objects"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|o| o["name"].as_str())
            .collect();
        for expected in [
            "Resonant Kit - Film grain",
            "Resonant Kit - Breathing and camera movement",
            "Resonant Kit - Kaleidoscope",
            "Resonant Kit - Cinematic LUT",
            "Resonant Kit - Selective monochrome",
            "Resonant Kit - Dream diffusion",
            "Resonant Kit - Depth of field",
            "Resonant Kit - Chromatic aberration",
            "Resonant Kit - Lens flare",
            "Resonant Kit - Pixelation",
            "Resonant Kit - VHS",
            "Resonant Kit - CRT display",
            "Resonant Kit - Letterbox",
        ] {
            assert!(names.contains(&expected), "missing exported cinematic layer {expected}");
        }

        // Settings save / reopen round-trip for all 9 new Guide 05 features.
        let mut updates = Values::new();
        updates.extend(
            json!({
                "resonant_ca_enabled": true,
                "resonant_ca_intensity": 0.75,
                "resonant_ca_center_x": 42,
                "resonant_ca_center_y": 58,
                "resonant_ca_spread": 12,
                "resonant_flare_enabled": true,
                "resonant_flare_intensity": 0.6,
                "resonant_flare_source_x": 120,
                "resonant_flare_source_y": 25,
                "resonant_flare_ghost_count": 6,
                "resonant_selmono_enabled": true,
                "resonant_selmono_hue": 355,
                "resonant_selmono_width": 20,
                "resonant_selmono_feather": 15,
                "resonant_selmono_sat_floor": 0.2,
                "resonant_vhs_enabled": true,
                "resonant_vhs_intensity": 0.65,
                "resonant_vhs_speed": 1.5,
                "resonant_vhs_distortion": 0.5,
                "resonant_pixel_enabled": true,
                "resonant_pixel_size": 8,
                "resonant_letterbox_enabled": true,
                "resonant_letterbox_mode": "1.85:1",
                "resonant_letterbox_safe_region": false,
                "resonant_dream_enabled": true,
                "resonant_dream_intensity": 0.42,
                "resonant_dream_threshold": 0.6,
                "resonant_camera_enabled": true,
                "resonant_camera_pan_mode": "horizontal",
                "resonant_camera_period": 16,
                "resonant_kaleido_enabled": true,
                "resonant_kaleido_segments": 12,
                "resonant_kaleido_scale": 1.25
            })
            .as_object()
            .unwrap()
            .clone(),
        );
        assert_eq!(edit(&meta, &kit, &updates)?, updates.len());
        let saved = BuiltProject::open(meta.clone(), &kit)?.settings(&kit)?;
        for (k, v) in &updates {
            assert_eq!(&saved[k], v, "reopen mismatch for {k}");
        }

        // Invalid values must be rejected cleanly.
        for (bad_k, bad_v) in [
            ("resonant_pixel_size", json!(0)),
            ("resonant_kaleido_segments", json!(2)),
            ("resonant_letterbox_mode", json!("99:1")),
            ("resonant_camera_pan_mode", json!("orbit")),
            ("resonant_flare_source_x", json!(250)),
        ] {
            let mut bad = Values::new();
            bad.insert(bad_k.into(), bad_v);
            assert!(edit(&meta, &kit, &bad).is_err(), "{bad_k} should fail");
        }

        // Verify Dream diffusion cost indicator (Off when disabled, Blur recommendation when enabled).
        let mut off = Values::new();
        off.insert("resonant_dream_enabled".into(), json!(false));
        let dream_off = performance::effects(
            &kit,
            &off,
            false,
            &performance::Tuning::default(),
            (1920, 1080),
        )
        .into_iter()
        .find(|e| e.name == "Dream diffusion")
        .context("missing Dream diffusion effect")?;
        assert_eq!(dream_off.cost(), "Off");

        let mut on = Values::new();
        on.insert("resonant_dream_enabled".into(), json!(true));
        let dream_on = performance::effects(
            &kit,
            &on,
            false,
            &performance::Tuning::default(),
            (1920, 1080),
        )
        .into_iter()
        .find(|e| e.name == "Dream diffusion")
        .context("missing enabled Dream diffusion effect")?;
        assert!(dream_on.score > 0.0);
        assert_eq!(dream_on.recommendation, Some(performance::Recommendation::Blur));
        Ok(())
    }

    #[test]
    fn mouse_06_settings_save_reopen_module_export_and_asset_checks() -> Result<()> {
        let mut kit = test_kit()?;
        let kit_check = performance::check_kit(&kit);
        assert!(
            kit_check.errors.is_empty(),
            "kit compatibility & shader checks failed: {:?}",
            kit_check.errors
        );

        let scratch = tempfile::tempdir()?;
        let project_folder = scratch.path().join("mouse_scene");
        fs::create_dir_all(project_folder.join("materials"))?;
        let meta = new_scene(&project_folder, "Mouse 06", 2560, 1080, "preview.jpg", false)?;
        fs::write(project_folder.join("preview.jpg"), b"fixture")?;

        // Select only the cursor module and export into scratch scene.
        let selected: std::collections::BTreeSet<String> = ["cursor".to_owned()].into_iter().collect();
        kit.composition.select(selected)?;
        install(&meta, &kit, false)?;

        let proj_check = performance::check_project(&meta);
        assert!(
            proj_check.errors.is_empty(),
            "exported cursor module failed checks: {:?}",
            proj_check.errors
        );

        let scene = read_json(&project_folder.join("scene.json"))?;
        let names: Vec<&str> = scene["objects"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|o| o["name"].as_str())
            .collect();
        for expected in [
            "Resonant Kit - Water ripples",
            "Resonant Kit - Water ripple input",
            "Resonant Kit - Cursor flashlight",
            "Resonant Kit - Cursor distortion",
            "Resonant Kit - Cursor pulse input",
            "Resonant Kit - Cursor click pulse",
            "Resonant Kit - Cursor trail",
            "Resonant Kit - Custom cursor artwork",
        ] {
            assert!(names.contains(&expected), "missing exported cursor layer {expected}");
        }

        // Settings save / reopen round-trip for Guide 06 features.
        let mut updates = Values::new();
        updates.extend(
            json!({
                "resonant_cursor_force_enabled": true,
                "resonant_cursor_force_mode": "attract",
                "resonant_cursor_force_strength": 0.72,
                "resonant_cursor_force_radius": 0.3,
                "resonant_cursor_force_damping": 3.5,
                "resonant_cursor_force_max_speed": 500,
                "resonant_cursor_force_snow": true,
                "resonant_cursor_force_bursts": true,
                "resonant_cursor_flashlight_enabled": true,
                "resonant_cursor_flashlight_mode": "reveal_blur",
                "resonant_cursor_flashlight_radius": 0.25,
                "resonant_cursor_flashlight_feather": 0.08,
                "resonant_cursor_flashlight_intensity": 0.8,
                "resonant_cursor_flashlight_blur": 10,
                "resonant_cursor_distort_enabled": true,
                "resonant_cursor_distort_strength": 0.55,
                "resonant_cursor_distort_direction": "inward",
                "resonant_cursor_distort_radius": 0.22,
                "resonant_cursor_distort_decay": 0.9,
                "resonant_cursor_click_action": "both",
                "resonant_cursor_burst_count": 20,
                "resonant_cursor_burst_spread": 240,
                "resonant_cursor_burst_lifetime": 1.1,
                "resonant_cursor_art_enabled": true,
                "resonant_cursor_art_name": "pointer.png",
                "resonant_cursor_art_size": 64,
                "resonant_cursor_art_opacity": 0.85,
                "resonant_cursor_art_hotspot_x": 0.2,
                "resonant_cursor_art_hotspot_y": 0.15,
                "resonant_cursor_trail_color_mode": "gradient",
                "resonant_cursor_trail_color_end": "0.9 0.2 0.7",
                "resonant_cursor_trail_hue_speed": 0.6
            })
            .as_object()
            .unwrap()
            .clone(),
        );
        assert_eq!(edit(&meta, &kit, &updates)?, updates.len());
        let saved = BuiltProject::open(meta.clone(), &kit)?.settings(&kit)?;
        for (k, v) in &updates {
            assert_eq!(&saved[k], v, "reopen mismatch for {k}");
        }

        // Reject invalid Guide 06 settings.
        for (bad_k, bad_v) in [
            ("resonant_cursor_force_mode", json!("orbit")),
            ("resonant_cursor_flashlight_mode", json!("invert")),
            ("resonant_cursor_distort_direction", json!("sideways")),
            ("resonant_cursor_click_action", json!("explode")),
            ("resonant_cursor_burst_count", json!(99)),
            ("resonant_cursor_art_size", json!(4)),
            ("resonant_cursor_art_hotspot_x", json!(1.5)),
            ("resonant_cursor_trail_color_mode", json!("neon")),
        ] {
            let mut bad = Values::new();
            bad.insert(bad_k.into(), bad_v);
            assert!(edit(&meta, &kit, &bad).is_err(), "{bad_k} should fail");
        }

        // Verify flashlight blur indicator (Off when disabled, Blur recommendation when enabled).
        let mut off = Values::new();
        off.insert("resonant_cursor_flashlight_enabled".into(), json!(false));
        let flash_off = performance::effects(
            &kit,
            &off,
            false,
            &performance::Tuning::default(),
            (2560, 1080),
        )
        .into_iter()
        .find(|e| e.name == "Cursor flashlight")
        .context("missing Cursor flashlight effect")?;
        assert_eq!(flash_off.cost(), "Off");

        let mut on = Values::new();
        on.insert("resonant_cursor_flashlight_enabled".into(), json!(true));
        let flash_on = performance::effects(
            &kit,
            &on,
            false,
            &performance::Tuning::default(),
            (2560, 1080),
        )
        .into_iter()
        .find(|e| e.name == "Cursor flashlight")
        .context("missing enabled Cursor flashlight effect")?;
        assert!(flash_on.score > 0.0);
        assert_eq!(flash_on.recommendation, Some(performance::Recommendation::Blur));
        Ok(())
    }

    #[test]
    fn quotes_07_settings_save_reopen_module_export_and_asset_checks() -> Result<()> {
        let mut kit = test_kit()?;
        let kit_check = performance::check_kit(&kit);
        assert!(
            kit_check.errors.is_empty(),
            "kit compatibility & shader checks failed: {:?}",
            kit_check.errors
        );

        // Verify new 07 features default off / legacy-safe.
        for control in [true, false] {
            let defaults = kit.defaults(control, "Quotes 07 defaults");
            assert_eq!(
                defaults["resonant_quote_language"],
                json!(if control { "arabic" } else { "english" })
            );
            assert_eq!(defaults["resonant_quote_dual_order"], json!("en-ar"));
            assert_eq!(defaults["resonant_quote_dual_fallback"], json!("available"));
            assert_eq!(defaults["resonant_quote_panel_enabled"], json!(false));
            assert_eq!(defaults["resonant_quote_reveal_mode"], json!("instant"));
            assert_eq!(defaults["resonant_quote_favorites_only"], json!(false));
            assert_eq!(defaults["resonant_quote_daily_mode"], json!(false));
        }

        // Export ONLY the quotes module into a scratch scene.
        let scratch = tempfile::tempdir()?;
        let project_folder = scratch.path().join("quotes_07_scene");
        fs::create_dir_all(project_folder.join("materials"))?;
        let meta = new_scene(&project_folder, "Quotes 07", 2560, 1440, "preview.jpg", false)?;
        fs::write(project_folder.join("preview.jpg"), b"fixture")?;

        let selected: std::collections::BTreeSet<String> = ["quotes".to_owned()].into_iter().collect();
        kit.composition.select(selected)?;
        install(&meta, &kit, false)?;

        let proj_check = performance::check_project(&meta);
        assert!(
            proj_check.errors.is_empty(),
            "exported quotes module failed checks: {:?}",
            proj_check.errors
        );

        let scene = read_json(&project_folder.join("scene.json"))?;
        let names: Vec<&str> = scene["objects"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|o| o["name"].as_str())
            .collect();
        let panel_pos = names
            .iter()
            .position(|n| *n == "Resonant Kit - Quote panel")
            .context("missing Quote panel layer")?;
        let title_pos = names
            .iter()
            .position(|n| *n == "Resonant Kit - Custom title")
            .context("missing Custom title layer")?;
        let ar_pos = names
            .iter()
            .position(|n| *n == "Resonant Kit - Quote Arabic")
            .context("missing Quote Arabic layer")?;
        let author_pos = names
            .iter()
            .position(|n| *n == "Resonant Kit - Quote author")
            .context("missing Quote author layer")?;
        assert!(panel_pos < title_pos, "Quote panel must render behind Custom title");
        assert!(ar_pos > title_pos && author_pos > title_pos);

        // Save and reopen all 07.01, 07.02, 07.03, 07.04, 07.05, 07.06, 07.07 settings.
        let mut updates = Values::new();
        updates.insert("resonant_show_title".into(), json!(true));
        updates.insert("resonant_quote_language".into(), json!("dual"));
        updates.insert("resonant_quote_dual_order".into(), json!("ar-en"));
        updates.insert("resonant_quote_dual_fallback".into(), json!("paired-only"));
        updates.insert("resonant_quote_en_font".into(), json!("sans"));
        updates.insert("resonant_quote_en_size".into(), json!(22));
        updates.insert("resonant_quote_en_line_spacing".into(), json!(4));
        updates.insert("resonant_quote_en_align".into(), json!("left"));
        updates.insert("resonant_quote_en_color".into(), json!("0.9 0.9 0.9"));
        updates.insert("resonant_quote_ar_font".into(), json!("arabic-amiri"));
        updates.insert("resonant_quote_ar_size".into(), json!(26));
        updates.insert("resonant_quote_ar_line_spacing".into(), json!(6));
        updates.insert("resonant_quote_ar_align".into(), json!("center"));
        updates.insert("resonant_quote_ar_color".into(), json!("0.8 0.95 1"));
        updates.insert("resonant_quote_autofit".into(), json!(true));
        updates.insert("resonant_quote_min_scale".into(), json!(0.5));
        updates.insert("resonant_quote_max_lines".into(), json!(5));
        updates.insert("resonant_quote_overflow".into(), json!("split"));
        updates.insert("resonant_quote_panel_enabled".into(), json!(true));
        updates.insert("resonant_quote_panel_padding".into(), json!(24));
        updates.insert("resonant_quote_panel_radius".into(), json!(16));
        updates.insert("resonant_quote_panel_color".into(), json!("0.1 0.12 0.16"));
        updates.insert("resonant_quote_panel_opacity".into(), json!(0.75));
        updates.insert("resonant_quote_reveal_mode".into(), json!("typewriter"));
        updates.insert("resonant_quote_reveal_duration".into(), json!(1.5));
        updates.insert("resonant_quote_favorites_only".into(), json!(true));
        updates.insert("resonant_quote_favorites".into(), json!("q-abc123, q-def456"));
        updates.insert("resonant_quote_exclusions".into(), json!("q-skip999"));
        updates.insert("resonant_quote_daily_mode".into(), json!(true));
        updates.insert("resonant_quote_collections".into(), json!("Morning=q-abc123,q-def456"));
        updates.insert("resonant_quote_collection_name".into(), json!("Morning"));
        updates.insert("resonant_quote_category_slots".into(), json!("06:00=motivation; 18:00=wisdom"));
        assert_eq!(edit(&meta, &kit, &updates)?, updates.len());

        let saved = BuiltProject::open(meta.clone(), &kit)?.settings(&kit)?;
        for (k, v) in &updates {
            assert_eq!(&saved[k], v, "reopen mismatch for {k}");
        }

        // Reject invalid 07 settings.
        for (bad_k, bad_v) in [
            ("resonant_quote_language", json!("french")),
            ("resonant_quote_dual_order", json!("sideways")),
            ("resonant_quote_dual_fallback", json!("borrow")),
            ("resonant_quote_en_size", json!(2)),
            ("resonant_quote_ar_size", json!(99)),
            ("resonant_quote_panel_opacity", json!(1.5)),
            ("resonant_quote_reveal_mode", json!("explode")),
            ("resonant_quote_favorites", json!("bad id with spaces")),
            ("resonant_quote_collections", json!("BrokenNoEquals")),
            ("resonant_quote_category_slots", json!("25:00=wisdom")),
        ] {
            let mut bad = Values::new();
            bad.insert(bad_k.into(), bad_v);
            assert!(edit(&meta, &kit, &bad).is_err(), "{bad_k} should fail");
        }
        Ok(())
    }
}
