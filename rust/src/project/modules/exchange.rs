use super::*;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::sync::atomic::AtomicBool;

mod upgrade;
pub use upgrade::*;

const PACKAGE: &str = "module-package.json";
const MAX_FILE: u64 = 64 * 1024 * 1024;
const MAX_TOTAL: u64 = 256 * 1024 * 1024;
const MAX_FILES: usize = 2048;

#[derive(Clone, Debug, Deserialize, serde::Serialize, PartialEq, Eq)]
struct FileStamp {
    size: u64,
    sha256: String,
}

fn stamp(bytes: &[u8]) -> FileStamp {
    FileStamp {
        size: bytes.len() as u64,
        sha256: format!("{:x}", Sha256::digest(bytes)),
    }
}

pub(crate) fn package_path(root: &Path, name: &str) -> Result<PathBuf> {
    let path = resolve_asset(root, name)?;
    for part in name.split('/') {
        let stem = part
            .split('.')
            .next()
            .unwrap()
            .trim_end()
            .to_ascii_lowercase();
        let device = ["con", "aux", "prn", "nul", "conin$", "conout$"].contains(&stem.as_str())
            || ["com", "lpt"].iter().any(|prefix| {
                stem.strip_prefix(prefix).is_some_and(|tail| {
                    matches!(
                        tail,
                        "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    )
                })
            });
        ensure!(!device, "Reserved path component in {name}");
    }
    updater::check_target(root, Path::new(name))?;
    Ok(path)
}

pub(crate) fn bounded(root: &Path, name: &str, limit: u64) -> Result<Vec<u8>> {
    let mut path = package_path(root, name)?;
    if !path.is_file()
        && let Some(shared) = shared_font(root, name)
    {
        path = shared;
    }
    let file = fs::File::open(&path).with_context(|| format!("Opening {}", path.display()))?;
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && metadata.len() <= limit,
        "Invalid file or size for {name}"
    );
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= limit,
        "File size limit exceeded for {name}"
    );
    Ok(bytes)
}

pub(crate) fn parsed(bytes: &[u8]) -> Result<Value> {
    Ok(serde_json::from_slice(
        bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes),
    )?)
}

pub(crate) fn inventory(data: &Value, preset: bool) -> Result<BTreeSet<String>> {
    let mut names = BTreeSet::from([
        "settings.json".into(),
        "control-look.json".into(),
        FILE.into(),
    ]);
    if preset {
        names.insert("preset.json".into());
    }
    let mut paths = BTreeSet::new();
    for asset in data["assets"]
        .as_array()
        .context("Missing package asset list")?
    {
        let name = asset.as_str().context("Invalid asset path")?;
        ensure!(
            paths.insert(name.to_lowercase()),
            "Duplicate asset path {name}"
        );
        names.insert(format!("assets/{name}"));
    }
    if data["quoteLibrary"] == 1 {
        names.extend(["quotes.json".into(), "QUOTE-CREDITS.txt".into()]);
    }
    Ok(names)
}

fn store(root: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let path = package_path(root, name)?;
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(path, bytes)?;
    Ok(())
}

pub(crate) fn validate_asset(path: &Path, bytes: &[u8]) -> Result<()> {
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "json" | "tex-json" => {
            parsed(bytes)?;
        }
        "txt" | "vert" | "frag" | "js" => {
            std::str::from_utf8(bytes)?;
        }
        "ttf" | "otf" => ensure!(
            bytes.len() >= 12 && matches!(&bytes[..4], b"\0\x01\0\0" | b"OTTO" | b"true"),
            "Invalid font"
        ),
        "png" => {
            let mut reader = png::Decoder::new_with_limits(
                std::io::Cursor::new(bytes),
                png::Limits {
                    bytes: MAX_FILE as usize,
                },
            )
            .read_info()?;
            let len = reader
                .output_buffer_size()
                .filter(|len| *len as u64 <= MAX_FILE)
                .context("PNG decoded size exceeds limit")?;
            reader.next_frame(&mut vec![0; len])?;
            reader.finish()?;
        }
        "flac" | "wav" | "ogg" | "mp3" | "mp4" | "webm" | "jpg" | "jpeg" | "gif" => {
            let format = match ext.as_str() {
                "mp4" => "mov",
                "webm" => "matroska",
                "jpg" | "jpeg" => "jpeg_pipe",
                _ => &ext,
            };
            let mut probe = crate::media::ffmpeg_tool("WALLPAPER_CREATOR_FFPROBE", "ffprobe");
            probe
                .args([
                    "-v",
                    "error",
                    "-protocol_whitelist",
                    "file",
                    "-f",
                    format,
                    "-show_entries",
                    "stream=codec_type,codec_name",
                    "-of",
                    "json",
                    "-i",
                ])
                .arg(path);
            let output: Value = serde_json::from_str(&crate::media::run(
                probe,
                &AtomicBool::new(false),
                Some(std::time::Duration::from_secs(15)),
                |_| {},
            )?)?;
            ensure!(
                output["streams"]
                    .as_array()
                    .is_some_and(|streams| streams.iter().any(|stream| matches!(
                        stream["codec_type"].as_str(),
                        Some("audio" | "video")
                    ) && stream["codec_name"]
                        .as_str()
                        .is_some_and(|name| !name.is_empty()))),
                "No media streams found"
            );
        }
        _ => bail!("Unsupported packaged asset type .{ext}"),
    }
    Ok(())
}

pub struct ModulePackage {
    _stage: tempfile::TempDir,
    pub kit: Kit,
    pub files: Vec<String>,
    pub requested: BTreeSet<String>,
}

impl ModulePackage {
    pub fn inspect(root: &Path) -> Result<Self> {
        updater::check_target(
            root.parent().context("Missing package parent")?,
            Path::new(root.file_name().context("Missing package folder")?),
        )?;
        let document = parsed(&bounded(root, PACKAGE, 1024 * 1024)?)?;
        ensure!(
            document["format"] == "wallpaper-creator-module-package" && document["version"] == 1,
            "Unsupported module package format"
        );
        let files: BTreeMap<String, FileStamp> = serde_json::from_value(document["files"].clone())?;
        let requested: BTreeSet<String> = serde_json::from_value(document["requested"].clone())?;
        ensure!(
            !requested.is_empty() && files.len() <= MAX_FILES,
            "Invalid package inventory"
        );
        let mut size = 0;
        for (name, entry) in &files {
            package_path(root, name)?;
            ensure!(entry.size <= MAX_FILE, "File too large: {name}");
            size += entry.size;
            ensure!(size <= MAX_TOTAL, "Package exceeds total size limit");
        }
        let settings = parsed(&bounded(root, "settings.json", MAX_FILE)?)?;
        let mut expected = inventory(&settings, files.contains_key("preset.json"))?;
        for &name in crate::workshop::credits::ROOT_NOTICES {
            if files.contains_key(name) {
                expected.insert(name.to_owned());
            }
        }
        ensure!(
            files.keys().eq(expected.iter()),
            "Package inventory differs from the kit"
        );
        let stage = tempfile::tempdir()?;
        fs::create_dir(stage.path().join("assets"))?;
        for (name, expected) in &files {
            let bytes = bounded(root, name, expected.size)?;
            ensure!(
                &stamp(&bytes) == expected,
                "Checksum or size mismatch for {name}"
            );
            store(stage.path(), name, &bytes)?;
        }
        let kit = if files.contains_key("preset.json") {
            crate::presets::kit(stage.path())?
                .context("Package preset must be a full kit")?
                .as_ref()
                .clone()
        } else {
            Kit::load(stage.path().into())?
        };
        ensure!(
            requested.is_subset(&kit.composition.selected),
            "Requested modules are missing"
        );
        kit.validate_assets()?;
        for name in files.keys().filter(|name| name.starts_with("assets/")) {
            let bytes = bounded(stage.path(), name, MAX_FILE)?;
            validate_asset(&stage.path().join(name), &bytes)
                .with_context(|| format!("Invalid asset {name}"))?;
        }
        if crate::quotes::enabled(&kit) {
            crate::quotes::read(&kit)?;
        }
        Ok(Self {
            _stage: stage,
            kit,
            files: files.into_keys().collect(),
            requested,
        })
    }

    pub fn merge_into(&self, base: &Kit, target: &Path) -> Result<()> {
        base.composition.ensure_writable()?;
        self.kit.composition.ensure_writable()?;
        ensure!(!base.composition.legacy, "Choose a versioned target kit");
        ensure!(
            base.data["baseCanvas"] == self.kit.data["baseCanvas"],
            "Kit canvases differ"
        );
        let mut data = base.data.clone();
        let mut manifest = base.composition.document.clone();
        let mut selected = base.composition.selected.clone();
        let mut added_layers = BTreeSet::new();
        let mut added_keys = BTreeSet::new();
        let mut added_modules = 0;
        for incoming in &self.kit.composition.manifest.modules {
            if let Some(existing) = base
                .composition
                .manifest
                .modules
                .iter()
                .find(|module| module.id == incoming.id)
            {
                ensure!(
                    existing.version == incoming.version
                        && existing.layers == incoming.layers
                        && existing.property_keys == incoming.property_keys
                        && existing.dependencies == incoming.dependencies
                        && existing.asset_paths == incoming.asset_paths
                        && existing.dynamic_assets == incoming.dynamic_assets,
                    "Module {} conflicts with the target kit",
                    incoming.id
                );
            } else {
                added_modules += 1;
                added_layers.extend(incoming.layers.iter().copied());
                added_keys.extend(incoming.property_keys.iter().cloned());
                let records = self.kit.composition.document["modules"].as_array().unwrap();
                manifest["modules"].as_array_mut().unwrap().push(
                    records
                        .iter()
                        .find(|record| record["id"] == incoming.id)
                        .unwrap()
                        .clone(),
                );
            }
            if self.kit.composition.selected.contains(&incoming.id) {
                selected.insert(incoming.id.clone());
            }
        }
        ensure!(
            added_modules > 0 || selected != base.composition.selected,
            "The target kit already has these modules selected"
        );
        manifest["selected"] = json!(selected);
        if !self.kit.composition.manifest.preserve_assets.is_empty() {
            manifest["preserveAssets"] = json!(
                base.composition
                    .manifest
                    .preserve_assets
                    .union(&self.kit.composition.manifest.preserve_assets)
                    .collect::<Vec<_>>()
            );
        }
        let layers = data["layers"].as_array_mut().unwrap();
        let occupied: BTreeSet<_> = layers
            .iter()
            .filter_map(|layer| layer["id"].as_i64())
            .collect();
        ensure!(
            added_layers.is_disjoint(&occupied),
            "Imported layer IDs conflict with the target kit"
        );
        layers.extend(
            self.kit.data["layers"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|layer| {
                    layer["id"]
                        .as_i64()
                        .is_some_and(|id| added_layers.contains(&id))
                })
                .cloned(),
        );
        let properties = data["properties"].as_object_mut().unwrap();
        let mut look = base.look.clone();
        for key in &added_keys {
            ensure!(
                !properties
                    .keys()
                    .any(|existing| existing.eq_ignore_ascii_case(key)),
                "Conflicting property ID {key}"
            );
            properties.insert(key.clone(), self.kit.specs()[key].clone());
            if let Some(value) = self.kit.look.get(key) {
                look.insert(key.clone(), value.clone());
            }
        }
        let add_quotes = crate::quotes::enabled(&self.kit) && !crate::quotes::enabled(base);
        if add_quotes {
            data["quoteLibrary"] = json!(1);
        }
        publish_kit(target, |stage| {
            base.copy_to(stage)?;
            let assets = data["assets"].as_array_mut().unwrap();
            let occupied: BTreeSet<_> = assets
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_lowercase)
                .collect();
            for (name, _) in self.kit.asset_files()? {
                let rel = format!("assets/{name}");
                let bytes = bounded(&self.kit.root, &rel, MAX_FILE)?;
                if occupied.contains(&name.to_lowercase()) {
                    ensure!(
                        assets.iter().any(|asset| asset == name)
                            && bounded(stage, &rel, MAX_FILE)? == bytes,
                        "Incoming asset conflicts with target kit: {name}"
                    );
                } else {
                    store(stage, &rel, &bytes)?;
                    assets.push(json!(name));
                }
            }
            if add_quotes {
                store(
                    stage,
                    "quotes.json",
                    &bounded(&self.kit.root, "quotes.json", MAX_FILE)?,
                )?;
            }
            crate::workshop::credits::copy_notices(&self.kit.root, stage)?;
            write_json(&stage.join("settings.json"), &data)?;
            write_json(&stage.join("control-look.json"), &json!(look))?;
            write_json(&stage.join(FILE), &manifest)?;
            let base_preset = base.root.join("preset.json");
            let incoming_preset = self.kit.root.join("preset.json");
            if base_preset.is_file() || incoming_preset.is_file() {
                let mut preset = if base_preset.is_file() {
                    read_json(&base_preset)?
                } else {
                    json!({"format":"wallpaper-creator-kit","version":2,
                        "name":target.file_name().unwrap_or_default().to_string_lossy(),"settings":{}})
                };
                if incoming_preset.is_file() {
                    let source = read_json(&incoming_preset)?;
                    let saved = preset["settings"]
                        .as_object_mut()
                        .context("Invalid base preset settings")?;
                    for key in &added_keys {
                        if let Some(value) = source["settings"].get(key) {
                            saved.entry(key.clone()).or_insert_with(|| value.clone());
                        }
                    }
                }
                preset
                    .as_object_mut()
                    .context("Invalid base preset")?
                    .remove("selectedModules");
                write_json(&stage.join("preset.json"), &preset)?;
            }
            let merged = Kit::load(stage.into())?;
            merged.composition.ensure_writable()?;
            merged.validate_assets()?;
            Ok(())
        })
    }

    pub fn install_kit(&self, target: &Path) -> Result<()> {
        self.kit.composition.ensure_writable()?;
        publish_kit(target, |stage| {
            self.kit.copy_to(stage)?;
            if self.kit.root.join("preset.json").is_file() {
                fs::copy(self.kit.root.join("preset.json"), stage.join("preset.json"))?;
            }
            Ok(())
        })
    }
}

fn publish_kit(target: &Path, prepare: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    ensure!(!target.exists(), "Choose a new folder name");
    let stage = tempfile::tempdir_in(target.parent().context("Missing destination parent")?)?;
    prepare(stage.path())?;
    fs::rename(stage.path(), target).context("Installing the staged kit")?;
    Ok(())
}

pub fn export_modules(kit: &Kit, ids: BTreeSet<String>, target: &Path) -> Result<()> {
    kit.composition.ensure_writable()?;
    ensure!(
        !kit.composition.legacy && !ids.is_empty(),
        "Select modules from a versioned kit"
    );
    let mut selected = kit.composition.clone();
    selected.select(ids.clone())?;
    let mut data = kit.data.clone();
    selected.apply(&mut data);
    // Keep shared assets and use the existing scene/asset reference walk to
    // retain text, shader, material and dynamic dependencies of selected layers.
    publish_kit(target, |stage| {
        let assets = stage.join("assets");
        fs::create_dir(&assets)?;
        for (name, _) in kit.asset_files()? {
            let rel = format!("assets/{name}");
            let bytes = bounded(&kit.root, &rel, MAX_FILE)?;
            store(stage, &rel, &bytes)?;
        }
        let mut references = data.clone();
        references.as_object_mut().unwrap().remove("assets");
        selected.prune(
            &assets,
            data["assets"].as_array().unwrap(),
            &references,
            &Value::Null,
        )?;
        data["assets"]
            .as_array_mut()
            .unwrap()
            .retain(|name| assets.join(name.as_str().unwrap()).is_file());
        let mut manifest = selected.document.clone();
        manifest["modules"]
            .as_array_mut()
            .unwrap()
            .retain(|module| {
                module["id"]
                    .as_str()
                    .is_some_and(|id| selected.selected.contains(id))
            });
        manifest["selected"] = json!(selected.selected);
        let look: Values = kit
            .look
            .iter()
            .filter(|(key, _)| data["properties"].get(*key).is_some())
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        write_json(&stage.join("settings.json"), &data)?;
        write_json(&stage.join("control-look.json"), &json!(look))?;
        write_json(&stage.join(FILE), &manifest)?;
        if data["quoteLibrary"] == 1 {
            store(
                stage,
                "quotes.json",
                &bounded(&kit.root, "quotes.json", MAX_FILE)?,
            )?;
        }
        crate::workshop::credits::copy_notices(&kit.root, stage)?;
        let has_preset = kit.root.join("preset.json").is_file();
        if has_preset {
            let mut preset = parsed(&bounded(&kit.root, "preset.json", MAX_FILE)?)?;
            let active = data["properties"].as_object().unwrap();
            if let Some(values) = preset["settings"].as_object_mut() {
                crate::project::clocks::redact(values);
                values.retain(|key, _| {
                    canonical_key(key, kit.specs()).is_none_or(|key| active.contains_key(&key))
                });
            }
            if let Some(wrapper) = preset.as_object_mut() {
                wrapper.remove("selectedModules");
            }
            write_json(&stage.join("preset.json"), &preset)?;
        }
        let mut names = inventory(&data, has_preset)?;
        for &name in crate::workshop::credits::ROOT_NOTICES {
            if stage.join(name).is_file() {
                names.insert(name.to_owned());
            }
        }
        let files: BTreeMap<_, _> = names
            .into_iter()
            .map(|name| Ok((name.clone(), stamp(&bounded(stage, &name, MAX_FILE)?))))
            .collect::<Result<_>>()?;
        write_json(
            &stage.join(PACKAGE),
            &json!({
                "format":"wallpaper-creator-module-package","version":1,"requested":ids,"files":files
            }),
        )?;
        ModulePackage::inspect(stage)?;
        Ok(())
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Difference {
    pub path: String,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

fn normalized(kit: &Kit) -> Result<Values> {
    let mut snapshot = Values::new();
    let mut manifest = kit.composition.document.clone();
    if let Some(modules) = manifest["modules"].as_array_mut() {
        for module in modules.iter_mut() {
            for key in [
                "dependencies",
                "layers",
                "propertyKeys",
                "assetPaths",
                "dynamicAssets",
                "requiredCapabilities",
            ] {
                if let Some(items) = module[key].as_array_mut() {
                    items.sort_by_cached_key(Value::to_string);
                }
            }
        }
        let distinct: Values = modules
            .iter()
            .filter_map(|module| Some((module["id"].as_str()?.to_owned(), module.clone())))
            .collect();
        if distinct.len() == modules.len() {
            manifest["modules"] = json!(distinct);
        }
    }
    for key in ["selected", "preserveAssets"] {
        if let Some(items) = manifest[key].as_array_mut() {
            items.sort_by_cached_key(Value::to_string);
        }
    }
    if manifest.is_object() && kit.composition.issues.is_empty() {
        manifest["selected"] = json!(kit.composition.selected);
    }
    snapshot.insert("Modules".into(), manifest);
    let mut data = kit.data.clone();
    let layers = data.as_object_mut().unwrap().remove("layers").unwrap();
    data.as_object_mut().unwrap().remove("assets");
    let mut defaults = crate::project::spec_values(kit.specs());
    kit.composition.defaults(&mut defaults);
    crate::project::clocks::redact(&mut defaults);
    snapshot.insert("Effective defaults".into(), json!(defaults));
    snapshot.insert("Settings".into(), data);
    snapshot.insert("CONTROL settings".into(), json!(kit.look));
    snapshot.insert(
        "Layer order".into(),
        json!(
            layers
                .as_array()
                .unwrap()
                .iter()
                .map(|layer| &layer["id"])
                .collect::<Vec<_>>()
        ),
    );
    snapshot.insert("Local overrides".into(), json!({}));
    if kit.root.join("preset.json").is_file() {
        let mut preset = parsed(&bounded(&kit.root, "preset.json", MAX_FILE)?)?;
        let overrides: Values = crate::presets::load(&kit.root, kit.specs())?
            .into_iter()
            .filter(|(key, value)| defaults.get(key) != Some(value))
            .collect();
        if let Some(fields) = preset.as_object_mut() {
            fields.remove("settings");
            fields.remove("selectedModules");
            fields.remove("name");
        }
        snapshot.insert("Preset".into(), preset);
        snapshot.insert("Local overrides".into(), json!(overrides));
    }
    for layer in layers.as_array().unwrap() {
        snapshot.insert(format!("Layer {}", layer["id"]), layer.clone());
    }
    for (name, _) in kit.asset_files()? {
        let bytes = bounded(&kit.root, &format!("assets/{name}"), MAX_FILE)?;
        let bytes = if name.ends_with(".json") || name.ends_with(".tex-json") {
            serde_json::to_vec(&parsed(&bytes)?)?
        } else {
            bytes
        };
        snapshot.insert(format!("Asset {name}"), json!(stamp(&bytes).sha256));
    }
    for name in ["quotes.json", "QUOTE-CREDITS.txt"] {
        if crate::quotes::enabled(kit) && kit.root.join(name).is_file() {
            let bytes = bounded(&kit.root, name, MAX_FILE)?;
            let bytes = if name.ends_with(".json") {
                serde_json::to_vec(&parsed(&bytes)?)?
            } else {
                bytes
            };
            snapshot.insert(format!("Asset {name}"), json!(stamp(&bytes).sha256));
        }
    }
    Ok(snapshot)
}

pub(crate) fn compare_values(
    path: String,
    a: Option<&Value>,
    b: Option<&Value>,
    changes: &mut Vec<Difference>,
) {
    if a == b {
        return;
    }
    if let (Some(Value::Object(a)), Some(Value::Object(b))) = (a, b) {
        for key in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
            compare_values(format!("{path} / {key}"), a.get(key), b.get(key), changes);
        }
    } else {
        changes.push(Difference {
            path,
            before: a.cloned(),
            after: b.cloned(),
        });
    }
}

pub fn compare_kits(left: &Kit, right: &Kit) -> Result<Vec<Difference>> {
    let left = normalized(left)?;
    let right = normalized(right)?;
    let mut changes = Vec::new();
    for key in left.keys().chain(right.keys()).collect::<BTreeSet<_>>() {
        if key != "Effective defaults" {
            compare_values(key.clone(), left.get(key), right.get(key), &mut changes);
        }
    }
    for change in &mut changes {
        if let Some(key) = change.path.strip_prefix("Local overrides / ") {
            if change.before.is_none() {
                change.before = left["Effective defaults"].get(key).cloned();
                change.path.push_str(" (previously inherited)");
            } else if change.after.is_none() {
                change.after = right["Effective defaults"].get(key).cloned();
                change.path.push_str(" (now inherited)");
            }
        }
    }
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kit() -> Result<Kit> {
        Kit::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1"))
    }

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|id| (*id).into()).collect()
    }

    #[test]
    fn package_round_trip_transitive_and_reject_escape() -> Result<()> {
        let kit = kit()?;
        let temp = tempfile::tempdir()?;
        let folder = temp.path().join("package");
        export_modules(&kit, set(&["visualizer"]), &folder)?;
        let package = ModulePackage::inspect(&folder)?;
        assert_eq!(
            package.kit.composition.selected,
            set(&["core", "audio-analysis", "visualizer"])
        );
        assert!(package.files.iter().any(|name| name.ends_with("OFL.txt")));
        assert!(!package.kit.specs().contains_key("resonant_show_clock"));
        let dest = temp.path().join("clean-kit");
        assert!(!dest.exists());
        package.install_kit(&dest)?;
        let reopened = Kit::load(dest)?;
        assert!(compare_kits(&package.kit, &reopened)?.is_empty());
        let clock = temp.path().join("clock-package");
        export_modules(&kit, set(&["clock-date"]), &clock)?;
        let merged = temp.path().join("merged");
        ModulePackage::inspect(&clock)?.merge_into(&reopened, &merged)?;
        let merged = Kit::load(merged)?;
        assert_eq!(
            merged.composition.selected,
            set(&["core", "audio-analysis", "visualizer", "clock-date"])
        );
        assert!(merged.specs().contains_key("resonant_show_clock"));
        assert!(merged.specs().contains_key("resonant_visualizer_enabled"));
        let index = folder.join(PACKAGE);
        let mut document = read_json(&index)?;
        document["files"]["../escape.txt"] = json!({"size":0,"sha256":""});
        write_json(&index, &document)?;
        let error = ModulePackage::inspect(&folder).err().unwrap().to_string();
        assert!(error.contains("path"), "{error}");
        assert!(!temp.path().join("escape.txt").exists());
        Ok(())
    }

    #[test]
    fn package_validates_media_even_with_matching_checksum() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("media-package");
        export_modules(&kit()?, set(&["weather", "cinematic"]), &root)?;
        let package = ModulePackage::inspect(&root)?;
        assert!(
            package
                .files
                .iter()
                .any(|name| name.ends_with("weather_thunder.flac"))
        );
        assert!(
            package
                .files
                .iter()
                .any(|name| name.ends_with("lut_table.png"))
        );
        let mut document = read_json(&root.join(PACKAGE))?;
        let media = "assets/materials/resonant_kit/effects/lut_table.png";
        fs::write(root.join(media), b"Bad PNG")?;
        document["files"][media] = json!(stamp(b"Bad PNG"));
        write_json(&root.join(PACKAGE), &document)?;
        let error = ModulePackage::inspect(&root)
            .err()
            .context("Malformed PNG should fail")?;
        assert!(error.to_string().contains("Invalid asset"), "{error:#}");
        Ok(())
    }

    #[test]
    fn future_major_is_read_only_and_missing_dependencies_have_reasons() -> Result<()> {
        let kit = kit()?;
        let temp = tempfile::tempdir()?;
        kit.copy_to(temp.path())?;
        let manifest = temp.path().join(FILE);
        let original = read_json(&manifest)?;
        let mut future = original.clone();
        future["version"] = json!(99);
        future["unknown"] = json!({"futureData":true});
        write_json(&manifest, &future)?;
        let mut readonly = Kit::load(temp.path().into())?;
        assert_eq!(readonly.composition.document, future);
        assert!(readonly.composition.select(set(&["core"])).is_err());
        assert!(readonly.copy_to(temp.path()).is_err());
        assert_eq!(read_json(&manifest)?, future);
        let mut broken = original.clone();
        broken["modules"][0]["dependencies"] = json!(["missing"]);
        write_json(&manifest, &broken)?;
        let unavailable = Kit::load(temp.path().into())?;
        assert!(unavailable.composition.issues["core"].contains("Missing dependency missing"));
        let preset = temp.path().join("preset.json");
        write_json(&manifest, &original)?;
        write_json(
            &preset,
            &json!({"format":"wallpaper-creator-kit","version":99,"future":true}),
        )?;
        let future_preset = crate::presets::kit(&preset)?.unwrap();
        assert!(future_preset.composition.ensure_writable().is_err());
        Ok(())
    }

    #[test]
    fn comparison_distinguishes_module_defaults_and_preset_overrides() -> Result<()> {
        let baseline = kit()?;
        let temp = tempfile::tempdir()?;
        let left = temp.path().join("left");
        let right = temp.path().join("right");
        for folder in [&left, &right] {
            fs::create_dir(folder)?;
            baseline.copy_to(folder)?;
        }
        let key = "resonant_clock_size";
        let manual = "resonant_clock_color";
        let write_preset = |folder: &Path, color: &str| {
            write_json(
                &folder.join("preset.json"),
                &json!({"format":"wallpaper-creator-kit","version":2,
                "name":"Comparison fixture","settings":{(manual):color}}),
            )
        };
        write_preset(&left, "0.2 0.3 0.4")?;
        write_preset(&right, "0.6 0.7 0.8")?;
        let mut manifest = read_json(&left.join(FILE))?;
        let module = manifest["modules"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|entry| entry["id"] == "clock-date")
            .unwrap();
        module["defaults"][key] = json!(39);
        write_json(&left.join(FILE), &manifest)?;
        manifest["modules"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|entry| entry["id"] == "clock-date")
            .unwrap()["defaults"][key] = json!(42);
        write_json(&right.join(FILE), &manifest)?;
        let old = crate::presets::kit(&left)?.unwrap();
        let new = crate::presets::kit(&right)?.unwrap();
        let changes = compare_kits(&old, &new)?;
        assert_eq!(changes.len(), 2, "{changes:?}");
        assert!(changes.iter().any(|entry| entry.path
            == format!("Modules / modules / clock-date / defaults / {key}")
            && entry.before == Some(json!(39))
            && entry.after == Some(json!(42))));
        assert!(
            changes
                .iter()
                .any(|entry| entry.path == format!("Local overrides / {manual}")
                    && entry.before == Some(json!("0.2 0.3 0.4"))
                    && entry.after == Some(json!("0.6 0.7 0.8")))
        );
        Ok(())
    }

    #[test]
    fn comparison_ignores_json_order_and_reports_one_color() -> Result<()> {
        let kit = kit()?;
        let temp = tempfile::tempdir()?;
        kit.copy_to(temp.path())?;
        fs::copy(
            kit.root.join("preset.json"),
            temp.path().join("preset.json"),
        )?;
        let path = temp.path().join("control-look.json");
        let look = read_json(&path)?;
        let items: Vec<_> = look
            .as_object()
            .unwrap()
            .iter()
            .rev()
            .map(|(key, value)| format!("{}:{}", json!(key), value))
            .collect();
        fs::write(&path, format!("{{ {} }}", items.join(", ")))?;
        let capture = Kit::load(temp.path().into())?;
        // Draft selection is represented explicitly in the saved kit.
        let mut left = kit.clone();
        left.composition.document["selected"] = json!(left.composition.selected);
        assert!(compare_kits(&left, &capture)?.is_empty());
        let mut changed = look;
        changed["resonant_clock_color"] = json!("0.2 0.3 0.4");
        write_json(&path, &changed)?;
        let changes = compare_kits(&left, &Kit::load(temp.path().into())?)?;
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, "CONTROL settings / resonant_clock_color");
        Ok(())
    }
}
