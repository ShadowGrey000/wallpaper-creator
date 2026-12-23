use super::*;

fn module<'a>(kit: &'a Kit, id: &str) -> Result<&'a Module> {
    kit.composition
        .manifest
        .modules
        .iter()
        .find(|module| module.id == id)
        .with_context(|| format!("Missing module {id}"))
}

fn templates(kit: &Kit) -> impl Iterator<Item = (i64, &Value)> {
    kit.data["layers"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|layer| Some((layer["id"].as_i64()?, layer)))
}

fn keep_fields(new: &mut Value, old: &Value) {
    match (new, old) {
        (Value::Object(new), Value::Object(old)) => {
            for (key, value) in old {
                if let Some(current) = new.get_mut(key) {
                    keep_fields(current, value);
                } else {
                    new.insert(key.clone(), value.clone());
                }
            }
        }
        (Value::Array(new), Value::Array(old)) => {
            for (current, prior) in new.iter_mut().zip(old) {
                if current["file"] == prior["file"] {
                    keep_fields(current, prior);
                }
            }
        }
        _ => {}
    }
}

pub struct ModuleUpgrade {
    _work: tempfile::TempDir,
    stage: PathBuf,
    path: PathBuf,
    scene_path: PathBuf,
    original_meta: Value,
    original_scene: Value,
    inventory: Vec<(PathBuf, Option<FileStamp>, FileStamp)>,
    pub summary: Vec<String>,
}

impl ModuleUpgrade {
    pub fn prepare(
        project: &BuiltProject,
        prior: &Kit,
        package: &ModulePackage,
        id: &str,
    ) -> Result<Self> {
        prior.composition.ensure_writable()?;
        let source = &package.kit;
        source.composition.ensure_writable()?;
        ensure!(
            package.requested.contains(id),
            "Choose a module explicitly included in the package"
        );
        let base = module(prior, id)?;
        let incoming = module(source, id)?;
        let path = project.path.clone();
        let root = path.parent().context("Missing project root")?;
        let parent = root.parent().context("Missing project parent")?;
        updater::check_target(
            parent,
            Path::new(root.file_name().context("Missing project folder")?),
        )?;
        updater::check_target(root, Path::new("project.json"))?;
        let original_meta = read_json(&path)?;
        let scene_path = scene_file(&path, &original_meta)?;
        let scene_name = scene_path.file_name().unwrap();
        updater::check_target(root, Path::new(scene_name))?;
        let original_scene = read_json(&scene_path)?;
        ensure!(
            original_meta["wallpaperCreatorModules"]
                .as_array()
                .is_some_and(|ids| ids.iter().any(|entry| entry == id)),
            "This project has no installed module {id}"
        );
        let record = &original_meta["wallpaperCreatorModuleRevisions"][id];
        let installed = record["version"]
            .as_u64()
            .unwrap_or(u64::from(base.version));
        ensure!(
            u64::from(incoming.version) > installed,
            "Incoming {id} v{} must be newer than installed v{installed}",
            incoming.version
        );
        let old_keys = record
            .get("properties")
            .map(|value| serde_json::from_value(value.clone()))
            .transpose()?
            .unwrap_or_else(|| base.property_keys.clone());
        let old_assets: BTreeSet<String> = record
            .get("assets")
            .map(|value| serde_json::from_value(value.clone()))
            .transpose()?
            .unwrap_or_else(|| base.asset_paths.clone());
        let old_names: BTreeMap<i64, String> = if let Some(names) = record.get("layers") {
            serde_json::from_value(names.clone())?
        } else {
            templates(prior)
                .filter(|(id, _)| base.layers.contains(id))
                .map(|(id, layer)| Ok((id, layer_name(layer)?)))
                .collect::<Result<_>>()?
        };
        let mut dependencies = source.composition.clone();
        dependencies.select(BTreeSet::from([id.to_owned()]))?;
        for dep in dependencies
            .manifest
            .modules
            .iter()
            .filter(|module| module.id != id && dependencies.selected.contains(&module.id))
        {
            let active = original_meta["wallpaperCreatorModules"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| entry == &dep.id);
            let revision = original_meta["wallpaperCreatorModuleRevisions"][&dep.id]["version"]
                .as_u64()
                .or_else(|| {
                    module(prior, &dep.id)
                        .ok()
                        .map(|module| u64::from(module.version))
                });
            ensure!(
                active && revision == Some(u64::from(dep.version)),
                "Install the required {} v{} before upgrading {id}",
                dep.name,
                dep.version
            );
        }
        ensure!(
            source.data["baseCanvas"] == prior.data["baseCanvas"],
            "Module canvas differs from the installed kit"
        );

        let work = tempfile::Builder::new()
            .prefix(".creator-module-")
            .tempdir_in(parent)?;
        let stage = work.path().join("project");
        fs::create_dir(&stage)?;
        let staged_meta = stage.join("project.json");
        let staged_scene = stage.join(scene_name);
        let mut scene = original_scene.clone();
        let mut max_id = 0;
        traverse(&mut scene, &mut |object| {
            max_id = max_id.max(object.get("id").and_then(Value::as_i64).unwrap_or_default())
        });
        scene["objects"] = json!([{"id":max_id,"name":"ID reservation"}]);
        let mut scratch_meta = original_meta.clone();
        scratch_meta["general"]["properties"] = json!({});
        write_json(&staged_meta, &scratch_meta)?;
        write_json(&staged_scene, &scene)?;
        if root.join(AUDIO_FILE).is_file() {
            fs::create_dir_all(stage.join(AUDIO_FILE).parent().unwrap())?;
            fs::File::create(stage.join(AUDIO_FILE))?;
        }
        let mut scratch = source.clone();
        dependencies.apply(&mut scratch.data);
        install_generated(&staged_meta, source, &scratch, false)?;
        let fresh_scene = read_json(&staged_scene)?;
        let fresh_meta = read_json(&staged_meta)?;
        dependencies.prune(
            &stage,
            source.data["assets"].as_array().unwrap(),
            &fresh_scene,
            &fresh_meta,
        )?;
        let generated = fresh_scene["objects"].as_array().unwrap();
        let find_layer = |name: &str| -> Result<Option<usize>> {
            let layers = original_scene["objects"]
                .as_array()
                .context("Missing project layer list")?;
            find_named(layers, name)
        };
        let mut mapping = BTreeMap::new();
        let layers = scene["objects"].as_array_mut().unwrap();
        *layers = original_scene["objects"].as_array().unwrap().clone();
        let mut replacements = Vec::new();
        let mut names = BTreeMap::new();
        let mut removed = BTreeSet::new();
        for (template_id, name) in &old_names {
            if !incoming.layers.contains(template_id)
                && let Some(index) = find_layer(name)? {
                    removed.insert(index);
                }
        }
        for (template_id, template) in templates(source) {
            let name = layer_name(template)?;
            if !incoming.layers.contains(&template_id) {
                if let Some(fresh) = find_named(generated, &name)?
                    && let Some(existing) = find_layer(&name)?
                {
                    let mut dependency = generated[fresh].clone();
                    updater::preserve_ids(&mut dependency, &layers[existing], &mut mapping);
                }
                continue;
            }
            let Some(fresh) = find_named(generated, &name)? else {
                ensure!(
                    template["sound"][0] == AUDIO_FILE,
                    "Missing generated layer {name}"
                );
                continue;
            };
            let mut fresh = generated[fresh].clone();
            let index = old_names
                .get(&template_id)
                .map(|name| find_layer(name))
                .transpose()?
                .flatten();
            if let Some(index) = index {
                updater::preserve_ids(&mut fresh, &layers[index], &mut mapping);
                keep_fields(&mut fresh, &layers[index]);
            } else {
                ensure!(
                    find_layer(&name)?.is_none(),
                    "Unrelated project layer already named {name}"
                );
            }
            names.insert(template_id, name);
            replacements.push((index, fresh));
        }

        let mut metadata = original_meta.clone();
        let controls = metadata["general"]["properties"]
            .as_object_mut()
            .context("Missing project settings")?;
        let mut next_order = controls
            .values()
            .filter_map(|value| value["order"].as_i64())
            .max()
            .unwrap_or(0);
        let mut next_index = controls
            .values()
            .filter_map(|value| value["index"].as_i64())
            .max()
            .unwrap_or(-1);
        let mut summary = vec![format!(
            "{} · v{installed} → v{}",
            incoming.name, incoming.version
        )];
        let mut values = Values::new();
        for key in &incoming.property_keys {
            let Some(mut spec) = fresh_meta["general"]["properties"].get(key).cloned() else {
                continue;
            };
            if let Some(old) = controls.get(key) {
                ensure!(
                    old_keys.contains(key),
                    "Module property conflicts with existing property {key}"
                );
                for field in ["order", "index"] {
                    if let Some(value) = old.get(field) {
                        spec[field] = value.clone();
                    }
                }
                if let Some(value) = old.get("value") {
                    let compatible = old["type"] == spec["type"]
                        && (valid(&spec, value) || spec.get("value") == Some(value));
                    let migrated = u32::try_from(installed)
                        .ok()
                        .and_then(|version| incoming.migrations.get(&version))
                        .and_then(|table| table.get(key))
                        .and_then(|rules| rules.iter().find(|rule| &rule.from == value));
                    if let Some(rule) = migrated {
                        spec["value"] = rule.to.clone();
                        summary.push(format!("Migrate {key}: {} → {}", rule.from, rule.to));
                    } else {
                        ensure!(
                            compatible,
                            "Saved property {key} needs a supported migration"
                        );
                        spec["value"] = value.clone();
                    }
                }
                keep_fields(&mut spec, old);
            } else {
                ensure!(
                    !controls
                        .keys()
                        .any(|existing| existing.eq_ignore_ascii_case(key)),
                    "Conflicting property ID {key}"
                );
                next_order = next_order
                    .checked_add(1)
                    .context("Property order exhausted")?;
                next_index = next_index
                    .checked_add(1)
                    .context("Property index exhausted")?;
                spec["order"] = json!(next_order);
                spec["index"] = json!(next_index);
            }
            if let Some(value) = spec.get("value") {
                values.insert(key.clone(), value.clone());
            }
            controls.insert(key.clone(), spec);
            summary.push(format!("Setting {key}"));
        }
        // Keep obsolete settings and their stored values for future migrations.
        for (index, mut layer) in replacements {
            traverse(&mut layer, &mut |object| remap_references(object, &mapping));
            update_bindings(&mut layer, &values);
            if let Some(index) = index {
                summary.push(format!(
                    "Update layer {}",
                    layer["name"].as_str().unwrap_or_default()
                ));
                layers[index] = layer;
            } else {
                summary.push(format!(
                    "Add layer {}",
                    layer["name"].as_str().unwrap_or_default()
                ));
                layers.push(layer);
            }
        }
        let removed_ids: BTreeSet<_> = removed
            .iter()
            .map(|index| layers[*index]["id"].as_i64().unwrap())
            .collect();
        for index in removed.into_iter().rev() {
            let removed_layer = layers.remove(index);
            summary.push(format!(
                "Remove layer {}",
                removed_layer["name"].as_str().unwrap_or_default()
            ));
        }
        let mut dangling = false;
        for layer in layers.iter_mut() {
            traverse(layer, &mut |object| {
                visit_references(object, |reference| {
                    dangling |= reference
                        .as_i64()
                        .is_some_and(|id| removed_ids.contains(&id));
                })
            });
        }
        ensure!(!dangling, "Another layer depends on a removed layer");
        ensure!(
            layers
                .iter()
                .filter_map(|layer| layer["id"].as_i64())
                .collect::<BTreeSet<_>>()
                .len()
                == layers.len(),
            "Module upgrade would create conflicting layer IDs"
        );
        LayerIds::allocate(layers, 0)?;
        let mut revision = record.as_object().cloned().unwrap_or_default();
        revision.extend(json!({
            "version":incoming.version, "layers":names, "properties":old_keys.union(&incoming.property_keys).collect::<Vec<_>>(),
            "assets":old_assets.union(&incoming.asset_paths).collect::<Vec<_>>()
        }).as_object().unwrap().clone());
        metadata["wallpaperCreatorModuleRevisions"][id] = json!(revision);

        let mut inventory = Vec::new();
        for (name, _) in source.asset_files()? {
            if !package_path(&stage, name)?.is_file() {
                continue;
            }
            let bytes = bounded(&stage, name, MAX_FILE)?;
            let target = package_path(root, name)?;
            let previous = target
                .try_exists()?
                .then(|| bounded(root, name, MAX_FILE))
                .transpose()?;
            if previous.as_deref() == Some(&bytes) {
                continue;
            }
            let shared = prior.composition.manifest.preserve_assets.contains(name)
                || prior.composition.manifest.modules.iter().any(|other| {
                    other.id != id
                        && (other.asset_paths.contains(name) || other.dynamic_assets.contains(name))
                })
                || source.composition.manifest.preserve_assets.contains(name)
                || source.composition.manifest.modules.iter().any(|other| {
                    other.id != id
                        && (other.asset_paths.contains(name) || other.dynamic_assets.contains(name))
                });
            ensure!(
                previous.is_none()
                    || (!shared
                        && old_assets.contains(name)
                        && incoming.asset_paths.contains(name)),
                "Incoming asset conflicts with an unrelated or shared file: {name}"
            );
            summary.push(format!(
                "{} {name}",
                if previous.is_some() { "Replace" } else { "Add" }
            ));
            inventory.push((
                PathBuf::from(name),
                previous.map(|bytes| stamp(&bytes)),
                stamp(&bytes),
            ));
        }
        if crate::quotes::enabled(&scratch) {
            let name = "QUOTE-CREDITS.txt";
            let incoming_bytes = bounded(&stage, name, MAX_FILE)?;
            let dest = package_path(root, name)?;
            let previous = dest
                .try_exists()?
                .then(|| bounded(root, name, MAX_FILE))
                .transpose()?;
            ensure!(
                previous.is_none()
                    || id == "quotes"
                    || previous.as_deref() == Some(&incoming_bytes),
                "Incoming quote credits conflict with the installed library"
            );
            if previous.as_deref() != Some(&incoming_bytes) {
                inventory.push((
                    PathBuf::from(name),
                    previous.map(|bytes| stamp(&bytes)),
                    stamp(&incoming_bytes),
                ));
                summary.push(format!("Credits {name}"));
            }
        }
        write_json(&staged_meta, &metadata)?;
        write_json(&staged_scene, &scene)?;
        BuiltProject::open(staged_meta, source)?;
        Ok(Self {
            _work: work,
            stage,
            path,
            scene_path,
            original_meta,
            original_scene,
            inventory,
            summary,
        })
    }

    pub fn install(self) -> Result<Option<PathBuf>> {
        ensure!(
            read_json(&self.path)? == self.original_meta
                && read_json(&self.scene_path)? == self.original_scene,
            "The project changed after the dry run. Prepare the upgrade again."
        );
        // Reopen both staged documents before touching any live file.
        let metadata = read_json(&self.stage.join("project.json"))?;
        let scene_name = self.scene_path.file_name().unwrap();
        let scene = read_json(&self.stage.join(scene_name))?;
        properties(&metadata)?;
        LayerIds::allocate(
            scene["objects"]
                .as_array()
                .context("Missing staged layers")?,
            0,
        )?;
        let root = self.path.parent().unwrap();
        let mut files = Vec::new();
        for (rel, previous, expected) in self.inventory {
            let name = rel.to_str().context("Invalid asset path")?;
            ensure!(
                stamp(&bounded(&self.stage, name, MAX_FILE)?) == expected,
                "Staged asset failed validation: {name}"
            );
            let path = package_path(root, name)?;
            let current = path
                .try_exists()?
                .then(|| bounded(root, name, MAX_FILE))
                .transpose()?;
            ensure!(
                current.map(|bytes| stamp(&bytes)) == previous,
                "Asset changed after the dry run: {name}"
            );
            files.push(rel);
        }
        files.extend([PathBuf::from(scene_name), PathBuf::from("project.json")]);
        updater::commit(root, &self.stage, files)
    }
}

fn layer_name(layer: &Value) -> Result<String> {
    Ok(format!(
        "Resonant Kit - {}",
        layer["name"].as_str().context("Layer has no name")?
    ))
}

fn find_named(layers: &[Value], name: &str) -> Result<Option<usize>> {
    let mut matching = layers
        .iter()
        .enumerate()
        .filter(|(_, layer)| layer["name"] == name);
    let first = matching.next().map(|(index, _)| index);
    ensure!(matching.next().is_none(), "Ambiguous layer name {name}");
    Ok(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clock_upgrade_keeps_quotes_and_workshop_and_rejects_bad_stage() -> Result<()> {
        let kit =
            Kit::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1"))?;
        let temp = tempfile::tempdir()?;
        let project_root = temp.path().join("Scene");
        fs::create_dir(&project_root)?;
        fs::create_dir(project_root.join("materials"))?;
        let path = new_scene(&project_root, "Fixture", 1920, 1080, "preview.jpg", false)?;
        install_generated(&path, &kit, &kit, false)?;
        edit(
            &path,
            &kit,
            &Values::from_iter([
                ("resonant_title_text".into(), json!("My custom quotation")),
                ("resonant_clock_color".into(), json!("0.2 0.3 0.4")),
                ("resonant_clock_size".into(), json!(45)),
            ]),
        )?;
        let mut meta = read_json(&path)?;
        meta["workshopid"] = json!("12345678");
        meta["foreign"] = json!({"preserve":true});
        meta["general"]["properties"]["resonant_clock_color"]["extension"] = json!(true);
        write_json(&path, &meta)?;
        fs::write(project_root.join("unrelated.txt"), b"user asset")?;
        let original_scene = read_json(&project_root.join("scene.json"))?;
        let upgraded = temp.path().join("upgraded");
        fs::create_dir(&upgraded)?;
        kit.copy_to(&upgraded)?;
        let manifest_path = upgraded.join(FILE);
        let mut manifest = read_json(&manifest_path)?;
        let clock = manifest["modules"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|entry| entry["id"] == "clock-date")
            .unwrap();
        clock["version"] = json!(2);
        clock["migrations"] = json!({"1":{"resonant_clock_size":[{"from":45,"to":39}]}});
        write_json(&manifest_path, &manifest)?;
        let settings_path = upgraded.join("settings.json");
        let mut settings = read_json(&settings_path)?;
        settings["properties"]["resonant_clock_size"]["max"] = json!(40);
        let clock_id = *module(&kit, "clock-date")?.layers.iter().next().unwrap();
        settings["layers"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|layer| layer["id"] == clock_id)
            .unwrap()["upgradeMarker"] = json!(true);
        write_json(&settings_path, &settings)?;
        let package_path = temp.path().join("package");
        export_modules(
            &Kit::load(upgraded)?,
            BTreeSet::from(["clock-date".into()]),
            &package_path,
        )?;
        let package = ModulePackage::inspect(&package_path)?;
        let project = BuiltProject::open(path.clone(), &kit)?;
        let failed = ModuleUpgrade::prepare(&project, &kit, &package, "clock-date")?;
        fs::write(failed.stage.join("scene.json"), b"{invalid scene")?;
        assert!(failed.install().is_err());
        assert_eq!(read_json(&path)?, meta);
        assert_eq!(read_json(&project_root.join("scene.json"))?, original_scene);
        let mut late = ModuleUpgrade::prepare(&project, &kit, &package, "clock-date")?;
        let rel = PathBuf::from("late-failure-fixture.txt");
        fs::write(late.stage.join(&rel), b"temporary")?;
        late.inventory.extend(std::iter::repeat_n(
            (rel.clone(), None, stamp(b"temporary")),
            2,
        ));
        let error = late
            .install()
            .err()
            .context("Commit should reject duplicate targets")?;
        assert!(format!("{error:#}").contains("Duplicate target"));
        assert!(!project_root.join(rel).exists());
        assert_eq!(read_json(&path)?, meta);
        assert_eq!(read_json(&project_root.join("scene.json"))?, original_scene);
        let upgrade = ModuleUpgrade::prepare(&project, &kit, &package, "clock-date")?;
        let backup = upgrade.install()?.context("Expected backup")?;
        assert_eq!(read_json(&backup.join("project.json"))?, meta);
        let saved = read_json(&path)?;
        assert_eq!(saved["workshopid"], meta["workshopid"]);
        assert_eq!(
            saved["general"]["properties"]["resonant_clock_size"]["value"],
            39
        );
        assert_eq!(saved["foreign"], meta["foreign"]);
        assert_eq!(
            saved["general"]["properties"]["resonant_clock_color"],
            meta["general"]["properties"]["resonant_clock_color"]
        );
        assert_eq!(
            saved["general"]["properties"]["resonant_title_text"],
            meta["general"]["properties"]["resonant_title_text"]
        );
        assert_eq!(
            saved["wallpaperCreatorModuleRevisions"]["clock-date"]["version"],
            2
        );
        let scene = read_json(&project_root.join("scene.json"))?;
        let old_layers = original_scene["objects"].as_array().unwrap();
        let layers = scene["objects"].as_array().unwrap();
        assert!(layers.iter().any(|layer| layer["upgradeMarker"] == true));
        let quote = module(&kit, "quotes")?;
        let names = templates(&kit)
            .filter(|(id, _)| quote.layers.contains(id))
            .map(|(_, template)| layer_name(template))
            .collect::<Result<Vec<_>>>()?;
        for name in names {
            assert_eq!(
                layers[find_named(layers, &name)?.unwrap()],
                old_layers[find_named(old_layers, &name)?.unwrap()]
            );
        }
        assert_eq!(fs::read(project_root.join("unrelated.txt"))?, b"user asset");
        assert!(ModuleUpgrade::prepare(&project, &kit, &package, "clock-date").is_err());
        Ok(())
    }
}
