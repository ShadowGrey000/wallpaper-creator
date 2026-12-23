use super::{canonical, linked, walk};
use crate::project::{read_json, resolve_asset};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct Missing {
    pub asset: String,
    pub documents: BTreeSet<PathBuf>,
    hash: Option<String>,
}

fn engine_builtin(path: &str) -> bool {
    path.starts_with("models/util/")
        || path.starts_with("materials/util/")
        || path.starts_with("materials/particle/")
        || matches!(
            path,
            "fonts/RobotoMono-Regular.ttf"
                | "fonts/NotoSans-Regular.ttf"
                | "fonts/Alcubierre.otf"
                | "fonts/Atami-Regular.otf"
                | "fonts/Monofur-PK7og.ttf"
                | "fonts/8bitOperatorPlus8-Regular.ttf"
        )
}

fn asset_names(key: &str, value: &Value, out: &mut BTreeSet<String>, unsafe_paths: bool) {
    match value {
        Value::Array(values) => values.iter().for_each(|v| asset_names(key, v, out, unsafe_paths)),
        Value::Object(object) => object.iter().for_each(|(child, v)| {
            asset_names(if child == "value" { key } else { child }, v, out, unsafe_paths);
        }),
        Value::String(value) => {
            if key == "script" {
                return;
            }
            let path = value.replace('\\', "/");
            let extension = Path::new(&path)
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let explicit = match key {
                "file" | "font" | "image" | "material" | "model" | "particle" | "preview"
                | "sound" | "texture" | "textures" | "video" | "src" => {
                    !extension.is_empty()
                }
                _ => {
                    path.contains('/')
                        && matches!(
                            extension.as_str(),
                            "ttf"
                                | "otf"
                                | "woff"
                                | "woff2"
                                | "png"
                                | "jpg"
                                | "jpeg"
                                | "tex"
                                | "gif"
                                | "webp"
                                | "mp4"
                                | "webm"
                                | "ogg"
                                | "wav"
                                | "mp3"
                                | "flac"
                                | "vert"
                                | "frag"
                        )
                }
            };
            let candidate = if explicit {
                Some(path)
            } else if key == "textures"
                && !path.is_empty()
                && !path.starts_with(['_', '$'])
                && (path.contains('/') || path == "wallpaper_video")
                && extension.is_empty()
            {
                Some(format!("materials/{path}.tex"))
            } else {
                None
            };
            if let Some(path) = candidate
                && !engine_builtin(&path)
                && resolve_asset(Path::new("."), &path).is_err() == unsafe_paths
            {
                out.insert(path);
            }
        }
        _ => {}
    }
}

pub(crate) fn unsafe_paths(document: &Value) -> BTreeSet<String> {
    let mut paths = BTreeSet::new();
    asset_names("", document, &mut paths, true);
    paths
}

fn target(root: &Path, asset: &str) -> Result<PathBuf> {
    let path = resolve_asset(root, asset)?;
    let mut current = root.to_owned();
    for component in path.strip_prefix(root)?.components() {
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(meta) => ensure!(!linked(&meta), "Linked asset path: {}", current.display()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => break,
            Err(error) => return Err(error.into()),
        }
    }
    Ok(path)
}

pub fn missing(project: &Path) -> Result<Vec<Missing>> {
    let project = canonical(project)?;
    let root = project.parent().context("Missing project folder.")?;
    let metadata = read_json(&project)?;
    let mut missing = BTreeMap::<String, Missing>::new();
    let mut seen = BTreeSet::new();
    let mut pending = vec![project.clone()];
    while let Some(document) = pending.pop() {
        if !seen.insert(document.clone()) {
            continue;
        }
        let json = read_json(&document)?;
        let mut paths = BTreeSet::new();
        asset_names("", &json, &mut paths, false);
        for asset in paths {
            let dest = target(root, &asset)?;
            if dest.is_file() {
                if asset.ends_with(".json") || asset.ends_with(".tex-json") {
                    pending.push(dest);
                }
                continue;
            }
            if asset.ends_with(".tex")
                && ["mp4", "webm", "png", "jpg", "jpeg", "tex-json"]
                    .iter()
                    .any(|ext| dest.with_extension(ext).is_file())
            {
                continue;
            }
            let key = if cfg!(windows) {
                asset.to_lowercase()
            } else {
                asset.clone()
            };
            missing
                .entry(key)
                .or_insert_with(|| Missing {
                    hash: metadata["assetHashes"][&asset]
                        .as_str()
                        .filter(|hash| {
                            hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
                        })
                        .map(str::to_owned),
                    asset,
                    documents: BTreeSet::new(),
                })
                .documents
                .insert(document.strip_prefix(root)?.to_owned());
        }
    }
    Ok(missing.into_values().collect())
}

fn digest(path: &Path) -> Result<String> {
    let mut sha = Sha256::new();
    io::copy(&mut File::open(path)?, &mut sha)?;
    Ok(format!("{:x}", sha.finalize()))
}

#[derive(Debug)]
pub struct Candidate {
    pub path: PathBuf,
    pub hash_match: bool,
}

pub fn suggest(root: &Path, missing: &[Missing]) -> Result<BTreeMap<String, Vec<Candidate>>> {
    let mut candidates = BTreeMap::<String, Vec<Candidate>>::new();
    let root = canonical(root)?;
    walk(&root, |path, meta| {
        if !meta.is_file() {
            return Ok(());
        }
        let ext = path.extension();
        let same_type = |name: &str| Path::new(name).extension() == ext;
        let hash = missing
            .iter()
            .any(|entry| entry.hash.is_some() && same_type(&entry.asset))
            .then(|| digest(path))
            .transpose()?;
        for entry in missing {
            let hash_match = entry
                .hash
                .as_ref()
                .zip(hash.as_ref())
                .is_some_and(|(expected, actual)| expected.eq_ignore_ascii_case(actual));
            let filename_match = Path::new(&entry.asset)
                .file_name()
                .unwrap()
                .eq_ignore_ascii_case(path.file_name().unwrap());
            if hash_match || filename_match {
                candidates
                    .entry(entry.asset.clone())
                    .or_default()
                    .push(Candidate {
                        path: path.into(),
                        hash_match,
                    });
            }
        }
        Ok(())
    })?;
    for matches in candidates.values_mut() {
        matches.sort_by_cached_key(|candidate| (!candidate.hash_match, candidate.path.clone()));
    }
    Ok(candidates)
}

#[derive(Debug)]
pub struct Selection {
    pub source: PathBuf,
    pub hash: String,
}

impl Selection {
    pub fn preview(source: &Path, asset: &str) -> Result<Self> {
        let source = canonical(source)?;
        ensure!(source.is_file(), "Choose a file.");
        let ext = |path: &Path| path.extension().unwrap_or_default().to_ascii_lowercase();
        ensure!(
            ext(&source) == ext(Path::new(asset)),
            "Choose a file with the same extension."
        );
        Ok(Self {
            hash: digest(&source)?,
            source,
        })
    }
}

pub struct Undo {
    root: PathBuf,
    files: BTreeMap<String, String>,
    folders: Vec<PathBuf>,
}

impl Undo {
    pub fn rollback(&mut self) -> Result<()> {
        for (asset, hash) in &self.files {
            let file = target(&self.root, asset)?;
            ensure!(
                !file.try_exists()? || digest(&file)? == *hash,
                "The installed asset changed. Kept {}",
                file.display()
            );
        }
        let assets: Vec<_> = self.files.keys().cloned().collect();
        for asset in assets {
            let path = target(&self.root, &asset)?;
            if path.try_exists()? {
                fs::remove_file(path)?;
            }
            self.files.remove(&asset);
        }
        while let Some(path) = self.folders.last() {
            match fs::remove_dir(path) {
                Ok(()) => (),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::DirectoryNotEmpty
                    ) =>
                {
                    
                }
                Err(error) => return Err(error.into()),
            }
            self.folders.pop();
        }
        Ok(())
    }
}

pub fn apply(project: &Path, choices: &BTreeMap<String, Selection>) -> Result<Undo> {
    ensure!(!choices.is_empty(), "Choose at least one replacement.");
    let project = canonical(project)?;
    let root = project.parent().context("Missing project folder.")?;
    let stage = tempfile::Builder::new()
        .prefix(".wallpaper-creator-relink-")
        .tempdir_in(root)?;
    let current: BTreeSet<_> = missing(&project)?
        .into_iter()
        .map(|item| item.asset)
        .collect();
    let mut staged = BTreeMap::new();
    for (asset, choice) in choices {
        ensure!(
            current.contains(asset),
            "Reference changed since preview: {asset}"
        );
        let mut file = tempfile::NamedTempFile::new_in(stage.path())?;
        io::copy(&mut File::open(&choice.source)?, file.as_file_mut())?;
        file.as_file().sync_all()?;
        ensure!(
            digest(file.path())? == choice.hash,
            "Replacement changed since preview: {}",
            choice.source.display()
        );
        staged.insert(asset, file);
    }
    let mut undo = Undo {
        root: root.into(),
        files: BTreeMap::new(),
        folders: Vec::new(),
    };
    let result = (|| -> Result<()> {
        for (asset, file) in staged {
            let dest = target(root, asset)?;
            let mut parent = root.to_owned();
            for component in dest.parent().unwrap().strip_prefix(root)?.components() {
                parent.push(component);
                match fs::create_dir(&parent) {
                    Ok(()) => undo.folders.push(parent.clone()),
                    Err(error)
                        if error.kind() == io::ErrorKind::AlreadyExists && parent.is_dir() =>
                    {
                        
                    }
                    Err(error) => return Err(error.into()),
                }
            }
            ensure!(target(root, asset)? == dest, "The project path changed.");
            file.persist_noclobber(&dest)?;
            undo.files
                .insert(asset.clone(), choices[asset].hash.clone());
        }
        Ok(())
    })();
    if let Err(error) = result {
        undo.rollback()
            .with_context(|| format!("Relinking failed ({error:#}) and rollback failed"))?;
        return Err(error);
    }
    Ok(undo)
}
