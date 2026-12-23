//! Prepare existing Workshop items locally. Only Wallpaper Engine can upload.
pub mod credits;
pub mod privacy;
pub mod release;

use crate::{
    media,
    project::{self, BuiltProject, read_json, write_json},
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::Duration,
};

pub const VISIBILITY: [(&str, &str); 3] = [
    ("private", "Private"),
    ("friends", "Friends only"),
    ("public", "Public"),
];

fn workshop_id(value: &Value) -> Option<u64> {
    let id = match value {
        Value::String(s) if s.bytes().all(|b| b.is_ascii_digit()) && !s.starts_with('0') => {
            s.parse().ok()?
        }
        _ => value.as_u64()?,
    };
    (id != 0 && id != u64::MAX).then_some(id)
}

#[derive(Clone, PartialEq)]
pub struct Details {
    pub title: String,
    pub description: String,
    pub visibility: String,
    pub notes: String,
}

pub struct Draft {
    path: PathBuf,
    original: Value,
    notes_file: PathBuf,
    saved: Details,
    pub details: Details,
    pub preview: PathBuf,
    pub replacement: Option<PathBuf>,
}

impl Draft {
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn open(project: &BuiltProject, app: &Path) -> Result<Self> {
        let path = project.path.clone();
        let original = read_json(&path)?;
        project::scene_file(&path, &original)?;
        let notes_file =
            release::local_file(app, &path, workshop_id(&original["workshopid"]), ".txt");
        let notes = if notes_file.try_exists()? {
            fs::read_to_string(&notes_file)?
        } else {
            String::new()
        };
        let details = Details {
            title: original["title"].as_str().unwrap_or_default().into(),
            description: original["description"].as_str().unwrap_or_default().into(),
            visibility: original["visibility"].as_str().unwrap_or_default().into(),
            notes,
        };
        let preview = project.preview.clone();
        ensure!(
            original["preview"]
                .as_str()
                .is_none_or(|name| Some(name) == preview.file_name().and_then(|n| n.to_str())),
            "The preview changed. Reopen this project before editing its listing."
        );
        Ok(Self {
            path,
            original,
            notes_file,
            saved: details.clone(),
            details,
            preview,
            replacement: None,
        })
    }

    pub fn id(&self) -> Option<u64> {
        workshop_id(&self.original["workshopid"])
    }

    pub fn image(&self) -> &Path {
        self.replacement.as_deref().unwrap_or(&self.preview)
    }

    pub fn dirty(&self) -> bool {
        self.details != self.saved || self.replacement.is_some()
    }

    fn check_current(&self) -> Result<()> {
        ensure!(
            read_json(&self.path)? == self.original,
            "The project changed on disk. Reopen it to check the Workshop ID and details."
        );
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.details.title.trim().is_empty()
                && self.details.title.encode_utf16().count() <= 128,
            "Enter a title of up to 128 characters."
        );
        ensure!(
            VISIBILITY
                .iter()
                .any(|(key, _)| *key == self.details.visibility),
            "Choose a Workshop visibility."
        );
        Ok(())
    }

    pub fn ready(&self) -> Result<u64> {
        let id = self
            .id()
            .context("Open the original published project with a valid Workshop ID.")?;
        self.validate()?;
        ensure!(!self.dirty(), "Save your changes locally first.");
        self.check_current()?;
        ensure!(
            self.original
                .pointer("/general/properties")
                .and_then(Value::as_object)
                .is_none_or(|properties| {
                    properties.iter().all(|(key, spec)| {
                        project::clocks::shareable_key(key)
                            || spec["value"]
                                .as_str()
                                .is_none_or(|rows| rows.trim().is_empty())
                    })
                }),
            "This project contains local calendar events. Use an editor copy with the event rows removed for Workshop."
        );
        read_json(&project::scene_file(&self.path, &self.original)?)?;
        ensure!(
            self.original["preview"].is_string(),
            "Select a thumbnail first."
        );
        validate_image(&self.preview)?;
        Ok(id)
    }

    pub fn save(&mut self) -> Result<Option<PathBuf>> {
        self.validate()?;
        self.check_current()?;
        let mut next = self.original.clone();
        let d = &self.details;
        if d.title != self.saved.title {
            next["title"] = d.title.clone().into();
        }
        if d.description != self.saved.description {
            next["description"] = d.description.clone().into();
        }
        if d.visibility != self.saved.visibility {
            next["visibility"] = d.visibility.clone().into();
        }
        let folder = self.path.parent().context("Missing project folder.")?;
        let new_image = if let Some(path) = &self.replacement {
            let ext = validate_image(path)?;
            let mut file = tempfile::Builder::new()
                .prefix("workshop-")
                .suffix(&format!(".{ext}"))
                .tempfile_in(folder)?;
            std::io::copy(&mut fs::File::open(path)?, &mut file)?;
            file.as_file().sync_all()?;
            validate_image(file.path())?;
            next["preview"] = file
                .path()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .as_ref()
                .into();
            Some(file.into_temp_path())
        } else {
            None
        };

        if d.notes != self.saved.notes {
            let path = &self.notes_file;
            ensure!(
                if path.try_exists()? {
                    fs::read_to_string(path)? == self.saved.notes
                } else {
                    self.saved.notes.is_empty()
                },
                "The change notes changed on disk. Reopen the project before saving."
            );
            let parent = path.parent().unwrap();
            fs::create_dir_all(parent)?;
            let mut file = tempfile::NamedTempFile::new_in(parent)?;
            file.write_all(d.notes.as_bytes())?;
            file.as_file().sync_all()?;
            file.persist(path)?;
            self.saved.notes.clone_from(&d.notes);
        }
        let mut backup = None;
        if next != self.original {
            let backups = folder
                .parent()
                .context("No backup location.")?
                .join("Wallpaper Creator backups");
            ensure!(
                !project::same_folder(&backups, folder),
                "Choose a project outside the backups folder."
            );
            fs::create_dir_all(&backups)?;
            let dir = tempfile::Builder::new()
                .prefix("workshop-")
                .tempdir_in(backups)?;
            self.check_current()?;
            fs::copy(&self.path, dir.path().join("project.json"))?;
            backup = Some(dir.keep());
            // Only commit a reference to a file that has already been persisted.
            let image = new_image.map(|file| file.keep()).transpose()?;
            if let Err(error) = write_json(&self.path, &next) {
                if let Some(path) = image {
                    let _ = fs::remove_file(path);
                }
                return Err(error);
            }
            if let Some(image) = image {
                self.preview = image;
                self.replacement = None;
            }
            self.original = next;
        }
        self.saved = d.clone();
        Ok(backup)
    }
}

pub fn validate_image(path: &Path) -> Result<&'static str> {
    let length = path
        .metadata()
        .context("Select a readable thumbnail.")?
        .len();
    ensure!(
        (1..=1_048_576).contains(&length),
        "Thumbnail must be under 1 MB. Try Fit for Workshop."
    );
    let reader = image::ImageReader::open(path)?.with_guessed_format()?;
    let ext = match reader.format() {
        Some(image::ImageFormat::Gif) => "gif",
        Some(image::ImageFormat::Jpeg) => "jpg",
        _ => anyhow::bail!("Choose a JPEG or GIF, or use Fit for Workshop."),
    };
    let (w, h) = reader.into_dimensions()?;
    ensure!(
        w == h && (1..=256).contains(&w),
        "Use Fit for Workshop to make a square thumbnail up to 256 × 256."
    );
    image::open(path).context("The thumbnail is damaged.")?;
    Ok(ext)
}

pub struct Fitted {
    _dir: tempfile::TempDir,
    pub path: PathBuf,
}

pub fn fit(input: &Path, cancel: &AtomicBool) -> Result<Fitted> {
    let dir = tempfile::tempdir()?;
    let gif = input
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("gif"));
    let path = dir
        .path()
        .join(if gif { "preview.gif" } else { "preview.jpg" });
    for (size, fps) in [(256, 15), (192, 12), (128, 8)] {
        let crop = format!("crop=min(iw\\,ih):min(iw\\,ih),scale={size}:{size}:flags=lanczos");
        let mut cmd = media::ffmpeg();
        cmd.args(["-v", "error", "-nostdin", "-y"]);
        if gif {
            cmd.args(["-ignore_loop", "1"]);
        } else {
            cmd.args(["-f", "image2", "-pattern_type", "none"]);
        }
        cmd.arg("-i")
            .arg(input)
            .args(["-an", "-map_metadata", "-1"]);
        if gif {
            cmd.args(["-vf",&format!("fps={fps},{crop},split[a][b];[a]palettegen=max_colors=128[p];[b][p]paletteuse=dither=bayer"),"-loop","0"]);
        } else {
            cmd.args([
                "-vf",
                &format!("{crop}:out_range=full,format=yuvj420p"),
                "-color_range",
                "pc",
                "-frames:v",
                "1",
                "-q:v",
                "2",
                "-update",
                "1",
            ]);
        }
        cmd.arg(&path);
        media::run(cmd, cancel, Some(Duration::from_secs(30)), |_| {})?;
        if path.metadata()?.len() <= 1_048_576 {
            validate_image(&path)?;
            return Ok(Fitted { _dir: dir, path });
        }
    }
    anyhow::bail!("This GIF is still over 1 MB. Choose a shorter GIF or a still image.")
}

pub fn editor_status(line: &str) -> (&'static str, Option<f32>) {
    let fraction = line
        .strip_prefix("upload ")
        .and_then(|s| s.parse::<u8>().ok())
        .filter(|n| *n <= 100);
    if let Some(percent) = fraction {
        return (
            "Wallpaper Engine is uploading to Steam.",
            Some(percent as f32 / 100.),
        );
    }
    let text = match line {
        "select" => {
            "Select the saved project in Wallpaper Editor. If it’s already open, reload it first."
        }
        "menu" => "In Wallpaper Editor, choose Workshop → Share Wallpaper on Workshop.",
        "review" => "Review the listing and confirm Publish update in Wallpaper Editor when ready.",
        "wrong-item" => {
            "Warning! The editor indicates a new item. Close the dialog and check the original project."
        }
        "ambiguous" => {
            "Multiple editors share this title. Close the extra editor windows and try again."
        }
        "upload" => "Wallpaper Engine is uploading to Steam.",
        "complete" => {
            "Wallpaper Engine reported upload success. Steam may still review the update."
        }
        "error" => "Steam reported an upload error. See Wallpaper Editor for details.",
        _ => "Check progress in Wallpaper Editor. Automatic status is unavailable.",
    };
    (text, None)
}

pub fn handoff(
    root: &Path,
    title: &str,
    cancel: &AtomicBool,
    mut progress: impl FnMut(&str, Option<f32>),
) -> Result<String> {
    use std::sync::atomic::Ordering;
    // Open the browser normally. The openWallpaper CLI would apply the scene to a monitor.
    let running = crate::engine::running(root);
    if cancel.load(Ordering::Relaxed) {
        anyhow::bail!("Canceled.")
    }
    if let Some(exe) = running {
        std::process::Command::new(exe)
            .current_dir(root)
            .spawn()
            .context("Could not open Wallpaper Engine.")?;
    } else {
        open::that("steam://run/431960")
            .context("Could not launch Wallpaper Engine through Steam.")?;
    }
    progress(editor_status("select").0, None);
    let system = std::env::var_os("SystemRoot").context("Open Wallpaper Editor manually.")?;
    let mut cmd = media::command(
        PathBuf::from(system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
    );
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        include_str!("workshop_editor.ps1"),
    ])
    .env("WC_UI_EXE", root.join("bin/wallpaperui.exe"))
    .env("WC_EDITOR_TITLE", title);
    let mut last = "manual".to_owned();
    let result = media::run(cmd, cancel, Some(Duration::from_secs(900)), |line| {
        last = line.to_owned();
        let (message, fraction) = editor_status(line);
        progress(message, fraction);
    });
    if cancel.load(Ordering::Relaxed) {
        return Ok(
            "Stopped monitoring. Any upload in Wallpaper Engine continues separately.".into(),
        );
    }
    if result.is_err() {
        return Ok(editor_status("manual").0.into());
    }
    let message = editor_status(&last).0;
    ensure!(last == "complete", "{message}");
    Ok(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample(dir: &Path) -> Result<BuiltProject> {
        let folder = dir.join("project");
        fs::create_dir(&folder)?;
        let path = folder.join("project.json");
        let preview = folder.join("preview.jpg");
        image::RgbImage::new(192, 192).save(&preview)?;
        write_json(
            &path,
            &json!({
                "title":"Test","workshopid":"1234567890","description":"before","visibility":"private",
                "preview":"preview.jpg","file":"scene.json","type":"scene","tags":["Landscape"],
                "general":{"properties":{"test":true}},"version":2
            }),
        )?;
        write_json(&folder.join("scene.json"), &json!({"objects":[]}))?;
        Ok(BuiltProject {
            path,
            preview,
            title: "Test".into(),
            width: 320,
            height: 180,
        })
    }

    #[test]
    fn only_existing_decimal_ids_are_eligible() {
        assert_eq!(workshop_id(&json!(123)), Some(123));
        assert_eq!(
            workshop_id(&json!("12345678901234567890")),
            Some(12345678901234567890)
        );
        for v in [
            json!(null),
            json!(""),
            json!("-1"),
            json!(0),
            json!("0"),
            json!("0123"),
            json!("+1"),
            json!(1.5),
            json!("123?abc"),
            json!(u64::MAX),
        ] {
            assert_eq!(workshop_id(&v), None);
        }
    }

    #[test]
    fn stale_or_unlinked_projects_cannot_start_updates() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let project = sample(temp.path())?;
        let mut draft = Draft::open(&project, temp.path())?;
        assert_eq!(draft.ready()?, 1234567890);
        let mut newer = draft.original.clone();
        newer.as_object_mut().unwrap().remove("workshopid");
        write_json(&project.path, &newer)?;
        assert!(draft.ready().is_err());
        draft.details.title = "Try saving".into();
        assert!(draft.save().is_err());
        assert_eq!(read_json(&project.path)?, newer);
        assert!(Draft::open(&project, temp.path())?.ready().is_err());
        Ok(())
    }

    #[test]
    fn save_preserves_link_and_assets_and_keeps_notes_outside_project() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let p = sample(temp.path())?;
        let mut draft = Draft::open(&p, temp.path())?;
        let old = draft.original.clone();
        let image = fs::read(&p.preview)?;
        let other = temp.path().join("new.jpg");
        image::RgbImage::new(128, 128).save(&other)?;
        draft.details.title = "New title".into();
        draft.details.description = "New description".into();
        draft.details.visibility = "friends".into();
        draft.details.notes = "Updated features".into();
        draft.replacement = Some(other);
        assert!(draft.ready().is_err());
        let backup = draft.save()?.unwrap();
        assert_eq!(read_json(&backup.join("project.json"))?, old);
        assert_eq!(fs::read(&p.preview)?, image);
        assert_ne!(draft.preview, p.preview);
        assert_eq!(draft.ready()?, 1234567890);
        let on_disk = read_json(&p.path)?;
        for key in ["workshopid", "tags", "general", "file", "version"] {
            assert_eq!(on_disk[key], old[key]);
        }
        assert_eq!(on_disk["title"], "New title");
        assert_eq!(on_disk["description"], "New description");
        assert_eq!(on_disk["visibility"], "friends");
        assert!(!on_disk.to_string().contains("Updated features"));
        assert_eq!(
            fs::read_to_string(temp.path().join("workshop-notes/1234567890.txt"))?,
            "Updated features"
        );
        assert_eq!(draft.save()?, None);
        Ok(())
    }

    #[test]
    fn fit_preserves_original_and_creates_workshop_thumbnails() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cancel = AtomicBool::new(false);
        for ext in ["jpg", "gif"] {
            let path = dir.path().join(format!("wide.{ext}"));
            if ext == "gif" {
                let mut encoder = image::codecs::gif::GifEncoder::new(fs::File::create(&path)?);
                for color in [0, 255] {
                    encoder.encode_frame(image::Frame::from_parts(
                        image::RgbaImage::from_pixel(400, 200, image::Rgba([color, 5, 50, 255])),
                        0,
                        0,
                        image::Delay::from_numer_denom_ms(200, 1),
                    ))?;
                }
            } else {
                image::RgbImage::new(400, 200).save(&path)?;
            }
            assert!(validate_image(&path).is_err());
            let output = fit(&path, &cancel)?;
            assert_eq!(validate_image(&output.path)?, ext);
            assert_eq!(image::image_dimensions(&output.path)?, (256, 256));
            assert_eq!(image::image_dimensions(&path)?, (400, 200));
            if ext == "gif" {
                use image::AnimationDecoder;
                let data = std::io::BufReader::new(fs::File::open(output.path)?);
                assert!(
                    image::codecs::gif::GifDecoder::new(data)?
                        .into_frames()
                        .collect_frames()?
                        .len()
                        > 1
                );
            }
        }
        Ok(())
    }

    #[test]
    fn editor_reports_progress_only_when_observed() {
        assert_eq!(editor_status("upload 63").1, Some(0.63));
        assert_eq!(editor_status("upload 101").1, None);
        assert!(!editor_status("upload 100").0.contains("success"));
        assert!(editor_status("complete").0.contains("success"));
        assert!(editor_status("wrong-item").0.contains("Warning"));
    }

    #[cfg(windows)]
    #[test]
    fn editor_bridge_with_synthetic_controls() -> Result<()> {
        let mut cmd = media::command("powershell.exe");
        cmd.current_dir(env!("CARGO_MANIFEST_DIR")).args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("../tests/workshop-editor.ps1"),
        ]);
        let result = media::run(
            cmd,
            &AtomicBool::new(false),
            Some(Duration::from_secs(30)),
            |_| {},
        )?;
        assert!(result.contains("navigation restrictions passed"));
        Ok(())
    }
}
