//! Downloads with the curl that ships with Windows. Nothing here runs unless
//! the person asks for it, and no personal details are sent.
use crate::media;
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::Path,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

fn curl(max_bytes: u64, max_secs: u64) -> Result<Command> {
    let windows = std::env::var_os("SystemRoot").context("Missing Windows system directory.")?;
    let mut command = media::command(Path::new(&windows).join("System32/curl.exe"));
    command
        .args([
            "-q",
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--proto",
            "=https",
            "--connect-timeout",
            "15",
        ])
        .args(["--max-filesize", &max_bytes.to_string()])
        .args(["--max-time", &max_secs.to_string()]);
    Ok(command)
}

/// Saves a small file, such as a quote collection.
pub fn save(url: &str, path: &Path, max_bytes: u64, cancel: &AtomicBool) -> Result<()> {
    let mut command = curl(max_bytes, 120)?;
    command.arg("--output").arg(path).arg(url);
    media::run(command, cancel, Some(Duration::from_secs(125)), |_| {})?;
    Ok(())
}

/// Reads a short JSON answer.
pub fn json(url: &str, cancel: &AtomicBool) -> Result<serde_json::Value> {
    let folder = tempfile::tempdir()?;
    let file = folder.path().join("answer.json");
    let mut command = curl(4 * 1024 * 1024, 20)?;
    command.arg("--output").arg(&file).arg(url);
    media::run(command, cancel, Some(Duration::from_secs(25)), |_| {})
        .context("Couldn’t reach the service. Check your internet connection.")?;
    serde_json::from_slice(&fs::read(file)?).context("The service sent an unreadable answer.")
}

pub fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// A file with a known size and SHA-256, so a changed download is refused.
pub struct Pinned {
    pub url: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

impl Pinned {
    pub fn fetch(
        &self,
        path: &Path,
        cancel: &AtomicBool,
        mut report: impl FnMut(f32) + Send,
    ) -> Result<()> {
        let folder = path.parent().context("Invalid download folder.")?;
        fs::create_dir_all(folder)?;
        let part = tempfile::Builder::new()
            .prefix(".download-")
            .tempfile_in(folder)?
            .into_temp_path();
        let mut command = curl(self.bytes, 3600)?;
        command.arg("--output").arg(&part).arg(self.url);
        let finished = AtomicBool::new(false);
        let result = thread::scope(|scope| {
            scope.spawn(|| {
                while !finished.load(Ordering::Relaxed) {
                    let size = fs::metadata(&part).map_or(0, |data| data.len());
                    report(size as f32 / self.bytes as f32);
                    thread::sleep(Duration::from_millis(250));
                }
            });
            let result = media::run(command, cancel, None, |_| {});
            finished.store(true, Ordering::Relaxed);
            result
        });
        result.context("The download did not finish.")?;
        ensure!(
            sha256(&part)? == self.sha256,
            "The downloaded file does not match the expected one, so it was not used."
        );
        part.persist(path)?;
        Ok(())
    }
}

pub fn sha256(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut chunk = vec![0; 1 << 20];
    loop {
        let size = file.read(&mut chunk)?;
        if size == 0 {
            return Ok(format!("{:x}", hash.finalize()));
        }
        hash.update(&chunk[..size]);
    }
}
