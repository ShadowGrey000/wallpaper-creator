//! Optional layers added to a finished wallpaper: more videos, synced lyrics
//! and picture depth. Their names start with `Creator - `, which feature
//! updates leave alone, so they survive changes to the kit.
use super::*;

pub mod depth;
pub mod lyrics;
pub mod videos;

/// A project being changed. Nothing is saved before `save`.
struct Draft {
    path: PathBuf,
    folder: PathBuf,
    scene_path: PathBuf,
    metadata: Value,
    scene: Value,
    original_scene: Value,
}

impl Draft {
    fn open(path: &Path) -> Result<Self> {
        let metadata = read_json(path)?;
        let scene_path = scene_file(path, &metadata)?;
        let scene = read_json(&scene_path)?;
        scene["objects"].as_array().context("Missing scene layers.")?;
        Ok(Self {
            path: path.to_owned(),
            folder: path.parent().context("Invalid project folder.")?.to_owned(),
            scene_path,
            metadata,
            original_scene: scene.clone(),
            scene,
        })
    }

    fn layers(&mut self) -> &mut Vec<Value> {
        self.scene["objects"].as_array_mut().expect("Checked when opening")
    }

    fn next_id(&self) -> i64 {
        scene_ids(&self.scene).last().copied().unwrap_or(0) + 1
    }

    fn main_video(&self) -> Result<usize> {
        self.scene["objects"]
            .as_array()
            .into_iter()
            .flatten()
            .position(|layer| layer["image"] == "models/wallpaper_video.json")
            .context("This wallpaper has no main video layer.")
    }

    fn remove_layers(&mut self, prefix: &str) {
        self.layers()
            .retain(|layer| !layer["name"].as_str().is_some_and(|name| name.starts_with(prefix)));
    }

    /// Replaces all settings whose key starts with `prefix`.
    fn set_properties(&mut self, prefix: &str, specs: Vec<(String, Value)>) -> Result<()> {
        let properties = self
            .metadata
            .pointer_mut("/general/properties")
            .and_then(Value::as_object_mut)
            .context("This scene has no editable properties.")?;
        properties.retain(|key, _| !key.starts_with(prefix));
        let last = |field: &str| {
            properties
                .values()
                .filter_map(|spec| spec[field].as_i64())
                .max()
                .unwrap_or(0)
        };
        let (order, index) = (last("order"), last("index"));
        for (at, (key, mut spec)) in (1..).zip(specs) {
            spec["order"] = json!(order + at);
            spec["index"] = json!(index + at);
            properties.insert(key, spec);
        }
        Ok(())
    }

    fn save(self) -> Result<()> {
        write_json(&self.scene_path, &self.scene)?;
        if let Err(error) = write_json(&self.path, &self.metadata) {
            write_json(&self.scene_path, &self.original_scene)
                .context("Project save failed and the scene could not be restored.")?;
            return Err(error);
        }
        Ok(())
    }
}

fn property(metadata: &Value, key: &str) -> Value {
    metadata["general"]["properties"][key]["value"].clone()
}
