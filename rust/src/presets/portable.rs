use super::*;
use crate::project::{clocks, modules};
use crate::workshop::{
    credits::{self, Credits},
    privacy::Report,
};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    io::{Read, Write},
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const MAX_FILES: usize = 2048;
const MAX_FILE: u64 = 64 * 1024 * 1024;
const MAX_TOTAL: u64 = 256 * 1024 * 1024;

fn private_key(key: &str) -> bool {
    let key = key
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    matches!(
        key.as_str(),
        "workshopid"
            | "workshopitemid"
            | "publishedfileid"
            | "publicationid"
            | "workshop"
            | "workshopnotes"
            | "workshopchangenotes"
            | "privatepublishingnotes"
            | "changenotes"
            | "sourcepath"
            | "projectpath"
            | "apikey"
            | "accesstoken"
            | "password"
            | "email"
            | "localsettings"
            | "recentfiles"
    )
}

pub fn absolute_string(text: &str) -> bool {
    let text = text.trim();
    let bytes = text.as_bytes();
    text.starts_with(['\\'])
        || (text.starts_with('/') && !text.starts_with("/*") && !text.starts_with("//"))
        || text.starts_with("//") && !text.contains(['\n', '\r'])
        || text.to_ascii_lowercase().starts_with("file:")
        || bytes.get(1) == Some(&b':')
            && bytes.first().is_some_and(u8::is_ascii_alphabetic)
            && bytes
                .get(2)
                .is_some_and(|byte| matches!(byte, b'/' | b'\\'))
}

fn sanitize(value: &mut Value) -> Result<()> {
    match value {
        Value::Object(map) => {
            map.retain(|key, value| {
                if !clocks::shareable_key(key) && value.get("type").is_some() {
                    let spec = value.as_object_mut().unwrap();
                    spec.retain(|field, _| {
                        matches!(
                            field.as_str(),
                            "type" | "text" | "index" | "order" | "condition" | "creatorFormat"
                        )
                    });
                    spec.insert("value".into(), json!(""));
                    true
                } else {
                    !private_key(key) && clocks::shareable_key(key)
                }
            });
            for value in map.values_mut() {
                sanitize(value)?;
            }
        }
        Value::Array(values) => {
            for value in values {
                sanitize(value)?;
            }
        }
        Value::String(text) => ensure!(
            !absolute_string(text),
            "Preset contains an absolute or machine-local path."
        ),
        _ => {}
    }
    Ok(())
}

fn package_names(root: &Path, data: &Value) -> Result<BTreeSet<String>> {
    let mut names = modules::inventory(data, true)?;
    if !root.join("modules.json").try_exists()? {
        names.remove("modules.json");
    }
    for &file in credits::ROOT_NOTICES {
        if root.join(file).try_exists()? {
            names.insert(file.into());
        }
    }
    names.retain(|name| !crate::advanced::is_excluded_advanced_file(name));
    Ok(names)
}

fn validate(root: &Path, names: &BTreeSet<String>) -> Result<Preset> {
    let file = root.join("preset.json");
    let kit = kit(&file)?.context("ZIP must contain a supported full kit preset.")?;
    kit.composition.ensure_writable()?;
    load(&file, kit.specs())?;
    ensure!(
        *names == package_names(root, &kit.data)?,
        "ZIP inventory does not match the preset."
    );
    for name in names {
        let bytes = modules::bounded(root, name, MAX_FILE)?;
        if name.ends_with(".json") || name.ends_with(".tex-json") {
            let value = modules::parsed(&bytes)?;
            let mut portable = value.clone();
            sanitize(&mut portable)?;
            ensure!(
                value == portable,
                "Private fields in portable preset file {name}."
            );
        }
    }
    if crate::quotes::enabled(&kit) {
        crate::quotes::read(&kit)?;
    }
    let metadata = project::read_json(&file)?;
    let name = metadata["name"]
        .as_str()
        .filter(|name| !name.trim().is_empty())
        .context("Missing preset name.")?;
    let preview = super::preview_image(&file, &metadata);
    Ok(Preset {
        path: file,
        name: name.into(),
        bundled: true,
        preview,
    })
}

fn account(count: usize, total: &mut u64, size: u64) -> Result<()> {
    ensure!(
        count <= MAX_FILES && size <= MAX_FILE && size <= MAX_TOTAL - *total,
        "Preset ZIP exceeds its file or expansion limits."
    );
    *total += size;
    Ok(())
}

type Files = std::collections::BTreeMap<String, Vec<u8>>;

// Restrict renames to whole path components. A private directory name may
// also be part of a public label, property key or shader identifier.
fn rewrite_paths(text: &str, replacements: &std::collections::BTreeMap<&str, String>) -> String {
    if replacements.is_empty() {
        return text.to_owned();
    }
    let mut result = String::new();
    let mut start = 0;
    for (end, ch) in text
        .char_indices()
        .filter(|(_, c)| matches!(c, '/' | '\\' | '"' | '\''))
    {
        let part = &text[start..end];
        result.push_str(replacements.get(part).map_or(part, String::as_str));
        result.push(ch);
        start = end + 1;
    }
    let part = &text[start..];
    result.push_str(replacements.get(part).map_or(part, String::as_str));
    result
}

pub struct Package {
    files: Files,
    pub credits: Credits,
    pub report: Report,
    source_report: Report,
    reviewed: Option<(Files, credits::Records)>,
    quote_rows: Vec<crate::quotes::Quote>,
    quote_prefs: crate::quotes::QuotePrefs,
    quote_selection: Option<crate::quotes::ExportSelection>,
    quote_preview: Option<crate::quotes::ExportPreview>,
}

impl Package {
    pub fn prepare(source: &Path, share_quotes: bool) -> Result<Self> {
        Self::prepare_with_quotes(
            source,
            share_quotes.then(crate::quotes::ExportSelection::public_default),
        )
    }

    pub fn prepare_with_quotes(
        source: &Path,
        quote_selection: Option<crate::quotes::ExportSelection>,
    ) -> Result<Self> {
        let share_quotes = quote_selection.is_some();
        let kit = kit(source)?.context("Choose a full kit preset.")?;
        kit.composition.ensure_writable()?;
        let root = &kit.root;
        let quote_rows = if share_quotes && crate::quotes::enabled(&kit) {
            crate::quotes::read(&kit).unwrap_or_default()
        } else {
            Vec::new()
        };
        let quote_prefs = crate::quotes::read_prefs(&kit);
        let quote_preview = quote_selection
            .as_ref()
            .filter(|_| !quote_rows.is_empty())
            .map(|sel| crate::quotes::filter_rows(&quote_rows, Some(&quote_prefs), sel));
        let mut settings = modules::parsed(&modules::bounded(root, "settings.json", MAX_FILE)?)?;
        if !share_quotes {
            settings.as_object_mut().unwrap().remove("quoteLibrary");
        }
        let names = package_names(root, &settings)?;
        let credits = Credits::discover(root, &names, true)?;
        let mut files = std::collections::BTreeMap::new();
        let mut total = 0;
        for name in &names {
            let bytes = match name.as_str() {
                "settings.json" => serde_json::to_vec(&settings)?,
                "preset.json" if !root.join(name).try_exists()? => {
                    serde_json::to_vec(&json!({"format": FORMAT,"version":2,
                    "name":root.file_name().unwrap_or_default().to_string_lossy(),
                    "settings": project::spec_values(kit.specs())}))?
                }
                _ => modules::bounded(root, name, MAX_FILE)?,
            };
            account(names.len(), &mut total, bytes.len() as u64)?;
            files.insert(name.clone(), bytes);
        }
        // Preserve separately edited notices even if a prior export generated them.
        if let Some(old) = files.remove(credits::GENERATED)
            && old != credits.render().as_bytes()
        {
            let existing = files.entry("CREDITS.txt".to_owned()).or_default();
            if !existing.is_empty() {
                existing.push(b'\n');
            }
            existing.extend(old);
        }
        files.remove(credits::RECORDS);
        let mut report = Report::default();
        for (name, bytes) in &files {
            report.text("Filename", name);
            report.asset(name, bytes, false)?;
        }
        let mut package = Self {
            files,
            credits,
            report: Report::default(),
            source_report: report,
            reviewed: None,
            quote_rows,
            quote_prefs,
            quote_selection,
            quote_preview,
        };
        package.scan();
        Ok(package)
    }

    pub fn quote_selection(&self) -> Option<&crate::quotes::ExportSelection> {
        self.quote_selection.as_ref()
    }

    pub fn quote_preview(&self) -> Option<&crate::quotes::ExportPreview> {
        self.quote_preview.as_ref()
    }

    pub fn set_quote_selection(&mut self, selection: crate::quotes::ExportSelection) {
        if !self.quote_rows.is_empty() {
            self.quote_preview = Some(crate::quotes::filter_rows(
                &self.quote_rows,
                Some(&self.quote_prefs),
                &selection,
            ));
        }
        self.quote_selection = Some(selection);
        self.scan();
    }

    pub fn scan(&mut self) {
        self.reviewed = None;
        self.report = self.source_report.clone();
        self.report.text("Credits", &self.credits.render());
    }

    pub fn ready(&self) -> bool {
        self.reviewed
            .as_ref()
            .is_some_and(|(_, records)| records == &self.credits.entries)
    }

    pub fn rebuild(&mut self) -> Result<()> {
        self.reviewed = None;
        let stage = tempfile::tempdir()?;
        let mut reviewed = Files::new();
        let mut names = BTreeSet::new();
        let mut total = 0;
        let mut report = Report::default();
        let mut removed = Report::default();
        let mut replacements = std::collections::BTreeMap::new();
        // Rename only in the stage and rewrite references in the kit and manifest.
        for name in self.files.keys().filter_map(|n| n.strip_prefix("assets/")) {
            for part in name.split('/') {
                if crate::workshop::privacy::filename(part) && !replacements.contains_key(part) {
                    let suffix = part
                        .rsplit_once('.')
                        .map(|(_, ext)| format!(".{ext}"))
                        .unwrap_or_default();
                    replacements.insert(part, format!("shared-{}{suffix}", replacements.len() + 1));
                }
            }
        }
        let rewrite = |s: &str| rewrite_paths(s, &replacements);
        let mut records: Value =
            serde_json::from_str(&rewrite(&serde_json::to_string(&self.credits.entries)?))?;
        removed.json("Credits", &mut records, true);
        let filtered = Credits {
            entries: serde_json::from_value(records)?,
            notices: self.credits.notices.iter().map(|n| rewrite(n)).collect(),
            ..Default::default()
        };
        let mut generated = std::collections::BTreeMap::from([
            (
                credits::GENERATED.to_owned(),
                filtered.render().into_bytes(),
            ),
            (
                credits::RECORDS.to_owned(),
                serde_json::to_vec_pretty(&filtered.entries)?,
            ),
        ]);
        if let Some(bytes) = self.files.get("quotes.json") {
            let filtered_bytes = if let Some(selection) = &self.quote_selection {
                let preview = crate::quotes::filter_rows(
                    &self.quote_rows,
                    Some(&self.quote_prefs),
                    selection,
                );
                self.quote_preview = Some(preview.clone());
                serde_json::to_vec(&preview.quotes)?
            } else {
                bytes.clone()
            };
            let quotes = removed
                .asset("quotes.json", &filtered_bytes, true)?
                .context("Missing library")?;
            if modules::parsed(&quotes)?
                .as_array()
                .context("Invalid quote library")?
                .is_empty()
            {
                let mut settings = modules::parsed(&self.files["settings.json"])?;
                settings.as_object_mut().unwrap().remove("quoteLibrary");
                generated.insert("settings.json".into(), serde_json::to_vec(&settings)?);
            } else {
                generated.insert("quotes.json".into(), quotes);
            }
        }
        for (key, source) in self
            .files
            .iter()
            .filter(|(k, _)| k.as_str() != "quotes.json" && !generated.contains_key(*k))
            .chain(&generated)
        {
            let name = rewrite(key);
            let mut bytes = source.clone();
            if !replacements.is_empty()
                && !credits::notice(key)
                && key != "quotes.json"
                && [".json", ".tex-json", ".js", ".frag", ".vert"]
                    .iter()
                    .any(|ext| key.ends_with(ext))
                && let Ok(text) = std::str::from_utf8(source)
            {
                bytes = rewrite(text).into_bytes();
            }
            if !credits::notice(key)
                && key != "quotes.json"
                && let Some(clean) = removed.asset(&name, &bytes, true)?
            {
                bytes = clean;
            }
            if name.ends_with(".json") || name.ends_with(".tex-json") {
                let mut data = modules::parsed(&bytes)?;
                sanitize(&mut data)?;
                bytes = serde_json::to_vec(&data)?;
            }
            report.text("Filename", &name);
            report.asset(&name, &bytes, false)?;
            ensure!(
                names.insert(name.clone()),
                "A renamed asset conflicts with another filename."
            );
            account(names.len(), &mut total, bytes.len() as u64)?;
            let dest = modules::package_path(stage.path(), &name)?;
            fs::create_dir_all(dest.parent().unwrap())?;
            fs::File::create_new(dest)?.write_all(&bytes)?;
            reviewed.insert(name, bytes);
        }
        self.report = report;
        ensure!(
            self.report.0.is_empty(),
            "Private data remains in protected text. Review the source before sharing."
        );
        fs::create_dir_all(stage.path().join("assets"))?;
        validate(stage.path(), &names)?;
        self.reviewed = Some((reviewed, self.credits.entries.clone()));
        Ok(())
    }

    pub fn write(&self, target: &Path) -> Result<()> {
        ensure!(self.ready(), "Review this package before exporting.");
        let (files, _) = self.reviewed.as_ref().unwrap();
        let output =
            tempfile::NamedTempFile::new_in(target.parent().context("Choose a ZIP destination")?)?;
        let mut zip = ZipWriter::new(output);
        for (name, bytes) in files {
            zip.start_file(
                name,
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
            )?;
            zip.write_all(bytes)?;
        }
        let output = zip.finish()?;
        output.as_file().sync_all()?;
        output
            .persist_noclobber(target)
            .context("Saving portable preset ZIP")?;
        Ok(())
    }
}

#[cfg(test)]
fn export_zip(source: &Path, target: &Path, share_quotes: bool) -> Result<()> {
    let mut package = Package::prepare(source, share_quotes)?;
    package
        .rebuild()
        .map_err(|error| anyhow::anyhow!("{error} {:?}", package.report))?;
    package.write(target)
}

pub fn import_zip(source: &Path, folder: &Path) -> Result<Preset> {
    let input = fs::File::open(source)?;
    ensure!(
        input.metadata()?.len() <= MAX_TOTAL,
        "Preset ZIP is too large."
    );
    let mut zip = ZipArchive::new(input)?;
    let count = zip.len();
    ensure!(count <= MAX_FILES, "Too many ZIP members.");
    zip.validate_header_consistency()?;
    fs::create_dir_all(folder)?;
    let stage = tempfile::Builder::new()
        .prefix(".preset-zip-")
        .tempdir_in(folder)?;
    let root = stage.path().join("kit");
    fs::create_dir(&root)?;
    let mut names = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut total = 0;
    // Inspect the complete directory first, including entries shadowed by case aliases.
    for index in 0..zip.len() {
        let file = zip.by_index(index)?;
        let name = std::str::from_utf8(file.name_raw())?;
        ensure!(
            !file.encrypted()
                && !file.is_dir()
                && !file.is_symlink()
                && file
                    .unix_mode()
                    .is_none_or(|mode| matches!(mode & 0o170000, 0 | 0o100000)),
            "Unsupported ZIP member type: {name}"
        );
        modules::package_path(&root, name)?;
        ensure!(
            seen.insert(name.to_lowercase()),
            "Duplicate ZIP destination: {name}"
        );
        names.insert(name.to_owned());
        account(count, &mut total, file.size())?;
    }
    for index in 0..zip.len() {
        let mut file = zip.by_index(index)?;
        let name = std::str::from_utf8(file.name_raw())?.to_owned();
        let size = file.size();
        let path = modules::package_path(&root, &name)?;
        fs::create_dir_all(path.parent().unwrap())?;
        let mut data = Vec::new();
        (&mut file).take(size + 1).read_to_end(&mut data)?;
        ensure!(
            data.len() as u64 == size,
            "Incorrect expanded size for {name}"
        );
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        output.write_all(&data)?;
    }
    fs::create_dir_all(root.join("assets"))?;
    let mut preset = validate(&root, &names)?;
    preset.path = project::publish(&root, folder, &preset.name)?.join("preset.json");
    Ok(preset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_retains_kit_credits_and_redacts_local_data() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let original = Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1");
        let source = temp.path().join("source");
        fs::create_dir(&source)?;
        let kit_source = kit(&original)?.unwrap();
        kit_source.copy_to(&source)?;
        fs::copy(original.join("preset.json"), source.join("preset.json"))?;
        let file = source.join("preset.json");
        let mut preset = project::read_json(&file)?;
        preset["workshopid"] = json!("private-listing");
        preset["settings"]["resonant_local_events_rows"] = json!("private-event");
        project::write_json(&file, &preset)?;
        let mut quotes = project::read_json(&source.join("quotes.json"))?;
        quotes
            .as_array_mut()
            .unwrap()
            .push(json!({"source":"imported","en":"private-quote"}));
        project::write_json(&source.join("quotes.json"), &quotes)?;
        fs::write(source.join("LICENSE.txt"), b"License fixture")?;
        fs::write(source.join("project-library.json"), b"private-library")?;
        let archive = temp.path().join("preset.zip");
        export_zip(&source, &archive, true)?;
        fs::rename(&source, temp.path().join("disconnected"))?;
        let imported = import_zip(&archive, &temp.path().join("presets"))?;
        let opened = kit(&imported.path)?.unwrap();
        assert_eq!(opened.composition.selected, kit_source.composition.selected);
        assert_eq!(opened.data["version"], kit_source.data["version"]);
        assert_eq!(opened.data["assets"], kit_source.data["assets"]);
        assert_eq!(opened.specs()["resonant_local_events_rows"]["value"], "");
        assert_eq!(
            fs::read(opened.root.join("LICENSE.txt"))?,
            b"License fixture"
        );
        assert_eq!(
            fs::read(opened.root.join("QUOTE-CREDITS.txt"))?,
            fs::read(original.join("QUOTE-CREDITS.txt"))?
        );
        assert!(!opened.root.join("project-library.json").exists());
        let saved = fs::read_to_string(imported.path)?;
        assert!(!saved.contains("private-event") && !saved.contains("private-listing"));
        assert!(
            !crate::quotes::read(&opened)?
                .iter()
                .any(|quote| quote.en == "private-quote")
        );
        Ok(())
    }

    #[test]
    fn excludes_guide17_timed_lyrics_and_private_keys_by_default() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let original = Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1");
        let source = temp.path().join("source");
        fs::create_dir(&source)?;
        let kit_source = kit(&original)?.unwrap();
        kit_source.copy_to(&source)?;
        fs::copy(original.join("preset.json"), source.join("preset.json"))?;
        fs::create_dir_all(source.join("lyrics"))?;
        fs::write(
            source.join("lyrics/demo.lrc"),
            b"[00:00.00]Synthetic timed lyric line\n",
        )?;
        let file = source.join("preset.json");
        let mut preset = project::read_json(&file)?;
        preset["settings"]["resonant_lyrics_path"] = json!("lyrics/demo.lrc");
        preset["settings"]["resonant_weather_api_key"] = json!("synthetic_weather_key");
        preset["settings"]["resonant_shortcut_allowlist"] = json!("notes");
        project::write_json(&file, &preset)?;

        let archive = temp.path().join("preset.zip");
        export_zip(&source, &archive, true)?;
        let imported = import_zip(&archive, &temp.path().join("presets"))?;
        let opened = kit(&imported.path)?.unwrap();
        assert!(!opened.root.join("lyrics/demo.lrc").exists());
        let saved = fs::read_to_string(imported.path)?;
        assert!(!saved.contains("resonant_lyrics_path"));
        assert!(!saved.contains("resonant_weather_api_key"));
        assert!(!saved.contains("resonant_shortcut_allowlist"));
        Ok(())
    }

    #[test]
    fn malformed_zip_never_publishes_or_writes_outside_stage() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dest = temp.path().join("presets");
        let archive = temp.path().join("malformed.zip");
        for case in [
            "traversal",
            "absolute",
            "case collision",
            "duplicate",
            "link",
            "expansion",
        ] {
            let mut writer = ZipWriter::new(fs::File::create(&archive)?);
            let options = SimpleFileOptions::default();
            match case {
                "traversal" | "absolute" => {
                    let name = if case == "traversal" {
                        "../escaped"
                    } else {
                        "/escaped"
                    };
                    writer.start_file(name, options)?;
                    writer.write_all(b"no")?;
                }
                "case collision" => {
                    writer.start_file("preset.json", options)?;
                    writer.start_file("Preset.json", options)?;
                }
                "duplicate" => {
                    writer.start_file("preset.json", options)?;
                    writer.start_file("prese2.json", options)?;
                }
                "link" => writer.add_symlink("assets/file", "../../escaped", options)?,
                "expansion" => {
                    writer.start_file(
                        "assets/large.txt",
                        options.compression_method(zip::CompressionMethod::Deflated),
                    )?;
                    let block = vec![0; 1024 * 1024];
                    for _ in 0..65 {
                        writer.write_all(&block)?;
                    }
                }
                _ => unreachable!(),
            }
            drop(writer.finish()?);
            if case == "duplicate" {
                let mut bytes = fs::read(&archive)?;
                for offset in 0..=bytes.len() - b"prese2.json".len() {
                    if bytes[offset..].starts_with(b"prese2.json") {
                        bytes[offset..offset + b"preset.json".len()]
                            .copy_from_slice(b"preset.json");
                    }
                }
                fs::write(&archive, bytes)?;
            }
            let error = import_zip(&archive, &dest).unwrap_err();
            let message = format!("{error:#}").to_lowercase();
            assert!(
                match case {
                    "traversal" | "absolute" => message.contains("path"),
                    "duplicate" | "case collision" => message.contains("duplicate"),
                    "link" => message.contains("type"),
                    "expansion" => message.contains("limit"),
                    _ => false,
                },
                "{case}: {message}"
            );
            assert!(!temp.path().join("escaped").exists());
            assert!(!dest.exists() || fs::read_dir(&dest)?.count() == 0);
        }
        Ok(())
    }
}
