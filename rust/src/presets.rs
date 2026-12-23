mod portable;
pub use portable::{Package, absolute_string, import_zip};
use crate::project::{self, Kit, Values};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

const FORMAT: &str = "wallpaper-creator-kit";

#[derive(Clone, Debug)]
pub struct Preset {
    pub path: PathBuf,
    pub name: String,
    pub bundled: bool,
    /// Artwork shown for this preset in the look gallery.
    pub preview: Option<PathBuf>,
}

pub fn list(folder: &Path) -> Result<Vec<Preset>> {
    fs::create_dir_all(folder).with_context(|| format!("Creating {}", folder.display()))?;
    let mut entries = Vec::new();
    for item in fs::read_dir(folder)? {
        let item = item?;
        let kind = item.file_type()?;
        let bundled = kind.is_dir();
        let item_path = item.path();
        let path = if bundled && !manifest(&item_path).is_file() && is_kit_folder(&item_path) {
            item_path
        } else {
            manifest(&item_path)
        };
        if (!bundled && !kind.is_file())
            || (!path.is_dir()
                && !(path.is_file()
                    && path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))))
        {
            continue;
        }
        let data = project::read_json(&path).ok();
        let preview = data
            .as_ref()
            .filter(|_| bundled)
            .and_then(|data| preview_image(&path, data));
        let name = data
            .and_then(|data| {
                data["name"]
                    .as_str()
                    .or_else(|| data["title"].as_str())
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| {
                path.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            });
        entries.push(Preset {
            path,
            name,
            bundled,
            preview,
        });
    }
    entries.sort_by_cached_key(|entry| entry.name.to_lowercase());
    Ok(entries)
}

fn preview_image(manifest: &Path, data: &serde_json::Value) -> Option<PathBuf> {
    project::resolve_asset(manifest.parent()?, data["preview"].as_str()?)
        .ok()
        .filter(|file| file.is_file())
}

fn manifest(path: &Path) -> PathBuf {
    if path.is_dir() {
        path.join("preset.json")
    } else {
        path.to_owned()
    }
}

fn is_kit_folder(path: &Path) -> bool {
    path.join("settings.json").is_file() && path.join("control-look.json").is_file()
}

pub fn kit(path: &Path) -> Result<Option<Arc<Kit>>> {
    let file = manifest(path);
    let root = file.parent().context("The preset needs a kit folder.")?;
    if file.is_file() {
        let data = project::read_json(&file)?;
        if data["format"] != FORMAT {
            return Ok(None);
        }
        ensure!(
            data["version"].as_u64().is_some_and(|version| version >= 2),
            "This full kit preset version is unsupported."
        );
    } else {
        ensure!(
            path.is_dir() && is_kit_folder(path),
            "This preset’s kit folder is missing."
        );
    }
    let mut kit = Kit::load(root.to_owned()).context("Opening the preset’s full kit")?;
    if file.is_file() {
        let data = project::read_json(&file)?;
        if let Some(version) = data["version"].as_u64().filter(|version| *version > 2) {
            kit.composition.require_reader(version);
        }
        if kit.composition.issues.is_empty() && let Some(selected) = data.get("selectedModules") {
            kit.composition
                .select(serde_json::from_value(selected.clone())?)?;
        }
    }
    kit.validate_assets()?;
    Ok(Some(Arc::new(kit)))
}

pub fn load(path: &Path, specs: &Values) -> Result<Values> {
    let manifest = manifest(path);
    if path.is_dir() && !manifest.is_file() && is_kit_folder(path) {
        return Ok(Values::new());
    }
    let data = project::read_json(&manifest)?;
    let source = data
        .get("settings")
        .or_else(|| data.pointer("/general/properties"))
        .or_else(|| data.get("properties"))
        .unwrap_or(&data)
        .as_object()
        .context("Expected a JSON settings object.")?;
    let mut result = Values::new();
    let mut invalid = Vec::new();
    for (key, entry) in source {
        let Some(key) = project::canonical_key(key, specs) else {
            continue;
        };
        let spec = &specs[&key];
        if spec.get("value").is_none() || !project::clocks::shareable_key(&key) {
            continue;
        }
        let value = entry.get("value").unwrap_or(entry);
        if project::valid(spec, value) {
            result.insert(key, value.clone());
        } else {
            invalid.push(spec["text"].as_str().unwrap_or(&key).to_owned());
        }
    }
    ensure!(
        invalid.is_empty(),
        "Invalid preset values for {}.",
        invalid.join(", ")
    );
    ensure!(
        !result.is_empty(),
        "This file has no recognized wallpaper settings."
    );
    Ok(result)
}

pub fn save(path: &Path, name: &str, values: &Values, draft: &Kit) -> Result<()> {
    ensure!(
        !values.is_empty(),
        "There are no wallpaper settings to save."
    );
    draft.composition.ensure_writable()?;
    let bundle = kit(path)?.context("Save this older preset as a new full kit preset first.")?;
    bundle.composition.ensure_writable()?;
    let path = manifest(path);
    let mut document = project::read_json(&path)?;
    let mut snapshot = document["settings"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    snapshot.extend(load(&path, bundle.specs())?);
    snapshot.extend(
        values
            .iter()
            .filter(|(key, value)| {
                bundle
                    .specs()
                    .get(*key)
                    .is_some_and(|spec| project::valid(spec, value))
            })
            .map(|(key, value)| (key.clone(), value.clone())),
    );
    project::clocks::redact(&mut snapshot);
    document["name"] = json!(name);
    document["settings"] = json!(snapshot);
    if project::same_folder(&draft.root, &bundle.root) && !draft.composition.document.is_null() {
        document["selectedModules"] = json!(draft.composition.selected);
    }
    project::write_json(&path, &document)
}

fn write_manifest(path: &Path, name: &str, values: &Values) -> Result<()> {
    let mut values = values.clone();
    project::clocks::redact(&mut values);
    project::write_json(
        path,
        &json!({"format":FORMAT,"version":2,"name":name,"settings":values}),
    )
}

pub fn save_new(folder: &Path, name: &str, values: &Values, kit: &Kit) -> Result<Preset> {
    let name = name.trim();
    ensure!(!name.is_empty(), "Enter a preset name.");
    ensure!(
        !values.is_empty(),
        "There are no wallpaper settings to save."
    );
    fs::create_dir_all(folder)?;
    let stage = tempfile::Builder::new()
        .prefix(".preset-")
        .tempdir_in(folder)?;
    let bundle = stage.path().join("kit");
    fs::create_dir(&bundle)?;
    kit.copy_to(&bundle)?;
    let source = kit.root.join("preset.json");
    let file = bundle.join("preset.json");
    if source.is_file() {
        let mut document = project::read_json(&source)?;
        let mut settings = document["settings"]
            .as_object()
            .cloned()
            .unwrap_or_default();
        settings.extend(values.clone());
        project::clocks::redact(&mut settings);
        document["format"] = json!(FORMAT);
        document["version"] = json!(2);
        document["name"] = json!(name);
        document["settings"] = json!(settings);
        // The copied module manifest records the draft selection.
        document.as_object_mut().unwrap().remove("selectedModules");
        project::write_json(&file, &document)?;
    } else {
        write_manifest(&file, name, values)?;
    }
    load(&bundle, kit.specs())?;
    let path = project::publish(&bundle, folder, name)?.join("preset.json");
    Ok(Preset {
        path,
        name: name.into(),
        bundled: true,
        preview: None,
    })
}

pub fn import(file: &Path, folder: &Path, fallback: &Kit, name: Option<&str>) -> Result<Preset> {
    let bundled = kit(file)?;
    let source = bundled.as_deref().unwrap_or(fallback);
    let values = load(file, source.specs())?;
    let metadata = project::read_json(&manifest(file))?;
    let name = name
        .or_else(|| metadata["name"].as_str())
        .or_else(|| metadata["title"].as_str())
        .or_else(|| file.file_stem().and_then(|name| name.to_str()))
        .unwrap_or("Wallpaper preset");
    save_new(folder, name, &values, source)
}
