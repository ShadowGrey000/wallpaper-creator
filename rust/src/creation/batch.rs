use super::*;
use crate::media::Fit;
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Serialize, Deserialize)]
pub struct Intake {
    pub path: PathBuf,
    key: PathBuf,
    fingerprint: Option<Fingerprint>,
    pub source: Result<Source, String>,
}

impl Intake {
    pub fn read(path: PathBuf, cancel: &AtomicBool) -> Self {
        let key = path.canonicalize().unwrap_or_else(|_| path.clone());
        let fingerprint = Fingerprint::read(&path).ok();
        let source = (|| {
            let source = media::probe(&path, cancel)?;
            ensure!(
                fingerprint.as_ref() == Some(&Fingerprint::read(&path)?),
                "Source changed while reading it. Relink the source."
            );
            let mut source = source;
            // Keep only probe metadata used by batch settings resolution.
            source.video.tags.retain(|tag, _| tag == "rotate");
            source
                .video
                .side_data_list
                .retain(|data| data.get("rotation").is_some());
            for audio in &mut source.audio {
                audio.tags.clear();
                audio.side_data_list.clear();
            }
            Ok(source)
        })()
        .map_err(|error: anyhow::Error| format!("{error:#}"));
        Self {
            path,
            key,
            fingerprint,
            source,
        }
    }

    pub fn validate_file(&self) -> Result<()> {
        let current = Fingerprint::read(&self.path)
            .context("Source is missing or unreadable. Relink the source.")?;
        ensure!(
            self.fingerprint.as_ref() == Some(&current),
            "Source changed since intake. Relink the source."
        );
        Ok(())
    }

    pub fn same_file(&self, other: &Self) -> bool {
        if cfg!(windows) {
            self.key
                .to_string_lossy()
                .eq_ignore_ascii_case(&other.key.to_string_lossy())
        } else {
            self.key == other.key
        }
    }
}

#[derive(PartialEq, Serialize, Deserialize)]
struct Fingerprint {
    bytes: u64,
    modified: std::time::SystemTime,
    samples: [u8; 32],
}

impl Fingerprint {
    fn read(path: &Path) -> Result<Self> {
        let mut file = std::fs::File::open(path)?;
        let metadata = file.metadata()?;
        ensure!(metadata.is_file(), "Source is not a file.");
        let bytes = metadata.len();
        let modified = metadata.modified()?;
        let mut hash = Sha256::new();
        const SAMPLE_BYTES: u64 = 16 * 1024;
        let mut sample = [0; SAMPLE_BYTES as usize];
        if bytes <= 3 * SAMPLE_BYTES {
            std::io::copy(&mut file, &mut hash)?;
        } else {
            for offset in [0, (bytes - SAMPLE_BYTES) / 2, bytes - SAMPLE_BYTES] {
                file.seek(SeekFrom::Start(offset))?;
                file.read_exact(&mut sample)?;
                hash.update(sample);
            }
        }
        let current = file.metadata()?;
        ensure!(
            current.len() == bytes && current.modified()? == modified,
            "Source changed while reading it. Relink the source."
        );
        Ok(Self {
            bytes,
            modified,
            samples: hash.finalize().into(),
        })
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Overrides {
    pub audio: Option<Audio>,
    pub start: Option<f64>,
    pub end: Option<f64>,
    pub thumbnail_mode: Option<ThumbnailMode>,
    pub thumbnail: Option<f64>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variant {
    pub width: u32,
    pub height: u32,
    pub fit: Fit,
}

impl Variant {
    pub fn validate(self) -> Result<()> {
        ensure!(
            [self.width, self.height]
                .into_iter()
                .all(|n| (16..=8192).contains(&n) && n % 2 == 0),
            "Use even dimensions between 16 and 8192 pixels."
        );
        Ok(())
    }

    pub fn upscales(self, source: &Source) -> bool {
        let (w, h) = source.video.display_size();
        if self.fit == Fit::Pad {
            self.width > w && self.height > h
        } else {
            self.width > w || self.height > h
        }
    }
}

pub struct Draft<'a> {
    pub item: &'a Intake,
    pub recipe: &'a Creation,
    pub overrides: &'a Overrides,
    pub variant: Option<Variant>,
    pub budget_mb: u32,
    pub sequence: u64,
}

pub struct Output {
    pub video: Encode,
    pub size: (u32, u32),
    pub video_budget: Option<u64>,
    pub work: Option<f64>,
    pub notes: Vec<&'static str>,
}

impl Draft<'_> {
    pub fn resolve(&self, hardware: &Hardware, template: &str) -> Result<Output> {
        let source = self
            .item
            .source
            .as_ref()
            .map_err(|message| anyhow::anyhow!("{message}"))?;
        let mut video = self.recipe.video.clone();
        let mut notes = Creation::adapt_encode(&mut video, source, hardware, String::new());
        let overrides = self.overrides;
        if let Some(audio) = overrides.audio {
            video.audio = audio;
        }
        if let Some(start) = overrides.start {
            video.start = Some(start);
        }
        if let Some(end) = overrides.end {
            video.end = Some(end);
        }
        if let Some(mode) = overrides.thumbnail_mode {
            video.thumbnail_mode = mode;
        }
        if let Some(time) = overrides.thumbnail {
            video.thumbnail = Some(time);
        }
        let trimmed = video.start.unwrap_or(0.0) != 0.0 || video.end.is_some();
        if let Some(variant) = self.variant {
            variant.validate()?;
            video.width = Some(variant.width);
            video.height = Some(variant.height);
            video.fit = variant.fit;
            video.upscale = None;
            if variant.upscales(source) {
                notes.push("Upscaling source");
            }
        }
        if video.codec == Codec::Copy && (self.variant.is_some() || trimmed) {
            video.codec = Codec::Auto;
            notes.push("Encoding to apply trim or resize");
        }
        if video.audio == Audio::Copy && trimmed && overrides.audio.is_none() {
            video.audio = Audio::Auto;
            notes.push("Encoding audio for trim");
        }
        Creation::adapt_thumbnail(&mut video, source, &mut notes);
        let mut video = video.prepared();
        let size = video.output_size(source);
        let stem = self
            .item
            .path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        video.title = expand_name(template, &stem, size, self.sequence)?;
        video.validate(source)?;
        let video_budget = (self.budget_mb > 0).then(|| u64::from(self.budget_mb) * 1_000_000);
        if let Some(estimate) = video.estimate_mb(source)
            && video_budget.is_some()
        {
            ensure!(
                estimate <= f64::from(self.budget_mb),
                "Estimated video size {estimate:.1} MB exceeds the {} MB budget.",
                self.budget_mb
            );
        }
        let fps = video.fps.or_else(|| source.video.fps()).unwrap_or(30.0);
        let work = video.clip_length(source).map(|seconds| {
            seconds * f64::from(size.0) * f64::from(size.1) / (1920.0 * 1080.0) * fps / 30.0
        });
        Ok(Output {
            video,
            size,
            video_budget,
            notes,
            work,
        })
    }
}

fn expand_name(template: &str, stem: &str, (w, h): (u32, u32), sequence: u64) -> Result<String> {
    let mut name = String::new();
    let mut rest = template;
    while let Some((before, token)) = rest.split_once('{') {
        ensure!(
            !before.contains('}'),
            "Unmatched brace in filename template."
        );
        name.push_str(before);
        let (token, after) = token
            .split_once('}')
            .context("Unmatched brace in filename template.")?;
        match token {
            "stem" => name.push_str(stem),
            "size" => name.push_str(&format!("{w}x{h}")),
            "seq" => name.push_str(&sequence.to_string()),
            _ => anyhow::bail!("Unknown filename token: {token}"),
        }
        rest = after;
    }
    ensure!(!rest.contains('}'), "Unmatched brace in filename template.");
    name.push_str(rest);
    let name: String = name
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(120)
        .collect();
    ensure!(!name.trim().is_empty(), "Enter a filename template.");
    Ok(name)
}

pub struct Destinations<'a> {
    root: &'a Path,
    used: BTreeSet<String>,
}

impl<'a> Destinations<'a> {
    pub fn new(root: &'a Path) -> Result<Self> {
        ensure!(root.is_dir(), "Choose an existing batch output folder.");
        Ok(Self {
            root,
            used: BTreeSet::new(),
        })
    }

    pub fn keep(&mut self, name: &str) {
        self.used.insert(name.to_owned());
    }

    pub fn reserve(&mut self, title: &str) -> Result<String> {
        let base = project::safe_name(title);
        // Keep the leaf within Windows and common UTF-8 filesystem component limits.
        let base: String = base.chars().take(60).collect();
        for n in 1..=1000 {
            let name = if n == 1 {
                base.clone()
            } else {
                format!("{base}-{n}")
            };
            if !self.used.contains(&name) && !self.root.join(&name).try_exists()? {
                self.used.insert(name.clone());
                return Ok(name);
            }
        }
        anyhow::bail!("Too many projects use this name.")
    }
}

pub struct Export {
    pub id: u64,
    pub input: PathBuf,
    pub destination: PathBuf,
    pub name: String,
    pub kit: Arc<Kit>,
    pub control: bool,
    pub values: Values,
    pub output: Output,
}

impl Export {
    pub fn run(self, cancel: &AtomicBool, report: impl FnMut(&str, f32)) -> Result<PathBuf> {
        ensure!(!cancel.load(Ordering::Relaxed), "Canceled.");
        let project = media::build_batch(
            &self.input,
            &self.destination,
            &self.kit,
            self.control,
            &self.output.video,
            &self.values,
            media::BatchOutput {
                name: &self.name,
                size: self.output.size,
                video_budget: self.output.video_budget,
            },
            cancel,
            report,
        )?;
        Ok(project.path)
    }
}
