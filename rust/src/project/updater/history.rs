use super::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};

const RECORD: &str = "changed-files.txt";
const JOURNAL: &str = "recovery.json";
const PENDING: &str = "recovery-pending.json";
const INITIAL: &str = ".resonant-kit-backup";

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Change {
    pub path: PathBuf,
    before: Option<String>,
    after: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Journal {
    project: PathBuf,
    timestamp_ms: u64,
    changes: Vec<Change>,
}

pub struct Recovery {
    pub path: PathBuf,
    pub timestamp: SystemTime,
    pub files: Vec<(PathBuf, &'static str)>,
    pub legacy: bool,
}

pub(super) fn backup_directory(root: &Path) -> PathBuf {
    root.parent().unwrap().join("Wallpaper Creator backups")
}

fn prefix(root: &Path) -> String {
    format!(
        "{}-",
        safe_name(&root.file_name().unwrap().to_string_lossy())
    )
}

fn fingerprint(root: &Path, rel: &Path) -> Result<Option<String>> {
    ensure!(
        !rel.as_os_str().is_empty()
            && ![RECORD, JOURNAL, PENDING]
                .iter()
                .any(|name| rel.to_string_lossy().eq_ignore_ascii_case(name)),
        "Reserved recovery path {}",
        rel.display()
    );
    let name = rel
        .to_str()
        .context("Invalid recovery path encoding")?
        .replace('\\', "/");
    modules::package_path(root, &name)?;
    let path = root.join(rel);
    if !path.try_exists()? {
        return Ok(None);
    }
    ensure!(path.is_file(), "Expected a file at {}", path.display());
    let mut hash = Sha256::new();
    io::copy(&mut fs::File::open(path)?, &mut hash)?;
    Ok(Some(format!("{:x}", hash.finalize())))
}

pub(super) fn plan(
    root: &Path,
    stage: &Path,
    files: impl IntoIterator<Item = (PathBuf, bool)>,
) -> Result<Vec<Change>> {
    let mut paths = BTreeSet::new();
    let mut changes = Vec::new();
    for (path, replace) in files {
        ensure!(
            paths.insert(path.to_string_lossy().replace('\\', "/").to_lowercase()),
            "Duplicate target {}",
            path.display()
        );
        let before = fingerprint(root, &path)?;
        let after = if replace {
            Some(
                fingerprint(stage, &path)?
                    .with_context(|| format!("Missing staged file {}", path.display()))?,
            )
        } else {
            None
        };
        if before != after {
            changes.push(Change {
                path,
                before,
                after,
            });
        }
    }
    Ok(changes)
}

pub(in crate::project) fn commit(
    root: &Path,
    stage: &Path,
    files: Vec<PathBuf>,
) -> Result<Option<PathBuf>> {
    apply(
        root,
        stage,
        plan(root, stage, files.into_iter().map(|path| (path, true)))?,
    )
}

pub(super) fn apply(root: &Path, stage: &Path, changes: Vec<Change>) -> Result<Option<PathBuf>> {
    if changes.is_empty() {
        return Ok(None);
    }
    let parent = root.parent().context("Missing project parent")?;
    check_target(parent, Path::new("Wallpaper Creator backups"))?;
    let backups = backup_directory(root);
    ensure!(
        !same_folder(&backups, root),
        "The project directory is reserved for backups."
    );
    fs::create_dir_all(&backups)?;
    let backup = tempfile::Builder::new()
        .prefix(&prefix(root))
        .tempdir_in(backups)?;
    for change in &changes {
        ensure!(
            fingerprint(root, &change.path)? == change.before,
            "Project changed since review: {}",
            change.path.display()
        );
        if change.after.is_some() {
            ensure!(
                fingerprint(stage, &change.path)? == change.after,
                "Staged file changed."
            );
        }
        fs::create_dir_all(backup.path().join(&change.path).parent().unwrap())?;
    }
    let timestamp_ms = u64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())?;
    let project = library::canonical(root)?;
    let record = changes
        .iter()
        .map(|change| (&change.path, change.before.is_some()))
        .collect::<Vec<_>>();
    write_json(
        &backup.path().join(PENDING),
        &serde_json::to_value(Journal {
            project,
            timestamp_ms,
            changes: changes.clone(),
        })?,
    )?;
    let mut moved = Vec::new();
    let result = (|| -> Result<()> {
        for change in &changes {
            let rel = &change.path;
            ensure!(
                fingerprint(root, rel)? == change.before,
                "Project changed: {}",
                rel.display()
            );
            let dest = root.join(rel);
            if change.before.is_some() {
                fs::rename(&dest, backup.path().join(rel)).with_context(|| {
                    format!(
                        "Close the wallpaper editor before updating {}",
                        rel.display()
                    )
                })?;
            }
            moved.push((change, false));
            if change.after.is_some() {
                fs::create_dir_all(dest.parent().unwrap())?;
                // Persist without replacement even if another writer creates a file after our check.
                tempfile::TempPath::try_from_path(stage.join(rel))?.persist_noclobber(&dest)?;
                moved.last_mut().unwrap().1 = true;
            }
        }
        write_json(&backup.path().join(RECORD), &json!(record))?;
        fs::rename(backup.path().join(PENDING), backup.path().join(JOURNAL))?;
        Ok(())
    })();
    if let Err(error) = result {
        let mut failed = false;
        for (change, installed) in moved.into_iter().rev() {
            let dest = root.join(&change.path);
            if installed
                && (fingerprint(root, &change.path).ok().flatten() != change.after
                    || fs::remove_file(&dest).is_err())
            {
                failed = true;
                continue;
            }
            if change.before.is_some()
                && (dest.exists() || fs::rename(backup.path().join(&change.path), dest).is_err())
            {
                failed = true;
            }
        }
        if failed {
            bail!(
                "Rollback incomplete. Recovery files: {}. {error:#}",
                backup.keep().display()
            );
        }
        return Err(error.context("Update canceled. Original files restored."));
    }
    Ok(Some(backup.keep()))
}

fn read_record(root: &Path, folder: &Path) -> Result<(SystemTime, bool, Vec<Change>)> {
    if folder == root.join(INITIAL) {
        check_target(root, Path::new(INITIAL))?;
        let project_file = "project.json";
        check_target(folder, Path::new(project_file))?;
        let metadata = read_json(&folder.join(project_file))?;
        let scene = scene_file(&folder.join(project_file), &metadata)?;
        let changes = [
            PathBuf::from(project_file),
            PathBuf::from(scene.file_name().unwrap()),
        ]
        .into_iter()
        .map(|path| {
            let before = fingerprint(folder, &path)?.context("Incomplete initial kit backup")?;
            Ok(Change {
                path,
                before: Some(before),
                after: None,
            })
        })
        .collect::<Result<Vec<_>>>()?;
        return Ok((
            fs::metadata(folder.join(project_file))?.modified()?,
            true,
            changes,
        ));
    }
    let location = backup_directory(root);
    let name = folder.file_name().context("Missing backup name")?;
    ensure!(
        folder.parent() == Some(location.as_path())
            && name.to_string_lossy().starts_with(&prefix(root)),
        "This recovery point belongs to another project."
    );
    check_target(
        location.parent().unwrap(),
        Path::new("Wallpaper Creator backups"),
    )?;
    check_target(&location, Path::new(name))?;
    check_target(folder, Path::new(JOURNAL))?;
    check_target(folder, Path::new(RECORD))?;
    if folder.join(JOURNAL).try_exists()? {
        let journal: Journal = serde_json::from_value(read_json(&folder.join(JOURNAL))?)?;
        ensure!(
            journal.project == root,
            "This recovery point belongs to another project."
        );
        let time = UNIX_EPOCH
            .checked_add(std::time::Duration::from_millis(journal.timestamp_ms))
            .context("Invalid recovery timestamp")?;
        return Ok((time, false, journal.changes));
    }
    ensure!(
        !folder.join(PENDING).try_exists()?,
        "Incomplete recovery point."
    );
    // Old records used only the sanitized folder name. Avoid ambiguity when two
    // sibling folders share that name.
    for sibling in fs::read_dir(root.parent().unwrap())? {
        let sibling = sibling?;
        if sibling.file_type()?.is_dir()
            && sibling.path() != root
            && prefix(&sibling.path()) == prefix(root)
        {
            bail!("Ambiguous legacy recovery point.");
        }
    }
    let record = folder.join(RECORD);
    let list: Vec<(PathBuf, bool)> = serde_json::from_value(read_json(&record)?)?;
    let mut changes = Vec::new();
    for (path, present) in list {
        let before = fingerprint(folder, &path)?;
        ensure!(before.is_some() == present, "Incomplete recovery point.");
        changes.push(Change {
            path,
            before,
            after: None,
        });
    }
    Ok((fs::metadata(record)?.modified()?, true, changes))
}

pub fn history(project: &Path) -> Result<Vec<Recovery>> {
    let project = library::canonical(project)?;
    let root = project.parent().unwrap();
    let location = backup_directory(root);
    check_target(
        location.parent().unwrap(),
        Path::new("Wallpaper Creator backups"),
    )?;
    let mut candidates = vec![root.join(INITIAL)];
    if location.try_exists()? {
        for item in fs::read_dir(location)? {
            candidates.push(item?.path());
        }
    }
    let mut points = Vec::new();
    for path in candidates {
        if let Ok((timestamp, legacy, changes)) = read_record(root, &path) {
            let files = changes
                .into_iter()
                .map(|change| {
                    let kind = match (change.before.is_some(), change.after.is_some(), legacy) {
                        (false, _, _) => "Added",
                        (true, false, false) => "Removed",
                        _ => "Changed",
                    };
                    (change.path, kind)
                })
                .collect();
            points.push(Recovery {
                path,
                timestamp,
                files,
                legacy,
            });
        }
    }
    points.sort_by(|a, b| {
        b.timestamp
            .cmp(&a.timestamp)
            .then_with(|| a.path.cmp(&b.path))
    });
    Ok(points)
}

pub fn restore(project: &Path, backup: &Path) -> Result<Option<PathBuf>> {
    let project = library::canonical(project)?;
    let root = project.parent().unwrap();
    let (_, legacy, changes) = read_record(root, backup)?;
    let work = tempfile::tempdir_in(root.parent().unwrap())?;
    let mut files = Vec::new();
    for change in changes {
        let rel = change.path;
        let current = fingerprint(root, &rel)?;
        ensure!(
            fingerprint(backup, &rel)? == change.before,
            "Backup file changed: {}",
            rel.display()
        );
        if current == change.before {
            continue;
        }
        ensure!(
            (legacy && change.before.is_some()) || (!legacy && current == change.after),
            "Restore conflict at {}. The current file differs from the recorded version.",
            rel.display()
        );
        if change.before.is_some() {
            if legacy && rel == Path::new("project.json") {
                let prior = read_json(&backup.join(&rel))?;
                let live = read_json(&root.join(&rel))?;
                for key in [
                    "workshopid",
                    "workshopId",
                    "workshopfileid",
                    "publishedfileid",
                    "projectid",
                ] {
                    ensure!(
                        prior.get(key) == live.get(key),
                        "Restore conflict: project identity changed ({key})."
                    );
                }
            }
            let destination = work.path().join(&rel);
            fs::create_dir_all(destination.parent().unwrap())?;
            fs::copy(backup.join(&rel), &destination)?;
            ensure!(
                fingerprint(work.path(), &rel)? == change.before,
                "Backup file changed."
            );
        }
        files.push(Change {
            path: rel,
            before: current,
            after: change.before,
        });
    }
    apply(root, work.path(), files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn locked_destination_rolls_back_replacements() -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("live");
        let stage = temp.path().join("stage");
        fs::create_dir(&root)?;
        fs::create_dir(&stage)?;
        for name in ["first", "locked"] {
            fs::write(root.join(name), b"original")?;
            fs::write(stage.join(name), b"changed")?;
        }
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(root.join("locked"))?;
        let result = commit(&root, &stage, vec!["first".into(), "locked".into()]);
        assert!(format!("{:#}", result.unwrap_err()).contains("Original files restored"));
        assert_eq!(fs::read(root.join("first"))?, b"original");
        assert_eq!(fs::read(root.join("locked"))?, b"original");
        assert_eq!(fs::read_dir(backup_directory(&root))?.count(), 0);
        drop(lock);
        Ok(())
    }

    #[test]
    fn bulk_dry_run_restore_and_undo_preserve_project_identity() -> Result<()> {
        let kit =
            Kit::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1"))?;
        let scratch = tempfile::tempdir()?;
        let a = scratch.path().join("first");
        let b = scratch.path().join("second");
        let bad = scratch.path().join("invalid");
        let prepare = |root: &Path| -> Result<_> {
            fs::create_dir(root)?;
            fs::create_dir(root.join("materials"))?;
            let project = new_scene(root, "Recovery fixture", 1920, 1080, "preview.jpg", false)?;
            install_generated(&project, &kit, &kit, false)?;
            let mut metadata = read_json(&project)?;
            metadata["workshopid"] = json!("12345678");
            metadata["foreign"] = json!({"retained":true});
            write_json(&project, &metadata)?;
            edit(
                &project,
                &kit,
                &Values::from_iter([("resonant_clock_size".into(), json!(45))]),
            )?;
            fs::write(root.join("unrelated.txt"), b"user asset")?;
            fs::remove_file(root.join("QUOTE-CREDITS.txt"))?;
            Ok(project)
        };
        let first = prepare(&a)?;
        let second = prepare(&b)?;
        fs::create_dir(&bad)?;
        let invalid = bad.join("project.json");
        fs::write(&invalid, b"{}")?;
        let original = fs::read(&first)?;
        let original_scene = fs::read(a.join("scene.json"))?;
        let cancel = AtomicBool::new(false);
        let results = [first.clone(), invalid.clone(), second.clone()]
            .map(|path| crate::project::plan_features(&path, &kit, &cancel, |_, _| ()));
        assert!(results[1].is_err());
        assert_eq!(fs::read(&first)?, original);
        assert!(!backup_directory(&a).exists());
        assert_eq!(
            results[0].as_ref().unwrap().retained["resonant_clock_size"],
            45
        );
        let [one, invalid_plan, two] = results;
        assert!(invalid_plan.is_err());
        let canceled = crate::project::plan_features(&first, &kit, &cancel, |_, _| ())?;
        cancel.store(true, Ordering::Relaxed);
        assert!(canceled.apply(&cancel).is_err());
        assert!(!backup_directory(&a).exists());
        cancel.store(false, Ordering::Relaxed);
        let first_backup = one?.apply(&cancel)?.unwrap();
        let second_backup = two?.apply(&cancel)?.unwrap();
        assert_ne!(first_backup, second_backup);
        let (projects, _) = library::discover(&BTreeSet::from([scratch.path().to_owned()]));
        assert!(
            projects
                .iter()
                .all(|row| !row.path.starts_with(backup_directory(&a)))
        );
        assert_eq!(fs::read(&invalid)?, b"{}");
        assert_eq!(read_json(&first)?["workshopid"], "12345678");
        assert_eq!(read_json(&first)?["foreign"]["retained"], true);
        let credit = a.join("QUOTE-CREDITS.txt");
        let credits = fs::read(&credit)?;
        let updated_scene = fs::read(a.join("scene.json"))?;
        let points = history(&first)?;
        assert_eq!(points.len(), 2);
        assert!(
            points
                .iter()
                .any(|point| point.legacy && point.path.ends_with(INITIAL))
        );
        let point = points
            .iter()
            .find(|point| point.path == first_backup)
            .unwrap();
        assert!(point.files.contains(&("QUOTE-CREDITS.txt".into(), "Added")));
        assert!(restore(&first, &second_backup).is_err());
        fs::write(&credit, b"changed by user")?;
        assert!(
            format!("{:#}", restore(&first, &first_backup).unwrap_err())
                .contains("Restore conflict")
        );
        assert_eq!(fs::read(a.join("scene.json"))?, updated_scene);
        fs::write(&credit, &credits)?;
        let undo = restore(&first, &first_backup)?.unwrap();
        assert_eq!(fs::read(&first)?, original);
        assert_eq!(fs::read(a.join("scene.json"))?, original_scene);
        assert_eq!(fs::read(a.join("unrelated.txt"))?, b"user asset");
        assert!(!credit.exists());
        restore(&first, &undo)?;
        assert_eq!(fs::read(a.join("scene.json"))?, updated_scene);
        assert_eq!(fs::read(credit)?, credits);
        Ok(())
    }
}
