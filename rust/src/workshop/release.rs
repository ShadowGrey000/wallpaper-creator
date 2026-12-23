//! Only the final listing fields go into project.json. The baseline, template,
//! editable notes and attribution records stay in Creator's local notes folder.
use super::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub fn local_file(app: &Path, path: &Path, id: Option<u64>, suffix: &str) -> PathBuf {
    let key = id
        .map(|id| id.to_string())
        .unwrap_or_else(|| format!("{:x}", Sha256::digest(path.as_os_str().as_encoded_bytes())));
    app.join("workshop-notes").join(format!("{key}{suffix}"))
}

pub fn save_local(path: &Path, data: &impl Serialize) -> Result<()> {
    fs::create_dir_all(path.parent().context("Missing drafts folder")?)?;
    write_json(path, &serde_json::to_value(data)?)
}

fn clean(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn public_label(text: &str) -> Option<String> {
    let text = clean(text);
    (!text.is_empty()
        && text.chars().count() <= 100
        && !privacy::sensitive(&text)
        && !text.contains(['\\', '_', '{', '}'])
        && !text.starts_with('/')
        && !text.contains("://")
        && !text.starts_with("Resonant Kit - ")
        && !text.chars().all(|c| c.is_ascii_digit()))
    .then_some(text)
}

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    controls: BTreeMap<String, Control>,
    layers: Option<BTreeSet<String>>,
    language: String,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Control {
    label: String,
    enabled: Option<bool>,
    fingerprint: String,
}

impl Snapshot {
    pub fn from_file(path: &Path) -> Result<Self> {
        let data = read_json(path)?;
        ensure!(
            data["general"]["properties"].is_object(),
            "Choose a released project.json."
        );
        let scene = project::scene_file(path, &data)?;
        let mut snapshot = Self::from_metadata(&data);
        if scene.try_exists()? {
            let scene = read_json(&scene)?;
            snapshot.layers = scene["objects"].as_array().map(|layers| {
                layers
                    .iter()
                    .filter_map(|layer| public_label(layer["name"].as_str()?))
                    .collect()
            });
        }
        Ok(snapshot)
    }

    fn from_metadata(data: &Value) -> Self {
        let mut result = Self::default();
        let mut languages = BTreeSet::new();
        let props = data["general"]["properties"].as_object();
        let music = data["wallpaperCreatorModules"]
            .as_array()
            .is_none_or(|modules| modules.iter().any(|m| m == "music"));
        for (raw, spec) in props.into_iter().flatten() {
            if !project::clocks::shareable_key(raw) {
                continue;
            }
            let key = raw.strip_prefix("resonant_").unwrap_or(raw);
            if (key == "music" || key.starts_with("music_")) && !music {
                continue;
            }
            let value = &spec["value"];
            if key.ends_with("language") {
                let label = spec["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|option| option["value"] == *value)
                    .and_then(|option| option["label"].as_str())
                    .or_else(|| value.as_str());
                if let Some(name) = label.and_then(public_label) {
                    languages.insert(name);
                }
            }
            if matches!(spec["type"].as_str(), Some("group" | "groupend")) {
                continue;
            }
            let Some(label) = spec["text"]
                .as_str()
                .or_else(|| spec["label"].as_str())
                .and_then(public_label)
            else {
                continue;
            };
            let mut semantic = json!([
                value,
                spec["type"],
                spec["min"],
                spec["max"],
                spec["options"]
            ]);
            if let Some(text) = value.as_str() {
                semantic[0] = json!(clean(text));
            }
            let fingerprint = format!(
                "{:x}",
                Sha256::digest(serde_json::to_vec(&semantic).unwrap())
            );
            result.controls.insert(
                key.to_owned(),
                Control {
                    label,
                    enabled: value.as_bool(),
                    fingerprint,
                },
            );
        }
        result.language = data["language"]
            .as_str()
            .and_then(public_label)
            .unwrap_or_else(|| {
                if languages.is_empty() {
                    "Default".into()
                } else {
                    languages.into_iter().collect::<Vec<_>>().join(", ")
                }
            });
        result
    }

    fn features(&self) -> String {
        self.controls
            .iter()
            .filter(|(key, c)| {
                c.enabled == Some(true)
                    && (!key.contains('_')
                        || key.ends_with("_enabled")
                        || key.starts_with("show_")
                        || key.starts_with("dynamic_")
                        || matches!(
                            key.as_str(),
                            "music_panel"
                                | "music_bass"
                                | "music_particles"
                                | "music_replace_quotes"
                                | "music"
                                | "grain"
                                | "mouse_parallax"
                                | "reduced_motion"
                                | "cursor_click_pulse"
                                | "quote_auto"
                        ))
            })
            .map(|(_, c)| c.label.as_str())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn changes(&self, before: &Self) -> String {
        let mut lines = BTreeSet::new();
        for key in before
            .controls
            .keys()
            .chain(self.controls.keys())
            .collect::<BTreeSet<_>>()
        {
            let old = before.controls.get(key);
            let new = self.controls.get(key);
            if old == new {
                continue;
            }
            let a = old.map(|item| json!(item));
            let b = new.map(|item| json!(item));
            let mut diff = Vec::new();
            project::modules::compare_values(String::new(), a.as_ref(), b.as_ref(), &mut diff);
            let Some(label) = new.or(old).and_then(|control| public_label(&control.label)) else {
                continue;
            };
            let text = match (old, new) {
                (None, _) => format!("Added {label}"),
                (_, None) => format!("Removed {label}"),
                (Some(_), Some(b))
                    if diff.iter().any(|d| d.path.ends_with(" / enabled"))
                        && b.enabled.is_some() =>
                {
                    if b.enabled == Some(true) {
                        format!("Added {label}")
                    } else {
                        format!("Removed {label}")
                    }
                }
                (Some(_), Some(_)) if diff.iter().any(|d| d.path.ends_with(" / label")) => {
                    format!("Fixed the label for {label}")
                }
                _ => format!("Updated {label}"),
            };
            lines.insert(text);
        }
        // Compare layers only when both releases include scene files.
        if let (Some(new), Some(old)) = (&self.layers, &before.layers) {
            for (action, layers) in [
                ("Added", new.difference(old)),
                ("Removed", old.difference(new)),
            ] {
                for name in layers.filter_map(|name| public_label(name)) {
                    if !lines
                        .iter()
                        .any(|l| l.to_lowercase().contains(&name.to_lowercase()))
                    {
                        lines.insert(format!("{action} {name}"));
                    }
                }
            }
        }
        lines
            .into_iter()
            .map(|line| format!("• {line}"))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub template: String,
    pub baseline: Option<Snapshot>,
    pub credits: credits::Records,
    #[serde(flatten)]
    extra: project::Values,
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            template: "{title} · {resolution}\n{language}\n{features}\n\n{credits}".into(),
            baseline: None,
            credits: Default::default(),
            extra: Default::default(),
        }
    }
}

pub struct Preparation {
    path: PathBuf,
    previous: Option<Value>,
    saved: Saved,
    pub local: Saved,
    pub credits: credits::Credits,
    pub current: Snapshot,
    resolution: String,
}

pub struct Rendered {
    pub text: String,
    pub unknown: BTreeSet<String>,
    pub redacted: bool,
}

impl Preparation {
    pub fn open(project: &BuiltProject, draft: &Draft, app: &Path) -> Result<Self> {
        let path = local_file(app, draft.path(), draft.id(), "-release.json");
        let previous = path.try_exists()?.then(|| read_json(&path)).transpose()?;
        let mut saved: Saved = previous
            .clone()
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default();
        let mut credits =
            credits::Credits::project(draft.path().parent().context("Missing folder")?)?;
        credits.apply(&saved.credits);
        saved.credits = credits.entries.clone();
        Ok(Self {
            path,
            previous,
            local: saved.clone(),
            saved,
            credits,
            current: Snapshot::from_file(draft.path())?,
            resolution: format!("{} × {}", project.width, project.height),
        })
    }

    pub fn dirty(&self) -> bool {
        self.saved != self.local || self.credits.entries != self.saved.credits
    }

    pub fn save(&mut self) -> Result<()> {
        ensure!(
            self.path
                .try_exists()?
                .then(|| read_json(&self.path))
                .transpose()?
                == self.previous,
            "The local draft changed. Reopen before saving."
        );
        self.local.credits = self.credits.entries.clone();
        save_local(&self.path, &self.local)?;
        self.previous = Some(serde_json::to_value(&self.local)?);
        self.saved = self.local.clone();
        Ok(())
    }

    pub fn render(&self, title: &str) -> Rendered {
        let mut text = String::new();
        let mut redacted = false;
        let mut unknown = BTreeSet::new();
        let mut rest = self.local.template.as_str();
        while let Some((prefix, tail)) = rest.split_once('{') {
            text.push_str(prefix);
            let Some((key, after)) = tail.split_once('}') else {
                unknown.insert("Unclosed token".into());
                text.push('{');
                rest = tail;
                break;
            };
            match key {
                "title" => text.push_str(title),
                "resolution" => text.push_str(&self.resolution),
                "language" => text.push_str(&self.current.language),
                "features" | "enabled_features" => text.push_str(&self.current.features()),
                "credits" => {
                    let preview = self.credits.preview();
                    redacted |= preview != self.credits.render();
                    text.push_str(preview.trim_end());
                }
                _ => {
                    let token = format!("{{{key}}}");
                    unknown.insert(privacy::masked(&token).into());
                    text.push_str(&token);
                }
            }
            rest = after;
        }
        text.push_str(rest);
        redacted |= privacy::sensitive(&text);
        Rendered {
            text,
            unknown,
            redacted,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disabled_music_kit_and_metadata_only_release() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let folder = root.join("scene");
        fs::create_dir_all(folder.join("materials"))?;
        let mut source = project::Kit::load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1"),
        )?;
        source
            .composition
            .select(source.composition.without("music", true))?;
        let mut kit = source.clone();
        source.composition.apply(&mut kit.data);
        let path = project::new_scene(&folder, "Sky", 1920, 1080, "preview.jpg", false)?;
        project::install_generated(&path, &source, &kit, false)?;
        let project = BuiltProject::open(path.clone(), &kit)?;
        assert!(!project.specs(&kit)?.contains_key("resonant_music_panel"));
        let mut draft = Draft::open(&project, root)?;
        let mut prep = Preparation::open(&project, &draft, root)?;
        prep.local.template = "{title} {resolution} {features}".into();
        let description = prep.render("Sky");
        assert!(!description.text.to_lowercase().contains("music"));
        assert!(!description.text.contains("Now Playing"));
        let backup = root.join("project.json");
        fs::write(&backup, serde_json::to_vec(&read_json(&path)?)?)?;
        let snapshot = Snapshot::from_file(&backup)?;
        assert!(prep.current.changes(&snapshot).is_empty());
        let mut data = read_json(&path)?;
        data["general"]["properties"]["resonant_show_clock"]["text"] = json!("Digital clock");
        data["general"]["properties"]["resonant_rain_enabled"]["value"] = json!(true);
        write_json(&path, &data)?;
        let notes = Snapshot::from_file(&path)?.changes(&snapshot);
        assert_eq!(notes.lines().count(), 2);
        assert_eq!(notes.matches("Digital clock").count(), 1);
        assert_eq!(notes.matches("Rain").count(), 1);
        draft.details.notes = notes.clone();
        assert!(draft.save().is_err());
        let mut fresh = Draft::open(&project, root)?;
        assert!(fresh.id().is_none());
        fresh.details.notes = notes.clone();
        assert!(fresh.save()?.is_none());
        assert_eq!(Draft::open(&project, root)?.details.notes, notes);
        assert!(read_json(&path)? == data);
        Ok(())
    }
}
