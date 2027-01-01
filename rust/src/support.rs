//! Crash and error log, diagnostics for bug reports, and the update check.
use crate::{media, net};
use anyhow::{Context, Result};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const RELEASE: &str =
    "https://api.github.com/repos/ShadowGrey000/wallpaper-creator/releases/latest";
const DOWNLOADS: &str = "https://github.com/ShadowGrey000/wallpaper-creator/releases/";
const LOG_LIMIT: u64 = 256 * 1024;

/// The app's own folder for preferences, logs, caches and optional downloads.
pub fn data_folder() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_DATA_HOME"))
        .map(|root| PathBuf::from(root).join("Wallpaper Creator"))
}

fn log_file() -> Option<PathBuf> {
    Some(data_folder()?.join("logs").join("wallpaper-creator.log"))
}

/// Hides the Windows account name, which is part of most paths.
fn redact(text: &str) -> String {
    let mut text = text.to_owned();
    if let Ok(home) = std::env::var("USERPROFILE")
        && home.len() > 3
    {
        for form in [home.clone(), home.replace('\\', "/"), home.replace('\\', "\\\\")] {
            text = replace_ignoring_case(&text, &form, "%USERPROFILE%");
        }
    }
    text
}

fn replace_ignoring_case(text: &str, from: &str, to: &str) -> String {
    regex::RegexBuilder::new(&regex::escape(from))
        .case_insensitive(true)
        .build()
        .map_or_else(|_| text.to_owned(), |re| re.replace_all(text, to).into_owned())
}

fn timestamp() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    let (days, rest) = ((seconds / 86400) as i64, seconds % 86400);
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{:02} {:02}:{:02}:{:02}Z",
        doy - (153 * mp + 2) / 5 + 1,
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

fn append(path: &Path, kind: &str, message: &str) -> Result<()> {
    fs::create_dir_all(path.parent().context("Missing log folder")?)?;
    if fs::metadata(path).is_ok_and(|data| data.len() > LOG_LIMIT) {
        fs::rename(path, path.with_extension("old.log"))?;
    }
    let mut file = fs::OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{} {kind} {}", timestamp(), redact(message))?;
    Ok(())
}

/// Logging must never get in the way, so a full or read-only disk is ignored.
pub fn log(kind: &str, message: &str) {
    if cfg!(not(test))
        && let Some(path) = log_file()
    {
        let _ = append(&path, kind, message);
    }
}

/// Writes crashes to the log before Windows closes the app.
pub fn record_crashes() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        log(
            "CRASH",
            &format!(
                "Wallpaper Creator {} on thread {}: {info}",
                env!("CARGO_PKG_VERSION"),
                thread.name().unwrap_or("worker")
            ),
        );
        previous(info);
    }));
}

pub fn logs_folder() -> Option<PathBuf> {
    log_file()?.parent().map(Path::to_owned)
}

fn first_line(program: std::process::Command) -> Option<String> {
    media::run(program, &AtomicBool::new(false), Some(Duration::from_secs(10)), |_| {})
        .ok()?
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

/// Facts that help to solve a problem. No file names beyond those in the log.
pub fn diagnostics(engine: Option<&Path>, status: Option<&str>) -> String {
    let mut ffmpeg = media::ffmpeg();
    ffmpeg.arg("-version");
    let mut windows = media::command("cmd.exe");
    windows.args(["/d", "/c", "ver"]);
    let encoders = media::detect(&AtomicBool::new(false)).map_or_else(
        |error| format!("unknown ({error:#})"),
        |found| {
            use media::Choice;
            let names: Vec<_> = found.keys().map(|device| device.label()).collect();
            if names.is_empty() { "none".into() } else { names.join(", ") }
        },
    );
    let mut lines = vec![
        format!("Wallpaper Creator {}", env!("CARGO_PKG_VERSION")),
        format!("Windows: {}", first_line(windows).unwrap_or_else(|| "unknown".into())),
        format!("FFmpeg: {}", first_line(ffmpeg).unwrap_or_else(|| "not found".into())),
        format!("Hardware encoders: {encoders}"),
        format!("Wallpaper Engine: {}", if engine.is_some() { "found" } else { "not found" }),
    ];
    if let Some(status) = status {
        lines.push(format!("Last error: {status}"));
    }
    if let Some(log) = log_file().and_then(|path| fs::read_to_string(path).ok()) {
        let tail: Vec<_> = log.lines().rev().take(40).collect();
        if !tail.is_empty() {
            lines.push("Recent log:".into());
            lines.extend(tail.into_iter().rev().map(str::to_owned));
        }
    }
    redact(&lines.join("\n"))
}

pub struct Release {
    pub version: String,
    pub page: String,
}

fn parts(version: &str) -> Option<[u64; 3]> {
    let core = version.trim().trim_start_matches(['v', 'V']);
    let core = core.split(['-', '+']).next()?;
    let mut numbers = core.split('.').map(|part| part.parse().ok());
    let found = [numbers.next()??, numbers.next()??, numbers.next()??];
    numbers.next().is_none().then_some(found)
}

pub fn newer(latest: &str, current: &str) -> bool {
    matches!((parts(latest), parts(current)), (Some(a), Some(b)) if a > b)
}

/// Asks GitHub for the newest release. Returns it only if it is newer.
pub fn check_for_update(cancel: &AtomicBool) -> Result<Option<Release>> {
    let answer = net::json(RELEASE, cancel)?;
    let version = answer["tag_name"]
        .as_str()
        .context("GitHub did not name a release.")?
        .to_owned();
    let page = answer["html_url"]
        .as_str()
        .filter(|page| page.starts_with(DOWNLOADS))
        .unwrap_or(DOWNLOADS)
        .to_owned();
    Ok(newer(&version, env!("CARGO_PKG_VERSION")).then_some(Release { version, page }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs the internet"]
    fn github_still_answers_the_update_check() -> Result<()> {
        if let Some(release) = check_for_update(&AtomicBool::new(false))? {
            assert!(release.page.starts_with(DOWNLOADS));
        }
        Ok(())
    }

    #[test]
    fn only_a_higher_version_counts_as_an_update() {
        assert!(newer("v1.10.0", "1.9.9"));
        assert!(newer("2.0.0", "v1.99.99"));
        assert!(!newer("v1.0.0", "1.0.0"));
        assert!(!newer("v0.9.0", "1.0.0"));
        assert!(!newer("nightly", "1.0.0"));
        assert!(!newer("v1.1", "1.0.0"));
    }

    #[test]
    fn log_lines_are_dated_rotated_and_hide_the_account_folder() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("logs/app.log");
        let home = std::env::var("USERPROFILE").unwrap_or_else(|_| r"C:\nobody".into());
        append(&path, "ERROR", &format!("Missing {}\\clip.mp4", home.to_uppercase()))?;
        let text = fs::read_to_string(&path)?;
        assert!(text.starts_with("20") && text.contains("Z ERROR Missing "));
        if std::env::var_os("USERPROFILE").is_some() {
            assert!(text.contains(r"%USERPROFILE%\clip.mp4"), "{text}");
        }
        fs::write(&path, vec![b'x'; LOG_LIMIT as usize + 1])?;
        append(&path, "ERROR", "next")?;
        assert!(fs::metadata(&path)?.len() < 100);
        assert!(path.with_extension("old.log").is_file());
        Ok(())
    }
}
