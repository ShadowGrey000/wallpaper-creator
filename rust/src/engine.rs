use crate::{
    media,
    monitors::{self, Display, Target},
    project::{self, BuiltProject},
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
    thread,
    time::Duration,
};

fn is_engine(folder: &Path) -> bool {
    (folder.join("wallpaper64.exe").is_file() || folder.join("wallpaper32.exe").is_file())
        && folder.join("projects/myprojects").is_dir()
}

pub fn find(base: &Path) -> Option<PathBuf> {
    if let Some(folder) = base.ancestors().find(|folder| is_engine(folder)) {
        return Some(folder.into());
    }
    let mut steam = Vec::<PathBuf>::new();
    #[cfg(windows)]
    {
        use winreg::{RegKey, enums::HKEY_CURRENT_USER};
        if let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Valve\Steam")
            && let Ok(path) = key.get_value::<String, _>("SteamPath")
        {
            steam.push(path.into());
        }
    }
    if let Some(path) = env::var_os("ProgramFiles(x86)") {
        steam.push(PathBuf::from(path).join("Steam"));
    }
    for folder in steam.clone() {
        if let Ok(index) = fs::read_to_string(folder.join("steamapps/libraryfolders.vdf")) {
            for line in index.lines() {
                let mut fields = line.split('"');
                if fields.nth(1) == Some("path")
                    && let Some(path) = fields.nth(1)
                {
                    steam.push(path.replace(r"\\", r"\").into());
                }
            }
        }
    }
    steam
        .into_iter()
        .map(|folder| folder.join("steamapps/common/wallpaper_engine"))
        .find(|folder| is_engine(folder))
}

pub(crate) fn running(engine: &Path) -> Option<PathBuf> {
    let mut listing = media::command("tasklist.exe");
    listing.args(["/FO", "CSV", "/NH", "/FI", "IMAGENAME eq wallpaper*"]);
    let result = media::run(
        listing,
        &AtomicBool::new(false),
        Some(Duration::from_secs(3)),
        |_| {},
    )
    .ok()?;
    for filename in ["wallpaper64.exe", "wallpaper32.exe"] {
        if result.lines().any(|line| {
            line.split('"')
                .nth(1)
                .is_some_and(|name| name.eq_ignore_ascii_case(filename))
        }) {
            let path = engine.join(filename);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

#[derive(Clone, Default)]
pub struct Assignment {
    pub target: Target,
    pub displays: Vec<Display>,
}

pub fn assignment_report(results: Vec<(String, Result<()>)>) -> Result<String> {
    let failed = results.iter().any(|(_, result)| result.is_err());
    let message = results
        .into_iter()
        .map(|(label, result)| match result {
            Ok(()) => format!("{label} · Applied"),
            Err(error) => format!("{label} · {error:#}"),
        })
        .collect::<Vec<_>>()
        .join("\n");
    ensure!(!failed, "{message}");
    Ok(message)
}

impl Assignment {
    pub fn apply(
        &self,
        root: &Path,
        project: &BuiltProject,
        cancel: &AtomicBool,
    ) -> Result<Vec<(String, Result<()>)>> {
        if self.target == Target::Legacy {
            return Ok(vec![(
                "Wallpaper Engine monitor 0".into(),
                display(root, project, false, cancel),
            )]);
        }
        Ok(monitors::requested(&self.target, &self.displays)?
            .iter()
            .map(|display| {
                (
                    display.label(),
                    self.apply_to(root, project, display, cancel),
                )
            })
            .collect())
    }

    pub fn apply_to(
        &self,
        root: &Path,
        project: &BuiltProject,
        display: &Display,
        cancel: &AtomicBool,
    ) -> Result<()> {
        let resolve = || {
            let current = monitors::detect()?;
            monitors::resolve(&display.id, &current)?;
            ensure!(
                current == self.displays,
                "The desktop layout changed. Review the display selection and retry."
            );
            let config = project::read_json(&root.join("config.json"))?;
            engine_location(&config, &display.id, &current)
        };
        let (location, previous) = resolve()?;
        let verify = || {
            ensure!(
                resolve()?.0 == location,
                "The Wallpaper Engine location changed."
            );
            Ok(())
        };
        display_inner(
            root,
            project,
            false,
            ["-location", &location],
            Some((&verify, &previous)),
            cancel,
        )
    }
}

fn engine_location(config: &Value, id: &str, displays: &[Display]) -> Result<(String, PathBuf)> {
    let account = env::var("USERNAME").context("The Windows account name is unavailable.")?;
    let general = &config[account]["general"];
    let user = &general["user"];
    let desktop = &general["wallpaperconfig"];
    ensure!(
        user["monitordetection"].as_str() == Some("managed")
            && desktop["layout"].as_u64() == Some(0),
        "Wallpaper Engine must use managed monitor identification and a wallpaper per display."
    );
    let map = user["monitormap"]
        .as_object()
        .context("Wallpaper Engine saved no monitor mapping.")?;
    let normalize = |value: &str| value.replace('\\', "/").to_lowercase();
    let location = |id: &str| {
        let mut matches = map
            .iter()
            .filter(|(key, _)| normalize(key) == normalize(id));
        let (_, entry) = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        entry["location"].as_u64()
    };
    let index =
        location(id).context("Wallpaper Engine has no mapping for this Windows display.")?;
    ensure!(
        displays
            .iter()
            .filter(|display| location(&display.id) == Some(index))
            .count()
            == 1
            && displays
                .iter()
                .all(|display| display.stable() && location(&display.id).is_some()),
        "Wallpaper Engine’s saved locations do not identify the active displays uniquely."
    );
    let selector = format!("Monitor{index}");
    let previous = desktop["selectedwallpapers"][&selector]["file"]
        .as_str()
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .context("Wallpaper Engine has no saved wallpaper path for this location.")?;
    Ok((selector, previous))
}

/// Settings in the form that Wallpaper Engine's command line expects.
pub(crate) fn properties_argument(settings: &project::Values) -> Result<String> {
    let payload = serde_json::to_string(settings)?.replace(')', r"\u0029");
    Ok(format!("RAW~({payload})~END"))
}

pub fn display(
    root: &Path,
    project: &BuiltProject,
    preview: bool,
    cancel: &AtomicBool,
) -> Result<()> {
    display_inner(root, project, preview, ["-monitor", "0"], None, cancel)
}

fn display_inner(
    root: &Path,
    project: &BuiltProject,
    preview: bool,
    location: [&str; 2],
    verify: Option<(&dyn Fn() -> Result<()>, &Path)>,
    cancel: &AtomicBool,
) -> Result<()> {
    let mut executable = running(root);
    if executable.is_none() && verify.is_none() {
        open::that("steam://run/431960").context("Couldn’t open Wallpaper Engine from Steam.")?;
        for _ in 0..30 {
            ensure!(
                !cancel.load(std::sync::atomic::Ordering::Relaxed),
                "Canceled."
            );
            thread::sleep(Duration::from_secs(1));
            executable = running(root);
            if executable.is_some() {
                break;
            }
        }
    }
    let executable = executable
        .context("Wallpaper Engine hasn’t started. Open it from Steam, then try again.")?;
    let call = || -> Command {
        let mut command = media::command(&executable);
        command.current_dir(root).arg("-control");
        command
    };
    let mut show = call();
    show.args(["openWallpaper", "-file"]).arg(&project.path);
    let location = if preview {
        ["-location", "Wallpaper Creator Preview"]
    } else {
        location
    };
    if preview {
        let ratio = (840.0 / project.width.max(1) as f64).min(520.0 / project.height.max(1) as f64);
        show.args([
            "-playInWindow",
            location[1],
            "-width",
            &((project.width as f64 * ratio).round() as u32)
                .max(1)
                .to_string(),
            "-height",
            &((project.height as f64 * ratio).round() as u32)
                .max(1)
                .to_string(),
        ]);
    } else {
        show.args(location);
    }
    let metadata = project::read_json(&project.path)?;
    let scene = metadata["file"]
        .as_str()
        .and_then(|file| project.path.parent().map(|parent| parent.join(file)));
    let timeout = Some(Duration::from_secs(8));
    if let Some((verify, previous)) = verify {
        let mut get = call();
        get.arg("getWallpaper").args(location);
        let current = media::run(get, cancel, timeout, |_| {})?;
        let current = Path::new(current.trim().trim_matches('"'));
        ensure!(
            current.is_absolute() && project::same_folder(current, previous),
            "Wallpaper Engine did not confirm the saved wallpaper for this location. No assignment was sent."
        );
        verify()?;
    }
    media::run(show, cancel, timeout, |_| {})?;
    for _ in 0..4 {
        if let Some((verify, _)) = verify {
            verify()?;
        }
        let mut get = call();
        get.arg("getWallpaper").args(location);
        let current = media::run(get, cancel, timeout, |_| {})?;
        let current = Path::new(current.trim().trim_matches('"'));
        if project::same_folder(current, &project.path)
            || scene
                .as_ref()
                .is_some_and(|scene| project::same_folder(current, scene))
        {
            let properties = metadata
                .pointer("/general/properties")
                .and_then(Value::as_object)
                .context("Project settings are missing.")?;
            let settings = project::spec_values(properties);
            let mut apply = call();
            apply
                .args([
                    "applyProperties",
                    "-properties",
                    &properties_argument(&settings)?,
                ])
                .args(location);
            if let Some((verify, _)) = verify {
                verify()?;
            }
            media::run(apply, cancel, timeout, |_| {})?;
            return Ok(());
        }
        thread::sleep(Duration::from_millis(350));
    }
    anyhow::bail!("Wallpaper Engine did not confirm the project loaded.")
}
