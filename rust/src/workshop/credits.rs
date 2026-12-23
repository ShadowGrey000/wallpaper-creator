use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const GENERATED: &str = "ASSET-CREDITS.txt";
pub const RECORDS: &str = "asset-credits.json";
pub const ROOT_NOTICES: &[&str] = &[
    "LICENSE",
    "LICENSE.txt",
    "LICENSE.md",
    "CREDITS.txt",
    "NOTICE",
    "NOTICE.txt",
    "OFL.txt",
    "FONT-LICENSE.txt",
    "FONT-CREDITS.txt",
    "QUOTE-CREDITS.txt",
    GENERATED,
    RECORDS,
];

pub fn notice(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        "credit",
        "license",
        "licence",
        "copyright",
        "ofl.",
        "notice",
        "attribution",
    ]
    .iter()
    .any(|word| lower.contains(word))
}

// Staging only. A module merge must never replace a different existing notice.
pub fn copy_notices(root: &Path, stage: &Path) -> Result<()> {
    for &name in ROOT_NOTICES {
        if root.join(name).try_exists()? {
            let bytes = project::modules::bounded(root, name, 64 * 1024 * 1024)?;
            let dest = project::modules::package_path(stage, name)?;
            if dest.try_exists()? {
                let existing = fs::read(dest)?;
                // Scene exports append the actual quote source pages to this notice.
                ensure!(
                    existing == bytes
                        || (name == "QUOTE-CREDITS.txt" && existing.starts_with(&bytes)),
                    "Conflicting attribution files. Review both kits before merging."
                );
            } else {
                fs::File::create_new(dest)?.write_all(&bytes)?;
            }
        }
    }
    Ok(())
}

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Credit {
    pub source: String,
    pub creator: String,
    pub license: String,
    pub notice: String,
}

impl Credit {
    pub fn unknown(&self) -> bool {
        [&self.license, &self.creator, &self.source]
            .iter()
            .any(|v| {
                matches!(
                    v.trim().to_ascii_lowercase().as_str(),
                    "" | "unknown" | "unspecified" | "unverified" | "?"
                )
            })
    }
}

pub type Records = BTreeMap<String, Credit>;

#[derive(Default)]
pub struct Credits {
    pub entries: Records,
    pub notices: Vec<String>,
    pub additional: BTreeSet<String>,
}

fn ofl_for<'a>(name: &str, notices: &'a [String]) -> Option<&'a str> {
    let (parent, file) = name.rsplit_once('/').unwrap_or(("", name));
    let stem = file.split('.').next()?.to_ascii_lowercase();
    let mut matches = notices.iter().filter(|n| {
        let (dir, filename) = n.rsplit_once('/').unwrap_or(("", n.as_str()));
        if dir != parent {
            return false;
        }
        let lower = filename.to_ascii_lowercase();
        let Some(family) = lower.strip_suffix("ofl.txt") else {
            return false;
        };
        let family = family.trim_end_matches(['-', '_']);
        family.is_empty()
            || stem.starts_with(family)
            || (family == "noto-arabic" && stem.starts_with("noto") && stem.contains("arabic"))
    });
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

impl Credits {
    pub fn project(root: &Path) -> Result<Self> {
        let mut files = BTreeSet::new();
        project::library::walk(root, |path, meta| {
            if meta.is_file() {
                files.insert(
                    path.strip_prefix(root)?
                        .to_str()
                        .context("Invalid asset name")?
                        .replace('\\', "/"),
                );
            }
            Ok(())
        })?;
        Self::discover(root, &files, false)
    }

    pub fn discover(root: &Path, names: &BTreeSet<String>, preset: bool) -> Result<Self> {
        let tracked: Records = if names.contains(RECORDS) {
            serde_json::from_slice(&project::modules::bounded(root, RECORDS, 4 * 1024 * 1024)?)?
        } else {
            Records::new()
        };
        let mut credits = Self::default();
        for path in names {
            let name = if preset {
                path.strip_prefix("assets/").unwrap_or(path)
            } else {
                path
            };
            if name == RECORDS || name == GENERATED {
                continue;
            }
            let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
            if notice(name) && matches!(ext.as_str(), "txt" | "md" | "license" | "notice") {
                credits.notices.push(name.to_owned());
            } else if matches!(
                ext.as_str(),
                "ttf"
                    | "otf"
                    | "woff"
                    | "woff2"
                    | "jpg"
                    | "jpeg"
                    | "png"
                    | "webp"
                    | "gif"
                    | "mp3"
                    | "ogg"
                    | "flac"
                    | "wav"
                    | "mp4"
                    | "webm"
                    | "mov"
                    | "mkv"
                    | "avi"
                    | "tex"
            ) || tracked.contains_key(name)
            {
                credits.entries.insert(name.to_owned(), Credit::default());
            } else if (preset && path.starts_with("assets/")) || (!preset && name.contains('/')) {
                credits.additional.insert(name.to_owned());
            }
        }
        if names.contains("quotes.json") || (!preset && names.contains("QUOTE-CREDITS.txt")) {
            credits.entries.insert(
                "Quote library".into(),
                Credit {
                    source: "QUOTE-CREDITS.txt".into(),
                    notice: "See QUOTE-CREDITS.txt for the source notices.".into(),
                    ..Credit::default()
                },
            );
        }
        for (name, entry) in &mut credits.entries {
            if let Some(record) = tracked.get(name) {
                *entry = record.clone();
            } else if (name.to_ascii_lowercase().ends_with(".ttf")
                || name.to_ascii_lowercase().ends_with(".otf"))
                && let Some(file) = ofl_for(name, &credits.notices) {
                    let rel = if preset && names.contains(&format!("assets/{file}")) {
                        format!("assets/{file}")
                    } else {
                        file.to_owned()
                    };
                    let bytes = project::modules::bounded(root, &rel, 4 * 1024 * 1024)?;
                    let text = std::str::from_utf8(&bytes)?;
                    entry.notice = format!("See {file} for the full notice.");
                    entry.source = file.into();
                    if text.to_ascii_lowercase().contains("sil open font license")
                        && text.contains("1.1")
                    {
                        entry.license = "SIL Open Font License 1.1".into();
                    }
                }
        }
        Ok(credits)
    }

    pub fn apply(&mut self, saved: &Records) {
        for key in saved.keys() {
            if self.additional.remove(key) {
                self.entries.insert(key.clone(), saved[key].clone());
            }
        }
        for (key, entry) in &mut self.entries {
            if let Some(record) = saved.get(key) {
                *entry = record.clone();
            }
        }
    }

    pub fn unknown(&self) -> usize {
        self.entries
            .values()
            .filter(|credit| credit.unknown())
            .count()
    }

    pub fn render(&self) -> String {
        let mut out = String::new();
        for (name, entry) in &self.entries {
            out.push_str(name);
            if entry.unknown() {
                out.push_str("  [Rights need review]");
            }
            out.push('\n');
            for (label, text) in [
                ("Source", &entry.source),
                ("Creator", &entry.creator),
                ("License", &entry.license),
                ("Required notice", &entry.notice),
            ] {
                if !text.trim().is_empty() {
                    out.push_str(&format!("{label} — {text}\n"));
                }
            }
            out.push('\n');
        }
        if !self.notices.is_empty() {
            out.push_str("Included notices\n");
            for file in &self.notices {
                out.push_str(&format!("{file}\n"));
            }
        }
        out
    }

    pub fn preview(&self) -> String {
        if self
            .entries
            .keys()
            .chain(self.notices.iter())
            .any(|name| privacy::filename(name))
        {
            return "[redacted filename]".into();
        }
        privacy::masked(&self.render()).into()
    }

    pub fn save_copy(&self, path: &Path) -> Result<()> {
        let text = self.render();
        ensure!(
            self.preview() == text,
            "Review private credit fields first."
        );
        let mut file =
            tempfile::NamedTempFile::new_in(path.parent().context("Choose a destination.")?)?;
        file.write_all(text.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist_noclobber(path)?;
        Ok(())
    }
}
