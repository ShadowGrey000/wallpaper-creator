use super::*;
use crate::{media, presets};
use std::sync::atomic::{AtomicBool, Ordering};

fn layer_key(layer: &Value) -> Option<&str> {
    let name = layer["name"].as_str()?.strip_prefix("Resonant Kit - ")?;
    if name.starts_with("Scene grading,") || name == "Vignette and scanlines" {
        Some("Scene grading")
    } else {
        Some(name)
    }
}

// A layer can own effects and passes with separate IDs referenced by the editor.
pub(super) fn preserve_ids(new: &mut Value, old: &Value, mapping: &mut BTreeMap<i64, i64>) {
    match (new, old) {
        (Value::Object(a), Value::Object(b)) => {
            if let (Some(generated), Some(previous)) = (
                a.get("id").and_then(Value::as_i64),
                b.get("id").and_then(Value::as_i64),
            ) {
                mapping.insert(generated, previous);
                a.insert("id".into(), json!(previous));
            }
            for (key, value) in a {
                if let Some(previous) = b.get(key) {
                    preserve_ids(value, previous, mapping);
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            for (item, prior) in a.iter_mut().zip(b) {
                if item["file"] == prior["file"] {
                    preserve_ids(item, prior, mapping);
                }
            }
        }
        _ => (),
    }
}

fn keep_values(kit: &Kit, old: &Values) -> Result<Values> {
    let manifest = kit.root.join("preset.json");
    let mut values = if manifest.is_file() {
        presets::load(&manifest, kit.specs())?
    } else {
        Values::new()
    };
    for (name, spec) in old {
        if let (Some(new), Some(value)) = (kit.specs().get(name), spec.get("value")) {
            ensure!(
                valid(new, value) || kit.look.get(name) == Some(value),
                "The saved value for {name} isn't supported by this kit. No files changed."
            );
            values.insert(name.clone(), value.clone());
        }
    }
    // Older versions used a zero strength as the off switch.
    for effect in ["vignette", "glitch", "scanline"] {
        let toggle = format!("resonant_{effect}_enabled");
        let strength = format!("resonant_{effect}_strength");
        if !old.contains_key(&toggle)
            && kit.specs().contains_key(&toggle)
            && let Some(n) = old.get(&strength).and_then(|spec| spec["value"].as_f64())
        {
            values.insert(toggle, json!(n > 0.0));
            if n == 0.0 {
                values.insert(strength.clone(), kit.specs()[&strength]["value"].clone());
            }
        }
    }
    Ok(values)
}

pub(super) fn check_target(root: &Path, rel: &Path) -> Result<()> {
    let mut path = root.to_path_buf();
    for component in rel.components() {
        ensure!(
            matches!(component, std::path::Component::Normal(_)),
            "Invalid update path."
        );
        path.push(component);
        match fs::symlink_metadata(&path) {
            Ok(m) => {
                ensure!(!m.is_symlink(), "Cannot update linked files.");
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    ensure!(
                        m.file_attributes() & 0x400 == 0,
                        "Cannot update linked directories."
                    );
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

mod history;
pub(super) use history::commit;
pub use history::{Recovery, history, restore};

pub struct FeaturePlan {
    root: PathBuf,
    work: tempfile::TempDir,
    changes: Vec<history::Change>,
    originals: [(PathBuf, Value); 2],
    pub retained: Values,
}

impl FeaturePlan {
    pub fn backup_directory(&self) -> PathBuf {
        history::backup_directory(&self.root)
    }

    pub fn files(&self) -> impl Iterator<Item = &Path> {
        self.changes.iter().map(|change| change.path.as_path())
    }

    pub fn apply(self, cancel: &AtomicBool) -> Result<Option<PathBuf>> {
        ensure!(!cancel.load(Ordering::Relaxed), "Canceled.");
        for (path, expected) in &self.originals {
            check_target(&self.root, Path::new(path.file_name().unwrap()))?;
            ensure!(
                read_json(path)? == *expected,
                "Project changed since review: {}",
                path.display()
            );
        }
        history::apply(&self.root, &self.work.path().join("project"), self.changes)
    }
}

pub fn update_features(
    project: &BuiltProject,
    kit: &Kit,
    cancel: &AtomicBool,
    mut report: impl FnMut(&str, f32),
) -> Result<Option<PathBuf>> {
    let plan = plan_features(&project.path, kit, cancel, &mut report)?;
    report("Backing up and installing changes", 0.98);
    plan.apply(cancel)
}
pub fn plan_features(
    project: &Path,
    kit: &Kit,
    cancel: &AtomicBool,
    mut report: impl FnMut(&str, f32),
) -> Result<FeaturePlan> {
    ensure!(!cancel.load(Ordering::Relaxed), "Canceled.");
    kit.composition.ensure_writable()?;
    report("Checking project and preset", 0.05);
    let path = library::canonical(project)?;
    BuiltProject::open(path.clone(), kit)?;
    let root = path.parent().context("Missing project directory")?;
    check_target(
        root.parent().context("Missing project parent")?,
        Path::new("Wallpaper Creator backups"),
    )?;
    let backups = history::backup_directory(root);
    ensure!(
        !backups.try_exists()? || backups.is_dir(),
        "Backup location must be a folder."
    );
    let mut meta = read_json(&path)?;
    let scene_path = scene_file(&path, &meta)?;
    check_target(root, Path::new(scene_path.file_name().unwrap()))?;
    let mut scene = read_json(&scene_path)?;
    let original_meta = meta.clone();
    let original_scene = scene.clone();
    let old = properties(&original_meta)?;
    ensure!(
        old.contains_key("resonant_colors_group"),
        "Choose a Creator project with the Resonant kit."
    );
    let mut values = keep_values(kit, old)?;
    let retained = values
        .iter()
        .filter(|(key, value)| old.get(*key).and_then(|spec| spec.get("value")) == Some(*value))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let controls = meta["general"]["properties"].as_object_mut().unwrap();
    controls
        .retain(|name, _| !kit.specs().contains_key(name) && !name.starts_with("resonant_audio_"));
    // Unwrap only kit-owned globals so install() can bind them again.
    for field in scene["general"]
        .as_object_mut()
        .context("Missing scene settings")?
        .values_mut()
    {
        if field["user"]
            .as_str()
            .is_some_and(|key| kit.specs().contains_key(key))
        {
            *field = field["value"].take();
        }
    }
    let names: Vec<_> = kit.data["layers"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|l| l["name"].as_str())
        .collect();
    let managed = |layer: &Value| {
        layer_key(layer).is_some_and(|k| k == "Scene grading" || names.contains(&k))
    };
    let mut existing = std::collections::BTreeSet::new();
    for layer in original_scene["objects"]
        .as_array()
        .context("Missing layer list")?
        .iter()
        .filter(|l| managed(l))
    {
        let key = layer_key(layer).unwrap();
        ensure!(
            existing.insert(key),
            "Multiple kit layers named {key}. No files changed."
        );
    }
    ensure!(!existing.is_empty(), "No matching preset layers to update.");
    // Reserve all original layer and nested effect IDs. Only install into a scratch
    // scene, then merge the generated layers into the original ordering below.
    let mut max_id = 0;
    traverse(&mut scene, &mut |o| {
        max_id = max_id.max(o.get("id").and_then(Value::as_i64).unwrap_or_default());
    });
    scene["objects"] = json!([{"id":max_id,"name":"ID reservation"}]);
    let work = tempfile::Builder::new()
        .prefix(".wallpaper-creator-update-")
        .tempdir_in(root.parent().context("Missing parent")?)?;
    let stage = work.path().join("project");
    fs::create_dir(&stage)?;
    let staged_meta = stage.join("project.json");
    let scene_name = PathBuf::from(scene_path.file_name().unwrap());
    write_json(&staged_meta, &meta)?;
    write_json(&stage.join(&scene_name), &scene)?;
    let mut files = Vec::new();
    if kit.has_audio_layer() {
        if root.join(AUDIO_FILE).is_file() {
            // The real sound file stays in place. The installer only needs its presence.
            fs::create_dir_all(stage.join(AUDIO_FILE).parent().unwrap())?;
            fs::File::create(stage.join(AUDIO_FILE))?;
        } else {
            let video = root.join("materials/wallpaper_video.mp4");
            if video.is_file() {
                let source = media::probe(&video, cancel)?;
                if !source.audio.is_empty() {
                    fs::create_dir_all(stage.join("materials"))?;
                    media::prepare_layers(
                        &video,
                        &source,
                        &stage,
                        work.path(),
                        kit,
                        cancel,
                        &mut report,
                    )?;
                    files.push(PathBuf::from("materials/wallpaper_video.tex"));
                    files.push(PathBuf::from(AUDIO_FILE));
                }
            }
        }
    }
    report("Refreshing feature layers and assets", 0.90);
    install(&staged_meta, kit, true)?;
    let mut fresh = read_json(&staged_meta)?;
    let fresh_props = fresh["general"]["properties"].as_object_mut().unwrap();
    // Reserve all original ordering slots and reuse the indices of existing keys.
    // Unknown fields within existing property definitions survive the refresh.
    for field in ["index", "order"] {
        let mut next = old
            .values()
            .filter_map(|spec| spec[field].as_i64())
            .max()
            .unwrap_or(-1);
        let mut ordered: Vec<_> = fresh_props
            .iter_mut()
            .filter(|(key, _)| kit.specs().contains_key(*key))
            .collect();
        ordered.sort_by_key(|(_, spec)| spec[field].as_i64());
        for (key, spec) in ordered {
            if let Some(previous) = old.get(key).and_then(|spec| spec.get(field)) {
                spec[field] = previous.clone();
            } else {
                next = next
                    .checked_add(1)
                    .context("Property index range exhausted")?;
                spec[field] = json!(next);
            }
        }
    }
    for (key, spec) in fresh_props.iter_mut() {
        if let (Some(prior), Some(current)) = (
            old.get(key).and_then(Value::as_object),
            spec.as_object_mut(),
        ) {
            for (field, value) in prior {
                current
                    .entry(field.clone())
                    .or_insert_with(|| value.clone());
            }
        }
    }
    write_json(&staged_meta, &fresh)?;
    values.retain(|k, _| fresh["general"]["properties"].get(k).is_some());
    edit(&staged_meta, kit, &values)?;
    let mut updated = read_json(&stage.join(&scene_name))?;
    let layers = updated["objects"].as_array_mut().unwrap();
    let generated = layers.split_off(1);
    let mut replacements = std::collections::BTreeMap::new();
    let mut additions = Vec::new();
    for layer in generated {
        let key = layer_key(&layer)
            .context("Missing kit layer name")?
            .to_owned();
        if existing.contains(key.as_str()) {
            let group = (std::mem::take(&mut additions), layer);
            ensure!(
                replacements.insert(key, group).is_none(),
                "Duplicate kit layer name."
            );
        } else {
            additions.push(layer);
        }
    }
    let mut ordered = Vec::new();
    let mut insert_at = None;
    let mut id_mapping = BTreeMap::new();
    for old in original_scene["objects"].as_array().unwrap() {
        if managed(old) {
            if let Some((before, mut new)) = replacements.remove(layer_key(old).unwrap()) {
                ordered.extend(before);
                preserve_ids(&mut new, old, &mut id_mapping);
                ordered.push(new);
            }
            insert_at = Some(ordered.len());
        } else {
            ordered.push(old.clone());
        }
    }
    let pos = insert_at.unwrap_or(ordered.len());
    ordered.splice(pos..pos, additions);
    for layer in ordered.iter_mut().filter(|layer| managed(layer)) {
        traverse(layer, &mut |object| {
            modules::remap_references(object, &id_mapping)
        });
    }
    *layers = ordered;
    keyframes::bind_scene(&mut updated, &KeyframeTimeline::load_from_project(root)?)?;
    write_json(&stage.join(&scene_name), &updated)?;
    BuiltProject::open(staged_meta, kit)?;
    for item in kit.data["assets"].as_array().unwrap() {
        let name = item.as_str().context("Invalid kit asset")?;
        ensure!(
            name.split('/').nth(1) == Some("resonant_kit"),
            "Unmanaged asset in preset: {name}"
        );
        files.push(PathBuf::from(name));
    }
    if crate::quotes::enabled(kit) {
        files.push("QUOTE-CREDITS.txt".into());
    }
    files.push(scene_name);
    files.push("project.json".into());
    ensure!(!cancel.load(Ordering::Relaxed), "Canceled.");
    let changes = history::plan(root, &stage, files.into_iter().map(|path| (path, true)))?;
    ensure!(
        read_json(&path)? == original_meta && read_json(&scene_path)? == original_scene,
        "The editor changed the project. Close it and retry."
    );
    Ok(FeaturePlan {
        root: root.to_owned(),
        work,
        changes,
        originals: [(path, original_meta), (scene_path, original_scene)],
        retained,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_targets_are_rejected_before_updates() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let root = folder.path().join("project");
        let stage = folder.path().join("stage");
        fs::create_dir(&root)?;
        fs::create_dir(&stage)?;
        fs::write(root.join("scene.json"), "original")?;
        fs::write(stage.join("scene.json"), "updated")?;
        fs::write(stage.join("extra.txt"), "added")?;
        // A repeated target must be rejected during preflight.
        let files = vec!["scene.json".into(), "extra.txt".into(), "extra.txt".into()];
        assert!(commit(&root, &stage, files).is_err());
        assert_eq!(fs::read_to_string(root.join("scene.json"))?, "original");
        assert!(!root.join("extra.txt").exists());
        Ok(())
    }
}
