use super::*;
use serde::{Deserialize, Deserializer, de::Error};
use std::collections::{BTreeMap, BTreeSet};

mod exchange;
pub use exchange::*;

pub const FILE: &str = "modules.json";
const READER: u32 = 1;

fn unique<'de, D, T>(deserializer: D) -> std::result::Result<BTreeSet<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Ord,
{
    let mut set = BTreeSet::new();
    for item in Vec::<T>::deserialize(deserializer)? {
        if !set.insert(item) {
            return Err(D::Error::custom("Duplicate entry in module manifest"));
        }
    }
    Ok(set)
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Module {
    pub id: String,
    pub name: String,
    pub version: u32,
    pub minimum_reader_version: u32,
    #[serde(default)]
    required_capabilities: BTreeSet<String>,
    #[serde(deserialize_with = "unique")]
    dependencies: BTreeSet<String>,
    #[serde(deserialize_with = "unique")]
    layers: BTreeSet<i64>,
    #[serde(deserialize_with = "unique")]
    property_keys: BTreeSet<String>,
    #[serde(deserialize_with = "unique")]
    asset_paths: BTreeSet<String>,
    defaults: Values,
    #[serde(default)]
    migrations: BTreeMap<u32, BTreeMap<String, Vec<ValueMigration>>>,
    #[serde(default, deserialize_with = "unique")]
    dynamic_assets: BTreeSet<String>,
    #[serde(default)]
    required: bool,
}

#[derive(Clone, Deserialize)]
struct ValueMigration {
    from: Value,
    to: Value,
}

impl Module {
    pub fn capabilities(&self) -> String {
        if self.required_capabilities.is_empty() {
            String::new()
        } else {
            format!(
                " · {}",
                self.required_capabilities
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
    }
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub version: u32,
    pub modules: Vec<Module>,
    #[serde(default, deserialize_with = "unique")]
    preserve_assets: BTreeSet<String>,
    #[serde(default)]
    selected: Option<BTreeSet<String>>,
}

#[derive(Clone)]
pub struct Composition {
    pub document: Value,
    pub manifest: Manifest,
    pub selected: BTreeSet<String>,
    order: Vec<usize>,
    legacy: bool,
    pub issues: BTreeMap<String, String>,
}

impl Composition {
    pub fn load(root: &Path, data: &Value) -> Result<Self> {
        let path = root.join(FILE);
        let document = match fs::symlink_metadata(&path) {
            Ok(_) => read_json(&path)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Value::Null,
            Err(error) => return Err(error.into()),
        };
        let legacy = document.is_null() && !path.exists();
        let layers = data["layers"].as_array().unwrap();
        let properties = data["properties"].as_object().unwrap();
        let assets = data["assets"].as_array().unwrap();
        let asset_names: BTreeSet<_> = assets.iter().filter_map(Value::as_str).collect();
        let layer_ids: BTreeSet<_> = layers.iter().filter_map(|l| l["id"].as_i64()).collect();
        let future = document["version"]
            .as_u64()
            .filter(|v| *v > u64::from(READER));
        if let Some(version) = future {
            let modules = document["modules"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|module| serde_json::from_value(module.clone()).ok())
                .collect();
            return Ok(Self {
                document,
                manifest: Manifest {
                    version: u32::try_from(version).unwrap_or(u32::MAX),
                    modules,
                    preserve_assets: BTreeSet::new(),
                    selected: None,
                },
                selected: BTreeSet::new(),
                order: Vec::new(),
                legacy,
                issues: BTreeMap::from([(
                    String::new(),
                    format!("Preset module format v{version} requires a newer reader."),
                )]),
            });
        }
        let manifest = if legacy {
            Manifest {
                version: READER,
                modules: vec![Module {
                    id: "legacy-kit".into(),
                    name: "Full kit".into(),
                    version: 1,
                    minimum_reader_version: 1,
                    required_capabilities: BTreeSet::new(),
                    required: true,
                    dependencies: BTreeSet::new(),
                    layers: layer_ids.clone(),
                    property_keys: properties.keys().cloned().collect(),
                    asset_paths: asset_names.iter().map(|name| (*name).to_owned()).collect(),
                    defaults: spec_values(properties),
                    migrations: BTreeMap::new(),
                    dynamic_assets: BTreeSet::new(),
                }],
                preserve_assets: BTreeSet::new(),
                selected: None,
            }
        } else {
            serde_json::from_value::<Manifest>(document.clone())
                .context("Invalid module manifest")?
        };
        let mut owners = BTreeSet::new();
        let mut keys = BTreeSet::new();
        let mut files = BTreeSet::new();
        let check_asset = |name: &str| -> Result<()> {
            resolve_asset(root, name)?;
            ensure!(asset_names.contains(name), "Unknown module asset {name}");
            Ok(())
        };
        if !legacy {
            ensure!(
                layer_ids.len() == layers.len() && layer_ids.iter().all(|id| *id > 0),
                "Module kits require unique positive layer IDs"
            );
            ensure!(
                asset_names.len() == assets.len()
                    && asset_names
                        .iter()
                        .map(|name| name.to_ascii_lowercase())
                        .collect::<BTreeSet<_>>()
                        .len()
                        == assets.len(),
                "Module kits require unique asset paths"
            );
            LayerIds::allocate(layers, 0)?;
            for name in &manifest.preserve_assets {
                check_asset(name)?;
            }
        }
        ensure!(
            manifest.version == READER && !manifest.modules.is_empty(),
            "Unsupported or empty module manifest"
        );
        let mut by_id = BTreeMap::new();
        for (index, module) in manifest.modules.iter().enumerate() {
            ensure!(
                !module.id.is_empty()
                    && module
                        .id
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                    && !module.name.trim().is_empty()
                    && !module.name.chars().any(char::is_control)
                    && module.version > 0
                    && module.minimum_reader_version > 0,
                "Invalid module identity or version for {}",
                module.id
            );
            ensure!(
                by_id.insert(module.id.clone(), index).is_none(),
                "Duplicate module ID {}",
                module.id
            );
            if legacy {
                continue;
            }
            for id in &module.layers {
                ensure!(
                    layer_ids.contains(id) && owners.insert(id),
                    "Missing or multiply owned layer {id}"
                );
            }
            for key in &module.property_keys {
                ensure!(
                    !key.trim().is_empty()
                        && properties.get(key).is_some_and(Value::is_object)
                        && keys.insert(key.to_ascii_lowercase()),
                    "Missing, conflicting, or multiply owned property {key}"
                );
            }
            for (key, value) in &module.defaults {
                ensure!(
                    module.property_keys.contains(key) && valid(&properties[key], value),
                    "Invalid default for {key} in {}",
                    module.id
                );
            }
            for (&version, migrations) in &module.migrations {
                ensure!(
                    (1..module.version).contains(&version),
                    "Invalid migration source version for {}",
                    module.id
                );
                for (key, rules) in migrations {
                    ensure!(
                        module.property_keys.contains(key) && !rules.is_empty(),
                        "Invalid migration property {key}"
                    );
                    for (index, rule) in rules.iter().enumerate() {
                        ensure!(
                            valid(&properties[key], &rule.to)
                                && rules[..index]
                                    .iter()
                                    .all(|previous| previous.from != rule.from),
                            "Invalid or ambiguous migration for {key}"
                        );
                    }
                }
            }
            for name in &module.asset_paths {
                check_asset(name)?;
                ensure!(files.insert(name), "Multiply owned asset {name}");
            }
            for name in &module.dynamic_assets {
                check_asset(name)?;
            }
        }
        let mut issues = BTreeMap::new();
        for module in &manifest.modules {
            let mut reasons = Vec::new();
            if module.minimum_reader_version > READER {
                reasons.push(format!(
                    "Requires reader v{}",
                    module.minimum_reader_version
                ));
            }
            for capability in &module.required_capabilities {
                if capability != "scene-kit-v1" {
                    reasons.push(format!("Missing capability {capability}"));
                }
            }
            for id in &module.dependencies {
                if !by_id.contains_key(id) {
                    reasons.push(format!("Missing dependency {id}"));
                }
            }
            if !reasons.is_empty() {
                issues.insert(module.id.clone(), reasons.join(". "));
            }
        }
        if !issues.is_empty() {
            loop {
                let previous = issues.len();
                for module in &manifest.modules {
                    if !issues.contains_key(&module.id)
                        && let Some(dep) = module
                            .dependencies
                            .iter()
                            .find(|id| issues.contains_key(*id))
                    {
                        issues.insert(module.id.clone(), format!("Incompatible dependency {dep}"));
                    }
                }
                if issues.len() == previous {
                    break;
                }
            }
            let selected = manifest
                .selected
                .clone()
                .unwrap_or_else(|| by_id.into_keys().collect());
            return Ok(Self {
                document,
                manifest,
                selected,
                order: Vec::new(),
                legacy,
                issues,
            });
        }
        let mut order = Vec::new();
        let mut sorted = BTreeSet::new();
        while sorted.len() < by_id.len() {
            let ready = by_id.iter().find(|&(id, &index)| {
                !sorted.contains(id) && manifest.modules[index].dependencies.is_subset(&sorted)
            });
            let Some((id, &index)) = ready else {
                let mut chain = Vec::new();
                let mut id = by_id.keys().find(|id| !sorted.contains(*id)).unwrap();
                while !chain.contains(&id) {
                    chain.push(id);
                    id = manifest.modules[by_id[id]]
                        .dependencies
                        .iter()
                        .find(|id| !sorted.contains(*id))
                        .unwrap();
                }
                let start = chain.iter().position(|key| *key == id).unwrap();
                chain.push(id);
                bail!(
                    "Module dependency cycle: {}",
                    chain[start..]
                        .iter()
                        .map(|id| id.as_str())
                        .collect::<Vec<_>>()
                        .join(" -> ")
                );
            };
            sorted.insert(id.clone());
            order.push(index);
        }
        if !legacy {
            let owners: BTreeMap<_, _> = manifest
                .modules
                .iter()
                .flat_map(|m| m.layers.iter().map(|id| (*id, m.id.as_str())))
                .collect();
            let mut requirements = BTreeMap::<&str, BTreeSet<&str>>::new();
            for &index in &order {
                let module = &manifest.modules[index];
                let dependencies = module
                    .dependencies
                    .iter()
                    .flat_map(|id| {
                        std::iter::once(id.as_str())
                            .chain(requirements[id.as_str()].iter().copied())
                    })
                    .collect();
                requirements.insert(&module.id, dependencies);
            }
            for layer in layers {
                let owner = owners.get(&layer["id"].as_i64().unwrap());
                let mut layer = layer.clone();
                let mut unsafe_reference = None;
                traverse(&mut layer, &mut |object| {
                    visit_references(object, |reference| {
                        if let Some(target) = reference.as_i64().and_then(|id| owners.get(&id)) {
                            let declared = owner.is_some_and(|id| {
                                id == target || requirements[id].contains(target)
                            });
                            if !declared && !manifest.modules[by_id[*target]].required {
                                unsafe_reference = Some(*target);
                            }
                        }
                    });
                });
                ensure!(
                    unsafe_reference.is_none(),
                    "Layer {} requires a declared dependency on module {}",
                    layer["id"],
                    unsafe_reference.unwrap_or_default()
                );
            }
        }
        let initial = manifest.selected.clone().unwrap_or(sorted);
        let mut result = Self {
            document,
            manifest,
            selected: BTreeSet::new(),
            order,
            legacy,
            issues,
        };
        result.select(initial)?;
        Ok(result)
    }

    pub fn ensure_writable(&self) -> Result<()> {
        ensure!(
            self.issues.is_empty(),
            "Read-only preset. {}",
            self.issues.values().cloned().collect::<Vec<_>>().join(" ")
        );
        Ok(())
    }

    pub fn require_reader(&mut self, version: u64) {
        self.issues.insert(
            String::new(),
            format!("Full kit preset v{version} requires a newer reader."),
        );
    }

    pub(super) fn project_revisions(&self, data: &Value) -> Result<Value> {
        let mut revisions = Values::new();
        for module in self
            .manifest
            .modules
            .iter()
            .filter(|m| self.selected.contains(&m.id))
        {
            let mut names = BTreeMap::new();
            for layer in data["layers"]
                .as_array()
                .context("Missing template layers")?
            {
                if let Some(id) = layer["id"].as_i64().filter(|id| module.layers.contains(id)) {
                    names.insert(
                        id,
                        format!(
                            "Resonant Kit - {}",
                            layer["name"].as_str().unwrap_or("Layer")
                        ),
                    );
                }
            }
            revisions.insert(
                module.id.clone(),
                json!({
                    "version": module.version, "layers": names, "properties": module.property_keys,
                    "assets": module.asset_paths
                }),
            );
        }
        Ok(json!(revisions))
    }

    pub fn select(&mut self, mut selected: BTreeSet<String>) -> Result<()> {
        self.ensure_writable()?;
        ensure!(
            selected
                .iter()
                .all(|id| self.manifest.modules.iter().any(|m| &m.id == id)),
            "Unknown selected module"
        );
        for &index in self.order.iter().rev() {
            let module = &self.manifest.modules[index];
            if module.required || selected.contains(&module.id) {
                selected.insert(module.id.clone());
                selected.extend(module.dependencies.iter().cloned());
            }
        }
        self.selected = selected;
        Ok(())
    }

    pub fn requiring(&self, id: &str) -> Vec<&Module> {
        self.manifest
            .modules
            .iter()
            .filter(|module| self.selected.contains(&module.id) && module.dependencies.contains(id))
            .collect()
    }

    pub fn removal(&self, id: &str) -> BTreeSet<String> {
        let mut removed = BTreeSet::from([id.to_owned()]);
        for &index in &self.order {
            let module = &self.manifest.modules[index];
            if self.selected.contains(&module.id) && !module.dependencies.is_disjoint(&removed) {
                removed.insert(module.id.clone());
            }
        }
        removed
    }

    pub fn without(&self, id: &str, confirmed: bool) -> BTreeSet<String> {
        if !confirmed || self.required(id) {
            return self.selected.clone();
        }
        let removed = self.removal(id);
        self.selected.difference(&removed).cloned().collect()
    }

    pub fn required(&self, id: &str) -> bool {
        let removal = self.removal(id);
        self.manifest
            .modules
            .iter()
            .any(|m| m.required && removal.contains(&m.id))
    }

    pub fn apply(&self, data: &mut Value) {
        if self.legacy {
            return;
        }
        let inactive: Vec<_> = self
            .manifest
            .modules
            .iter()
            .filter(|m| !self.selected.contains(&m.id))
            .collect();
        let had_quotes = data["quoteLibrary"] == 1 && layers_have_quote_marker(data);
        let layers = data["layers"].as_array_mut().unwrap();
        layers.retain(|layer| {
            !inactive.iter().any(|m| {
                layer["id"]
                    .as_i64()
                    .is_some_and(|id| m.layers.contains(&id))
            })
        });
        // Stable ordering for independent layers preserves the kit's render stack.
        let mut pending = std::mem::take(layers);
        let mut prerequisites = BTreeMap::<i64, BTreeSet<i64>>::new();
        let mut inherited = BTreeMap::<&str, BTreeSet<i64>>::new();
        for &index in &self.order {
            let module = &self.manifest.modules[index];
            let prior: BTreeSet<i64> = module
                .dependencies
                .iter()
                .flat_map(|id| inherited[id.as_str()].iter().copied())
                .collect();
            for id in &module.layers {
                prerequisites.insert(*id, prior.clone());
            }
            inherited.insert(&module.id, prior.union(&module.layers).copied().collect());
        }
        let mut emitted = BTreeSet::new();
        while !pending.is_empty() {
            let index = pending
                .iter()
                .position(|layer| {
                    prerequisites
                        .get(&layer["id"].as_i64().unwrap())
                        .is_none_or(|prior| prior.is_subset(&emitted))
                })
                .unwrap();
            let layer = pending.remove(index);
            emitted.insert(layer["id"].as_i64().unwrap());
            layers.push(layer);
        }
        if had_quotes && !layers_have_quote_marker(data) {
            data.as_object_mut().unwrap().remove("quoteLibrary");
        }
        let properties = data["properties"].as_object_mut().unwrap();
        properties.retain(|key, _| !inactive.iter().any(|m| m.property_keys.contains(key)));
    }

    pub fn defaults(&self, values: &mut Values) {
        for &index in &self.order {
            let module = &self.manifest.modules[index];
            if !self.legacy && self.selected.contains(&module.id) {
                values.extend(module.defaults.clone());
            }
        }
    }

    pub fn save(&self, folder: &Path) -> Result<()> {
        self.ensure_writable()?;
        if !self.legacy {
            let mut document = self.document.clone();
            document["selected"] = json!(self.selected);
            write_json(&folder.join(FILE), &document)?;
        }
        Ok(())
    }

    pub fn prune(
        &self,
        folder: &Path,
        assets: &[Value],
        scene: &Value,
        metadata: &Value,
    ) -> Result<()> {
        let mut candidates = BTreeSet::new();
        let mut protected = self.manifest.preserve_assets.clone();
        for module in &self.manifest.modules {
            if self.selected.contains(&module.id) {
                protected.extend(module.dynamic_assets.iter().cloned());
            } else {
                candidates.extend(module.asset_paths.iter().map(String::as_str));
            }
        }
        if candidates.is_empty() {
            return Ok(());
        }
        // Active and unowned assets are roots. Follow literal paths and the
        // engine's extensionless shader, material, texture and font names.
        let mut sources = vec![
            scene.to_string().to_lowercase(),
            metadata.to_string().to_lowercase(),
        ];
        for name in assets.iter().filter_map(Value::as_str) {
            if !candidates.contains(name) || crate::workshop::credits::notice(name) {
                protected.insert(name.to_owned());
            }
        }
        let mut queue: Vec<_> = protected.iter().cloned().collect();
        loop {
            for name in queue.drain(..) {
                let path = resolve_asset(folder, &name)?;
                // Binary assets have no traversable JSON or script references.
                if let Ok(content) = String::from_utf8(fs::read(path)?) {
                    sources.push(content.replace('\\', "/").to_lowercase());
                }
            }
            for &name in &candidates {
                if protected.contains(name) {
                    continue;
                }
                if mentioned(name, &sources) {
                    protected.insert(name.to_owned());
                    queue.push(name.to_owned());
                }
            }
            if queue.is_empty() {
                break;
            }
            sources.clear();
        }
        for name in candidates {
            if !protected.contains(name) {
                fs::remove_file(resolve_asset(folder, name)?)?;
            }
        }
        Ok(())
    }
}

pub(super) fn mentioned(name: &str, sources: &[String]) -> bool {
    let lower = name.to_ascii_lowercase();
    let stem = lower.rsplit_once('.').map_or(lower.as_str(), |(stem, _)| stem);
    let short = stem.split_once('/').map_or(stem, |(_, short)| short);
    let basename = short.rsplit('/').next().unwrap();
    sources.iter().any(|source| {
        source.contains(short) || (basename != "effect" && source.contains(basename))
    })
}

fn layers_have_quote_marker(data: &Value) -> bool {
    data["layers"].as_array().unwrap().iter().any(|layer| {
        layer["text"]["script"]
            .as_str()
            .is_some_and(|script| script.contains(crate::quotes::MARKER))
    })
}

pub(super) struct LayerIds {
    pub references: BTreeMap<i64, i64>,
    pub allocation: BTreeMap<i64, Vec<i64>>,
}

impl LayerIds {
    pub fn allocate(layers: &[Value], mut next: i64) -> Result<Self> {
        let mut references = BTreeMap::new();
        let mut allocation = BTreeMap::new();
        for layer in layers {
            let layer_id = layer["id"].as_i64().context("Missing layer ID")?;
            let mut ids = Vec::new();
            let mut template = layer.clone();
            let mut overflow = false;
            traverse(&mut template, &mut |object| {
                if let Some(old) = object.get("id").and_then(Value::as_i64) {
                    if let Some(id) = next.checked_add(1) {
                        next = id;
                        // Nested IDs can repeat a layer ID in instance overrides.
                        // A scene reference to that ID resolves to the layer.
                        references.entry(old).or_insert(id);
                        ids.push(id);
                    } else {
                        overflow = true;
                    }
                }
            });
            ensure!(!overflow, "Scene ID range exhausted");
            references.insert(layer_id, ids[0]);
            allocation.insert(layer_id, ids);
        }
        Ok(Self {
            references,
            allocation,
        })
    }
}

fn visit_references(object: &mut Values, mut visit: impl FnMut(&mut Value)) {
    for key in ["parent", "target", "dependencies"] {
        let Some(reference) = object.get_mut(key) else {
            continue;
        };
        if let Some(references) = reference.as_array_mut() {
            references.iter_mut().for_each(&mut visit);
        } else {
            visit(reference);
        }
    }
}

pub(super) fn remap_references(object: &mut Values, ids: &BTreeMap<i64, i64>) {
    visit_references(object, |value| {
        if let Some(id) = value.as_i64().and_then(|id| ids.get(&id)) {
            *value = json!(id);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundled() -> Result<Kit> {
        Kit::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1"))
    }

    #[test]
    fn legacy_adapter_does_not_write_or_change_full_kit() -> Result<()> {
        let kit = bundled()?;
        let temp = tempfile::tempdir()?;
        for file in ["settings.json", "control-look.json"] {
            fs::copy(kit.root.join(file), temp.path().join(file))?;
        }
        let path = temp.path().join("settings.json");
        let before = fs::read(&path)?;
        let legacy = Kit::load(temp.path().into())?;
        assert_eq!(kit.specs(), legacy.specs());
        assert_eq!(kit.look, legacy.look);
        assert_eq!(kit.data, legacy.data);
        assert_eq!(
            legacy.composition.selected,
            BTreeSet::from(["legacy-kit".into()])
        );
        assert_eq!(fs::read(path)?, before);
        assert!(!temp.path().join(FILE).exists());
        Ok(())
    }

    #[test]
    fn dependencies_explain_removal_and_cancel_keeps_both_selected() -> Result<()> {
        let mut kit = bundled()?;
        kit.composition.select(BTreeSet::new())?;
        kit.composition
            .select(BTreeSet::from(["visualizer".into()]))?;
        assert!(kit.composition.selected.contains("audio-analysis"));
        assert_eq!(
            kit.composition.requiring("audio-analysis")[0].id,
            "visualizer"
        );
        assert_eq!(
            kit.composition.removal("audio-analysis"),
            BTreeSet::from(["audio-analysis".into(), "visualizer".into()])
        );
        assert_eq!(
            kit.composition.without("audio-analysis", false),
            kit.composition.selected
        );
        let removed = kit.composition.without("audio-analysis", true);
        kit.composition.select(removed)?;
        assert!(!kit.composition.selected.contains("audio-analysis"));
        assert!(!kit.composition.selected.contains("visualizer"));
        Ok(())
    }

    #[test]
    fn composition_orders_dependencies_and_remaps_references() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let settings = json!({
            "layers": [{"id":30,"name":"child","parent":10,"extension":{"futureId":10}}, {"id":10,"name":"parent"}],
            "assets": [], "properties":{"parent_enabled":{"type":"bool","value":true}}, "baseCanvas":{"width":128,"height":128}
        });
        let file = temp.path().join(FILE);
        let module = |id: &str, layer: i64, deps: &[&str], keys: &[&str]| {
            json!({
                "id":id,"name":id,"version":1,"minimumReaderVersion":1,"dependencies":deps,
                "layers":[layer],"propertyKeys":keys,"assetPaths":[],"defaults":{}
            })
        };
        let mut wrapper = json!({"version":1,"modules":[
            module("child",30,&["parent"],&[]),
            module("parent",10,&[],&["parent_enabled"])
        ]});
        write_json(&file, &wrapper)?;
        write_json(&temp.path().join("settings.json"), &settings)?;
        write_json(&temp.path().join("control-look.json"), &json!({}))?;
        fs::create_dir(temp.path().join("assets"))?;
        let source = Kit::load(temp.path().into())?;
        let mut outcomes = Vec::new();
        for click_order in [["parent", "child"], ["child", "parent"]] {
            let mut full = source.clone();
            full.composition.select(BTreeSet::new())?;
            for id in click_order {
                let mut selected = full.composition.selected.clone();
                selected.insert(id.into());
                full.composition.select(selected)?;
            }
            let mut kit = full.clone();
            full.composition.apply(&mut kit.data);
            let dir = tempfile::tempdir()?;
            fs::create_dir(dir.path().join("materials"))?;
            let metadata = new_scene(dir.path(), "Fixture", 128, 128, "preview.jpg", false)?;
            install_generated(&metadata, &full, &kit, false)?;
            outcomes.push(read_json(&dir.path().join("scene.json"))?);
        }
        assert_eq!(outcomes[0], outcomes[1]);
        let scene = &outcomes[0];
        assert_eq!(scene["objects"][0]["id"], 1);
        assert_eq!(scene["objects"][1]["name"], "Resonant Kit - parent");
        assert_eq!(scene["objects"][2]["parent"], scene["objects"][1]["id"]);
        assert_eq!(scene["objects"][2]["extension"]["futureId"], 10);

        wrapper["modules"][1]["dependencies"] = json!(["child"]);
        write_json(&file, &wrapper)?;
        let error = Composition::load(temp.path(), &settings)
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("cycle") && error.contains("child") && error.contains("parent"));
        wrapper["modules"][1]["dependencies"] = json!([]);
        wrapper["modules"][0]["propertyKeys"] = json!(["parent_enabled"]);
        write_json(&file, &wrapper)?;
        let error = Composition::load(temp.path(), &settings)
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("conflicting") && error.contains("parent_enabled"));
        Ok(())
    }

    #[test]
    fn staged_pruning_retains_shared_shader_dynamic_assets_and_credits() -> Result<()> {
        let kit = bundled()?;
        let temp = tempfile::tempdir()?;
        let source_path = temp.path().join("disposable-kit");
        fs::create_dir(&source_path)?;
        kit.copy_to(&source_path)?;
        let mut source = Kit::load(source_path.clone())?;
        let mut manifest = source.composition.document.clone();
        let visualizer = manifest["modules"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|m| m["id"] == "visualizer")
            .unwrap();
        visualizer["dynamicAssets"] = json!(["shaders/resonant_kit/weather_particle.frag"]);
        write_json(&source_path.join(FILE), &manifest)?;
        source = Kit::load(source_path.clone())?;
        let selection = source.composition.without("weather", true);
        source.composition.select(selection.clone())?;
        source.composition.save(&source_path)?;
        assert_eq!(
            Kit::load(source_path.clone())?.composition.selected,
            selection
        );
        let weather = "particles/resonant_kit/presets/fog1_wind.json";
        let shared = "shaders/resonant_kit/weather_particle.frag";
        let source_bytes = fs::read(source_path.join("assets").join(weather))?;
        let stage = tempfile::tempdir()?;
        fs::create_dir(stage.path().join("materials"))?;
        let metadata = new_scene(stage.path(), "Fixture", 128, 128, "preview.jpg", true)?;
        let mut composed = source.clone();
        source.composition.apply(&mut composed.data);
        install_generated(&metadata, &source, &composed, true)?;
        assert!(stage.path().join(weather).is_file());
        assert!(!properties(&read_json(&metadata)?)?.contains_key("resonant_rain_enabled"));
        let scene = read_json(&stage.path().join("scene.json"))?;
        assert!(
            !scene["objects"]
                .as_array()
                .unwrap()
                .iter()
                .any(|layer| layer["name"] == "Resonant Kit - Atmosphere controller")
        );
        fs::write(stage.path().join("unrelated.txt"), "keep")?;
        prune_generated(&metadata, &source)?;
        assert!(!stage.path().join(weather).exists());
        assert!(stage.path().join(shared).is_file());
        assert!(stage.path().join("QUOTE-CREDITS.txt").is_file());
        assert!(stage.path().join("unrelated.txt").is_file());
        assert_eq!(
            fs::read(source_path.join("assets").join(weather))?,
            source_bytes
        );
        Ok(())
    }
}
