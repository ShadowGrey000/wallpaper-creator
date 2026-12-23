use super::{basename, copy_tree, publish, read_json, write_json};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub mod relink;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    pub roots: BTreeSet<PathBuf>,
    favorites: BTreeSet<PathBuf>,
    opened: BTreeMap<PathBuf, u64>,
    pub collections: BTreeMap<String, BTreeSet<PathBuf>>,
}

impl Library {
    pub fn load(path: &Path) -> Result<Self> {
        if path.try_exists()? {
            Ok(serde_json::from_value(read_json(path)?)?)
        } else {
            Ok(Self::default())
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        fs::create_dir_all(path.parent().context("Missing library directory.")?)?;
        write_json(path, &serde_json::to_value(self)?)
    }

    pub fn favorite(&self, path: &Path) -> bool {
        self.favorites.contains(path)
    }

    pub fn set_favorite(&mut self, path: PathBuf, favorite: bool) {
        if favorite {
            self.favorites.insert(path);
        } else {
            self.favorites.remove(&path);
        }
    }

    pub fn opened(&mut self, path: &Path) -> Result<bool> {
        if self.roots.is_empty() {
            return Ok(false);
        }
        let path = canonical(path)?;
        if !self.roots.iter().any(|root| path.starts_with(root)) {
            return Ok(false);
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64;
        let next = self.opened.values().max().copied().unwrap_or(0) + 1;
        self.opened.insert(path, now.max(next));
        Ok(true)
    }

    pub fn visible(
        &self,
        rows: &[Entry],
        search: &str,
        favorites: bool,
        recent: bool,
        collection: &str,
    ) -> Vec<usize> {
        let terms: Vec<_> = search.split_whitespace().map(str::to_lowercase).collect();
        let mut visible: Vec<_> = rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                if (favorites && !self.favorite(&row.path))
                    || (recent && !self.opened.contains_key(&row.path))
                    || (!collection.is_empty()
                        && !self
                            .collections
                            .get(collection)
                            .is_some_and(|set| set.contains(&row.path)))
                {
                    return None;
                }
                let membership = self
                    .collections
                    .iter()
                    .filter(|(_, paths)| paths.contains(&row.path));
                terms
                    .iter()
                    .all(|term| {
                        row.search.contains(term)
                            || membership
                                .clone()
                                .any(|(name, _)| name.to_lowercase().contains(term))
                    })
                    .then_some(index)
            })
            .collect();
        if recent {
            visible.sort_by_key(|&index| std::cmp::Reverse(self.opened[&rows[index].path]));
        }
        visible
    }
}

pub struct Entry {
    pub path: PathBuf,
    pub title: String,
    pub preview: Option<PathBuf>,
    pub kit_version: String,
    search: String,
}

impl Entry {
    fn read(path: PathBuf) -> Result<Self> {
        let metadata = read_json(&path)?;
        ensure!(metadata.is_object(), "Project metadata must be an object.");
        let title = metadata["title"]
            .as_str()
            .filter(|title| !title.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                path.parent()
                    .unwrap()
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into()
            });
        let kit_version = ["wallpaperCreatorKitVersion", "kitVersion", "kit_version"]
            .into_iter()
            .find_map(|key| match &metadata[key] {
                Value::String(s) => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
            .unwrap_or_default();
        let search = format!(
            "{title} {} {kit_version} {}",
            metadata["tags"],
            metadata["wallpaperCreatorModuleRevisions"]
                .as_object()
                .map(|revisions| revisions
                    .iter()
                    .filter_map(|(module, revision)| Some(format!(
                        "{module} {}",
                        revision.get("version")?
                    )))
                    .collect::<Vec<_>>()
                    .join(" "))
                .unwrap_or_default()
        )
        .to_lowercase();
        let preview = metadata["preview"]
            .as_str()
            .filter(|name| basename(name))
            .or_else(|| metadata["preview"].is_null().then_some("preview.jpg"))
            .map(|name| path.with_file_name(name))
            .filter(|file| {
                fs::symlink_metadata(file).is_ok_and(|meta| meta.is_file() && !linked(&meta))
            });
        Ok(Self {
            path,
            title,
            preview,
            kit_version,
            search,
        })
    }
}

pub fn canonical(path: &Path) -> Result<PathBuf> {
    let path = fs::canonicalize(path)?;
    #[cfg(windows)]
    let path = {
        let text = path.to_string_lossy();
        if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
            PathBuf::from(format!(r"\\{unc}"))
        } else if let Some(local) = text.strip_prefix(r"\\?\") {
            PathBuf::from(local)
        } else {
            path
        }
    };
    Ok(path)
}

pub(super) fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

pub(super) fn private_dir(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with(".wallpaper-creator-")
        || [
            ".resonant-kit-backup",
            "wallpaper settings kit",
            "wallpaper creator backups",
            "workshop-notes",
            ".git",
        ]
        .contains(&name.as_str())
}

pub(crate) fn walk(
    root: &Path,
    mut visit: impl FnMut(&Path, &fs::Metadata) -> Result<()>,
) -> Result<()> {
    let mut pending = vec![root.to_owned()];
    while let Some(folder) = pending.pop() {
        let entries =
            fs::read_dir(&folder).with_context(|| format!("Reading {}", folder.display()))?;
        for entry in entries {
            let path = entry?.path();
            let meta = fs::symlink_metadata(&path)?;
            if linked(&meta) || private_dir(&path.file_name().unwrap().to_string_lossy()) {
                continue;
            }
            visit(&path, &meta)?;
            if meta.is_dir() {
                pending.push(path);
            }
        }
    }
    Ok(())
}

pub fn discover(roots: &BTreeSet<PathBuf>) -> (Vec<Entry>, Vec<String>) {
    let mut seen = BTreeSet::new();
    let mut projects = Vec::new();
    let mut errors = Vec::new();
    for root in roots {
        if let Err(error) = walk(root, |path, meta| {
            if meta.is_file()
                && path
                    .file_name()
                    .unwrap()
                    .eq_ignore_ascii_case("project.json")
                && seen.insert(path.to_owned())
            {
                match Entry::read(path.to_owned()) {
                    Ok(row) => projects.push(row),
                    Err(error) => errors.push(format!("{error:#}")),
                }
            }
            Ok(())
        }) {
            errors.push(format!("{error:#}"));
        }
    }
    projects.sort_by_cached_key(|row| (row.title.to_lowercase(), row.path.clone()));
    (projects, errors)
}

fn publication_key(key: &str) -> bool {
    let normalized: String = key
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .flat_map(char::to_lowercase)
        .collect();
    matches!(
        normalized.as_str(),
        "workshopid"
            | "workshopitemid"
            | "publishedfileid"
            | "publicationid"
            | "projectid"
            | "uuid"
            | "guid"
            | "id"
            | "workshop"
            | "workshopnotes"
            | "workshopchangenotes"
            | "publishingnotes"
            | "privatepublishingnotes"
            | "changenotes"
            | "published"
            | "visibility"
    )
}

fn rewrite_paths(value: &mut Value, source: &str) {
    match value {
        Value::Array(values) => values
            .iter_mut()
            .for_each(|value| rewrite_paths(value, source)),
        Value::Object(object) => object
            .values_mut()
            .for_each(|value| rewrite_paths(value, source)),
        Value::String(path) => {
            let normalized = path.replace('\\', "/");
            if normalized.get(..source.len()).is_some_and(|prefix| {
                if cfg!(windows) {
                    prefix.eq_ignore_ascii_case(source)
                } else {
                    prefix == source
                }
            }) && let Some(relative) = normalized[source.len()..].strip_prefix('/')
                && super::resolve_asset(Path::new("."), relative).is_ok()
            {
                *path = relative.into();
            }
        }
        _ => {}
    }
}

pub fn duplicate(project: &Path, destination: &Path) -> Result<PathBuf> {
    duplicate_with(project, destination, |_| Ok(()))
}

pub(super) fn duplicate_with(
    project: &Path, destination: &Path, review: impl FnOnce(&Path) -> Result<()>,
) -> Result<PathBuf> {
    let given = project.parent().map(Path::to_path_buf);
    let project = canonical(project)?;
    ensure!(
        project
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("project.json")),
        "Select a project.json file."
    );
    let source = project.parent().context("Missing project folder.")?;
    let destination = canonical(destination)?;
    ensure!(
        !destination.starts_with(source),
        "Choose a destination outside the source project."
    );
    let stage = tempfile::Builder::new()
        .prefix(".wallpaper-creator-duplicate-")
        .tempdir_in(&destination)?;
    let copy = stage.path().join("project");
    copy_tree(source, &copy, true, true)?;
    // The files may name the folder as it was opened: a short 8.3 name, a link or a mapped drive.
    let sources = [Some(source.to_path_buf()), given]
        .into_iter()
        .flatten()
        .map(|folder| folder.to_string_lossy().replace('\\', "/"))
        .filter(|folder| !folder.is_empty())
        .collect::<Vec<_>>();
    let mut title = None;
    walk(&copy, |path, meta| {
        let name = path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_ascii_lowercase();
        if !meta.is_file() {
            return Ok(());
        }
        if name.starts_with("workshop-notes.")
            || name.starts_with("workshop-changenotes.")
            || name.starts_with("changenotes.")
            || name.starts_with("publishing-notes.")
            || name.starts_with("private-publishing-notes.")
        {
            fs::remove_file(path)?;
            return Ok(());
        }
        if !(name.ends_with(".json") || name.ends_with(".tex-json")) {
            return Ok(());
        }
        let is_project = path == copy.join(project.file_name().unwrap());
        let mut json = match read_json(path) {
            Ok(json) => json,
            Err(error) if is_project => return Err(error),
            Err(_) => return Ok(()),
        };
        let original = json.clone();
        for source in &sources {
            rewrite_paths(&mut json, source);
        }
        if is_project {
            let object = json
                .as_object_mut()
                .context("Project metadata must be an object.")?;
            object.retain(|key, _| !publication_key(key));
            if let Some(general) = object.get_mut("general").and_then(Value::as_object_mut) {
                general.retain(|key, _| !publication_key(key));
            }
            let copy_title = format!(
                "{} Copy",
                object
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("Wallpaper")
            );
            object.insert("title".into(), Value::String(copy_title.clone()));
            object.insert("visibility".into(), "private".into());
            title = Some(copy_title);
        }
        if json != original {
            write_json(path, &json)?;
        }
        Ok(())
    })?;
    review(&copy.join(project.file_name().unwrap()))?;
    let title = title.context("Project metadata was not copied.")?;
    let folder = publish(&copy, &destination, &title)?;
    Ok(folder.join(project.file_name().unwrap()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        preview::library_still,
        project::{BuiltProject, Kit},
        workshop::Draft,
    };
    use serde_json::json;

    #[test]
    fn large_library_keeps_broken_rows_and_persists_combined_filters() -> Result<()> {
        let scratch = tempfile::tempdir()?;
        let root = scratch.path().join("chosen");
        let ignored = scratch.path().join("unselected");
        fs::create_dir(&root)?;
        fs::create_dir(&ignored)?;
        write_json(
            &ignored.join("project.json"),
            &json!({"title":"Unselected"}),
        )?;
        for i in 0..300 {
            let folder = root.join(format!("project-{i:03}"));
            fs::create_dir(&folder)?;
            let project = folder.join("project.json");
            write_json(
                &project,
                &json!({
                    "title":format!("Wallpaper {i:03}"), "preview":"preview.gif",
                    "tags":["ambient"], "kitVersion":"3.1"
                }),
            )?;
        }
        let first = canonical(&root.join("project-001/project.json"))?;
        let second = canonical(&root.join("project-002/project.json"))?;
        let good_preview = first.with_file_name("preview.gif");
        image::save_buffer(
            &good_preview,
            &[100, 50, 25, 255],
            1,
            1,
            image::ColorType::Rgba8,
        )?;
        let broken_preview = second.with_file_name("preview.gif");
        fs::write(&broken_preview, b"broken preview")?;
        let db_path = scratch.path().join("config/library.json");
        let mut db = Library::default();
        db.roots.insert(canonical(&root)?);
        db.set_favorite(first.clone(), true);
        db.set_favorite(second.clone(), true);
        db.opened(&first)?;
        db.opened(&second)?;
        db.collections.insert(
            "Evening".into(),
            BTreeSet::from([first.clone(), second.clone()]),
        );
        db.collections
            .insert("Archive".into(), BTreeSet::from([first.clone()]));
        db.save(&db_path)?;

        let mut db = Library::load(&db_path)?;
        let (rows, errors) = discover(&db.roots);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(rows.len(), 300);
        assert!(library_still(rows[1].preview.as_ref().unwrap()).is_ok());
        assert!(library_still(rows[2].preview.as_ref().unwrap()).is_err());
        assert!(rows[3].preview.is_none());
        assert_eq!(
            db.visible(&rows, "ambient 3.1 evening", true, true, ""),
            [2, 1]
        );
        db.collections.get_mut("Evening").unwrap().remove(&first);
        db.save(&db_path)?;
        let db = Library::load(&db_path)?;
        assert_eq!(db.visible(&rows, "", true, true, "Evening"), [2]);
        assert_eq!(
            db.visible(&rows, "wallpaper archive", true, true, "Archive"),
            [1]
        );
        assert!(first.is_file() && good_preview.is_file());
        Ok(())
    }

    #[test]
    fn duplicate_has_independent_assets_and_cannot_update_workshop() -> Result<()> {
        let scratch = tempfile::tempdir()?;
        let source = scratch.path().join("source");
        fs::create_dir_all(source.join("fonts"))?;
        fs::create_dir(source.join("workshop-notes"))?;
        fs::write(source.join("workshop-notes/123.txt"), b"private local note")?;
        fs::write(source.join("publishing-notes.txt"), b"private sidecar")?;
        fs::write(source.join("fonts/test.ttf"), b"original font")?;
        let config = scratch.path().join("app");
        fs::create_dir_all(config.join("workshop-notes"))?;
        fs::write(
            config.join("workshop-notes/123.txt"),
            b"original change notes",
        )?;
        let path = source.join("project.json");
        write_json(
            &path,
            &json!({
                "title":"Test", "type":"scene", "file":source.join("scene.json"),
                "preview":"preview.jpg", "visibility":"public", "workshopid":"123", "projectId":"old",
                "publishingNotes":"private inline", "wallpaperCreatorModules":[], "general":{"properties":{}},
                "description":"Public description"
            }),
        )?;
        write_json(
            &source.join("scene.json"),
            &json!({"objects":[{
                "id": 8, "font": source.join("fonts/test.ttf")
            }]}),
        )?;
        let before = fs::read(&path)?;
        let destination = scratch.path().join("copies");
        fs::create_dir(&destination)?;
        let first = duplicate(&path, &destination)?;
        let second = duplicate(&path, &destination)?;
        assert_ne!(first, second);
        assert_eq!(fs::read(&path)?, before);
        // Paths written with another spelling of the same folder become relative too.
        let alias = scratch.path().join("copies/../source");
        write_json(
            &source.join("extra.json"),
            &json!({"font": alias.join("fonts/test.ttf")}),
        )?;
        let aliased = duplicate(&alias.join("project.json"), &destination)?;
        assert_eq!(
            read_json(&aliased.with_file_name("extra.json"))?["font"],
            "fonts/test.ttf"
        );
        let copied = read_json(&first)?;
        assert!(copied.get("projectId").is_none() && copied.get("publishingNotes").is_none());
        assert_eq!(copied["description"], "Public description");
        assert_eq!(copied["visibility"], "private");
        let scene = read_json(&first.with_file_name("scene.json"))?;
        let font = scene["objects"][0]["font"].as_str().unwrap();
        assert_eq!(font, "fonts/test.ttf");
        assert_eq!(scene["objects"][0]["id"], 8);
        fs::write(source.join(font), b"changed source font")?;
        assert_eq!(
            fs::read(first.parent().unwrap().join(font))?,
            b"original font"
        );
        assert!(!first.with_file_name("publishing-notes.txt").exists());
        assert!(!first.with_file_name("workshop-notes").exists());
        assert_eq!(
            fs::read(config.join("workshop-notes/123.txt"))?,
            b"original change notes"
        );
        let kit =
            Kit::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1"))?;
        let project = BuiltProject::open(first, &kit)?;
        let draft = Draft::open(&project, &config)?;
        assert!(draft.details.notes.is_empty());
        assert!(draft.id().is_none());
        assert!(
            draft
                .ready()
                .unwrap_err()
                .to_string()
                .contains("valid Workshop ID")
        );
        Ok(())
    }

    #[test]
    fn relink_hash_match_and_commit_failure_restore_scratch_project() -> Result<()> {
        use sha2::{Digest, Sha256};
        let scratch = tempfile::tempdir()?;
        let root = scratch.path().join("project");
        fs::create_dir_all(root.join("z.ttf"))?;
        let project = root.join("project.json");
        let replacement = scratch.path().join("renamed.ttf");
        fs::write(&replacement, b"known font")?;
        let hash = format!("{:x}", Sha256::digest(b"known font"));
        write_json(
            &project,
            &json!({
                "file":"scene.json", "assetHashes":{"fonts/a.ttf":hash}
            }),
        )?;
        write_json(
            &root.join("scene.json"),
            &json!({
                "objects":[{"font":"fonts/a.ttf"},{"font":"z.ttf"}]
            }),
        )?;
        let missing = relink::missing(&project)?;
        let matches = relink::suggest(scratch.path(), &missing)?;
        assert_eq!(matches["fonts/a.ttf"].len(), 1);
        assert!(matches["fonts/a.ttf"][0].hash_match);
        let choices = BTreeMap::from([
            (
                "fonts/a.ttf".into(),
                relink::Selection::preview(&replacement, "fonts/a.ttf")?,
            ),
            (
                "z.ttf".into(),
                relink::Selection::preview(&replacement, "z.ttf")?,
            ),
        ]);
        assert!(relink::apply(&project, &choices).is_err());
        assert!(!root.join("fonts").exists());
        assert!(root.join("z.ttf").is_dir());
        assert_eq!(relink::missing(&project)?.len(), 2);
        Ok(())
    }

    #[test]
    fn relink_ambiguity_preview_cancel_apply_and_undo() -> Result<()> {
        let scratch = tempfile::tempdir()?;
        let project = scratch.path().join("project");
        fs::create_dir(&project)?;
        let meta = project.join("project.json");
        write_json(&meta, &json!({"file":"scene.json", "workshopid":"123"}))?;
        let scene = project.join("scene.json");
        write_json(
            &scene,
            &json!({"objects":[{"font":"fonts/face.ttf"}, {"script":"fonts/not-a-script.ttf"}]}),
        )?;
        let fonts = scratch.path().join("candidates");
        fs::create_dir_all(fonts.join("first"))?;
        fs::create_dir_all(fonts.join("second"))?;
        fs::write(fonts.join("first/face.ttf"), b"first font")?;
        fs::write(fonts.join("second/face.ttf"), b"second font")?;
        let baseline = fs::read(&scene)?;
        let original = fs::read(&meta)?;

        let missing = relink::missing(&meta)?;
        let suggestions = relink::suggest(&fonts, &missing)?;
        let matches = &suggestions["fonts/face.ttf"];
        assert_eq!(matches.len(), 2);
        let draft = relink::Selection::preview(&matches[1].path, "fonts/face.ttf")?;
        drop(draft);
        assert!(!project.join("fonts").exists());
        assert_eq!(fs::read(&scene)?, baseline);
        let choices = BTreeMap::from([(
            "fonts/face.ttf".into(),
            relink::Selection::preview(&matches[1].path, "fonts/face.ttf")?,
        )]);
        let mut undo = relink::apply(&meta, &choices)?;
        assert_eq!(fs::read(project.join("fonts/face.ttf"))?, b"second font");
        assert!(
            !relink::missing(&meta)?
                .iter()
                .any(|missing| missing.asset == "fonts/face.ttf")
        );
        assert_eq!(fs::read(&meta)?, original);
        undo.rollback()?;
        assert!(!project.join("fonts").exists());
        assert_eq!(fs::read(&scene)?, baseline);
        assert_eq!(fs::read(&meta)?, original);

        fs::write(&matches[1].path, b"changed after preview")?;
        assert!(relink::apply(&meta, &choices).is_err());
        assert!(!project.join("fonts").exists());
        Ok(())
    }
}
