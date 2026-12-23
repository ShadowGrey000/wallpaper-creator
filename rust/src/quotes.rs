use crate::{media, project::Kit};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs::{self, File},
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

const WIKI: &str =
    "https://huggingface.co/datasets/Zaneoiji/inneratlas-wikiquote/resolve/main/quotes_en.jsonl.gz";
const SAGIUS: &str =
    "https://raw.githubusercontent.com/gmalmeida/philosopher-quotes/main/data/quotes-en.jsonl";
const MAX_QUOTES: usize = 30000;
pub(crate) const MARKER: &str = "/*CREATOR_QUOTES*/''";
pub const LOCAL_PREFS_FILE: &str = "quote-prefs.local.json";
pub const PUBLIC_SOURCES: [&str; 3] = ["original", "wikiquote", "sagius"];
const CATEGORIES: [&str; 8] = [
    "general",
    "wisdom",
    "philosophy",
    "love",
    "sadness",
    "motivation",
    "nature",
    "dark",
];

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Serialize, Deserialize, Debug, Default, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct Quote {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub en: String,
    pub ar: String,
    pub author: String,
    pub category: String,
    pub source: String,
    pub link: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub private: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collections: Vec<String>,
}

#[derive(Serialize, Deserialize, Debug, Default, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct QuotePrefs {
    pub favorites: BTreeSet<String>,
    pub exclusions: BTreeSet<String>,
    pub collections: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportSelection {
    pub sources: BTreeSet<String>,
    pub collections: BTreeSet<String>,
    pub include_imported: bool,
    pub include_private: bool,
}

impl Default for ExportSelection {
    fn default() -> Self {
        Self::public_default()
    }
}

impl ExportSelection {
    pub fn public_default() -> Self {
        Self {
            sources: PUBLIC_SOURCES.iter().map(|s| (*s).to_owned()).collect(),
            collections: BTreeSet::new(),
            include_imported: false,
            include_private: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ExportPreview {
    pub quotes: Vec<Quote>,
    pub total_count: usize,
    pub paired_count: usize,
    pub missing_en_count: usize,
    pub missing_ar_count: usize,
    pub omitted_private_count: usize,
    pub credit_links: BTreeSet<String>,
    pub available_sources: BTreeSet<String>,
    pub available_collections: BTreeSet<String>,
}

pub fn stable_id(q: &Quote) -> String {
    let trimmed = q.id.trim();
    if !trimmed.is_empty() {
        return trimmed.to_owned();
    }
    let normalized = key(q);
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in normalized.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("q-{hash:016x}")
}

pub fn enabled(kit: &Kit) -> bool {
    kit.data["quoteLibrary"] == 1
}

pub fn read(kit: &Kit) -> Result<Vec<Quote>> {
    ensure!(enabled(kit), "This preset has no quote library.");
    let input =
        File::open(kit.root.join("quotes.json")).context("Open the preset's quotes.json")?;
    let mut rows: Vec<Quote> =
        serde_json::from_reader(BufReader::new(input.take(48 * 1024 * 1024)))?;
    ensure!(
        !rows.is_empty() && rows.len() <= MAX_QUOTES,
        "Invalid quote library size."
    );
    for q in &mut rows {
        if q.id.trim().is_empty() {
            q.id = stable_id(q);
        }
    }
    Ok(rows)
}

pub fn read_prefs(kit: &Kit) -> QuotePrefs {
    let path = kit.root.join(LOCAL_PREFS_FILE);
    fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn write_prefs(kit: &Kit, prefs: &QuotePrefs) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(&kit.root)?;
    tmp.write_all(&serde_json::to_vec_pretty(prefs)?)?;
    tmp.write_all(b"\n")?;
    tmp.as_file().sync_all()?;
    tmp.persist(kit.root.join(LOCAL_PREFS_FILE))?;
    Ok(())
}

pub fn format_id_list(ids: &BTreeSet<String>) -> String {
    ids.iter().cloned().collect::<Vec<_>>().join(", ")
}

pub fn format_collections(collections: &BTreeMap<String, BTreeSet<String>>) -> String {
    collections
        .iter()
        .filter(|(name, ids)| !name.trim().is_empty() && !ids.is_empty())
        .map(|(name, ids)| format!("{}={}", name.trim(), format_id_list(ids)))
        .collect::<Vec<_>>()
        .join("; ")
}

pub fn valid_id(id: &str) -> bool {
    let trimmed = id.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 64
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

pub fn valid_text(format: &str, text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return true;
    }
    match format {
        "quote-ids" => {
            let items: Vec<&str> = trimmed
                .split([',', '\n', ';'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            items.len() <= 500 && items.iter().all(|id| valid_id(id))
        }
        "quote-collections" => {
            let entries: Vec<&str> = trimmed
                .split([';', '\n'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            if entries.len() > 32 {
                return false;
            }
            let mut names = HashSet::new();
            for entry in entries {
                let Some((name, rest)) = entry.split_once('=') else {
                    return false;
                };
                let name = name.trim();
                if name.is_empty()
                    || name.chars().count() > 40
                    || name.chars().any(char::is_control)
                    || !names.insert(name.to_lowercase())
                {
                    return false;
                }
                let ids: Vec<&str> = rest
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect();
                if ids.is_empty() || ids.len() > 500 || !ids.iter().all(|id| valid_id(id)) {
                    return false;
                }
            }
            true
        }
        "quote-slots" => {
            let entries: Vec<&str> = trimmed
                .split([';', '\n'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            if entries.len() > 24 {
                return false;
            }
            let mut seen_times = HashSet::new();
            for entry in entries {
                let Some((time, cat)) = entry.split_once('=') else {
                    return false;
                };
                let time = time.trim();
                let cat = cat.trim().to_ascii_lowercase();
                let Some((h, m)) = time.split_once(':') else {
                    return false;
                };
                let valid_time = h.len() == 2
                    && m.len() == 2
                    && h.parse::<u8>().is_ok_and(|v| v < 24)
                    && m.parse::<u8>().is_ok_and(|v| v < 60);
                let valid_cat = cat == "all" || CATEGORIES.contains(&cat.as_str());
                if !valid_time || !valid_cat || !seen_times.insert(time.to_owned()) {
                    return false;
                }
            }
            true
        }
        _ => false,
    }
}

pub fn filter_rows(
    rows: &[Quote],
    prefs: Option<&QuotePrefs>,
    selection: &ExportSelection,
) -> ExportPreview {
    let mut preview = ExportPreview::default();
    let mut id_to_collections: HashMap<String, Vec<String>> = HashMap::new();
    if let Some(p) = prefs {
        for (name, ids) in &p.collections {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                preview.available_collections.insert(trimmed.to_owned());
                for id in ids {
                    id_to_collections
                        .entry(id.clone())
                        .or_default()
                        .push(trimmed.to_owned());
                }
            }
        }
    }
    for raw in rows {
        let mut q = raw.clone();
        if q.id.trim().is_empty() {
            q.id = stable_id(&q);
        }
        if !q.source.is_empty() {
            preview.available_sources.insert(q.source.clone());
        }
        for col in &q.collections {
            let trimmed = col.trim();
            if !trimmed.is_empty() {
                preview.available_collections.insert(trimmed.to_owned());
            }
        }
        let is_public_source = PUBLIC_SOURCES.contains(&q.source.as_str());
        let is_imported = q.source == "imported" || !is_public_source;
        let is_private = q.private || (!is_public_source && q.source != "imported");
        if (is_private && !selection.include_private)
            || (is_imported && !selection.include_imported)
        {
            preview.omitted_private_count += 1;
            continue;
        }
        if !selection.sources.is_empty() && !selection.sources.contains(&q.source) {
            continue;
        }
        if !selection.collections.is_empty() {
            let mut quote_cols: BTreeSet<String> = q
                .collections
                .iter()
                .map(|c| c.trim().to_owned())
                .filter(|c| !c.is_empty())
                .collect();
            if let Some(extra) = id_to_collections.get(&q.id) {
                quote_cols.extend(extra.iter().cloned());
            }
            if !selection.collections.iter().any(|c| quote_cols.contains(c)) {
                continue;
            }
        }
        if !q.en.is_empty() && !q.ar.is_empty() {
            preview.paired_count += 1;
        } else if q.en.is_empty() {
            preview.missing_en_count += 1;
        } else {
            preview.missing_ar_count += 1;
        }
        if !q.link.is_empty() {
            preview.credit_links.insert(clean(&q.link));
        }
        // Strip local-only private flag on exported copy unless explicitly kept.
        q.private = false;
        preview.quotes.push(q);
    }
    preview.total_count = preview.quotes.len();
    preview
}

#[cfg(test)]
pub fn filter_for_export(
    kit: &Kit,
    prefs: Option<&QuotePrefs>,
    selection: &ExportSelection,
) -> Result<ExportPreview> {
    let rows = read(kit)?;
    Ok(filter_rows(&rows, prefs, selection))
}

#[cfg(test)]
pub fn render_credits(kit: &Kit, preview: &ExportPreview) -> Result<Vec<u8>> {
    let notice = crate::project::modules::bounded(&kit.root, "QUOTE-CREDITS.txt", 64 * 1024 * 1024)?;
    let mut out = notice;
    if !out.ends_with(b"\n") {
        out.push(b'\n');
    }
    for page in &preview.credit_links {
        out.extend_from_slice(page.as_bytes());
        out.push(b'\n');
    }
    Ok(out)
}

fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn classify(text: &str) -> &'static str {
    let lower = text.to_lowercase();
    let words: Vec<_> = lower.split(|c: char| !c.is_alphabetic()).collect();
    for (topic, keys) in [
        (
            "love",
            "love loves loved desire heart kiss beloved marriage affection حب الحب القلب",
        ),
        (
            "sadness",
            "grief loss sorrow tears weep sadness lonely despair pain regret sad حزن الحزن الفقد",
        ),
        (
            "dark",
            "death dark shadow fear blood hell dead grave darkness terror evil hate الموت الظلام الخوف",
        ),
        (
            "motivation",
            "hope courage brave strength work dare success victory effort begin action try dream will الأمل العمل النجاح",
        ),
        (
            "nature",
            "sun moon sky stars star sea ocean rain tree flower spring nature wind light water السماء البحر الشمس",
        ),
        (
            "philosophy",
            "truth soul mind reason thought think existence being philosophy freedom justice spirit life true الحياة الحقيقة العقل",
        ),
        (
            "wisdom",
            "wise wisdom know knowledge learning learn book books word words silence fool experience time advice العلم الحكمة الوقت",
        ),
    ] {
        if keys.split_whitespace().any(|key| words.contains(&key)) {
            return topic;
        }
    }
    "general"
}

fn imported(v: &Value) -> Result<Quote> {
    let field = |names: &[&str]| {
        names
            .iter()
            .find_map(|k| v[*k].as_str())
            .unwrap_or_default()
    };
    let mut en = clean(field(&["en", "english"]));
    let mut ar = clean(field(&["ar", "arabic"]));
    let text = clean(v.as_str().unwrap_or_else(|| field(&["text", "quote"])));
    if !text.is_empty() {
        if ar.is_empty()
            && en.is_empty()
            && text.chars().any(|c| ('\u{0621}'..='\u{064a}').contains(&c))
        {
            ar = text
        } else if en.is_empty() {
            en = text
        }
    }
    let author = clean(field(&["author"]));
    ensure!(!en.is_empty() || !ar.is_empty(), "Missing quote text.");
    ensure!(
        en.chars().count() <= 350 && ar.chars().count() <= 350 && author.chars().count() <= 100,
        "Maximum 350 characters per quote and 100 per author."
    );
    let mut category = field(&["category"]).trim().to_lowercase();
    if category.is_empty() {
        category = classify(if en.is_empty() { &ar } else { &en }).into();
    }
    ensure!(
        matches!(
            category.as_str(),
            "general"
                | "wisdom"
                | "philosophy"
                | "love"
                | "sadness"
                | "motivation"
                | "nature"
                | "dark"
        ),
        "Unknown category: {category}"
    );
    let private = v["private"].as_bool().unwrap_or(false) || v["personal"].as_bool().unwrap_or(false);
    let collections = v["collections"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(clean)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let mut quote = Quote {
        id: clean(field(&["id"])),
        en,
        ar,
        author,
        category,
        source: "imported".into(),
        private,
        collections,
        ..Default::default()
    };
    if quote.id.is_empty() {
        quote.id = stable_id(&quote);
    }
    Ok(quote)
}

fn parse_file(path: &Path) -> Result<Vec<Quote>> {
    ensure!(
        path.metadata()?.len() <= 12 * 1024 * 1024,
        "Import up to 12 MiB at a time."
    );
    let raw = fs::read_to_string(path).context("Use a UTF-8 quote file.")?;
    let raw = raw.trim_start_matches('\u{feff}');
    let mut rows = Vec::new();
    if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("json"))
    {
        let data: Value = serde_json::from_str(raw)?;
        let items = data
            .as_array()
            .or_else(|| data["quotes"].as_array())
            .context("Expected a JSON array or a quotes array.")?;
        for (i, v) in items.iter().enumerate() {
            rows.push(imported(v).with_context(|| format!("Quote {}", i + 1))?);
        }
    } else {
        for (i, line) in raw.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let parts: Vec<_> = line.split('\t').collect();
            ensure!(parts.len() <= 4, "Too many columns on line {}", i + 1);
            let item = if parts.len() == 1 {
                Value::from(line)
            } else {
                serde_json::json!({"en":parts[0],"ar":parts[1],"author":parts.get(2),"category":parts.get(3)})
            };
            rows.push(imported(&item).with_context(|| format!("Line {}", i + 1))?);
        }
    }
    ensure!(!rows.is_empty(), "No quotes in this file.");
    Ok(rows)
}

fn download(url: &str, cancel: &AtomicBool) -> Result<(tempfile::TempDir, File)> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("collection");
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
            "--max-filesize",
            "33554432",
            "--connect-timeout",
            "15",
            "--max-time",
            "120",
            "--output",
        ])
        .arg(&path)
        .arg(url);
    media::run(command, cancel, Some(Duration::from_secs(125)), |_| {})?;
    Ok((dir, File::open(path)?))
}

fn online(v: &Value, wiki: bool) -> Option<Quote> {
    let (author, link, source) = if wiki {
        if v["rights"]["redistributable"] != true
            || v["rights"]["underlying_text_status"] != "public_domain"
            || v["rights"]["licence"] != "CC BY-SA 4.0"
            || v["visibility"]["default_visible"] != true
            || v["verification"]["status"] != "sourced"
            || v["english"]["method"] != "native"
        {
            return None;
        }
        let url = v["provenance"]["page_url"].as_str()?;
        if !url.starts_with("https://en.wikiquote.org/wiki/") {
            return None;
        }
        (v["subject"]["attributed_to"].as_str()?, url, "wikiquote")
    } else {
        if v["lang"] != "en" || v["author_death_year"].as_i64()? > 1955 {
            return None;
        }
        (v["author"].as_str()?, "", "sagius")
    };
    let en = clean(
        &v["text"]
            .as_str()?
            .replace("&nbsp;", " ")
            .replace("&mdash;", "—")
            .replace("&amp;", "&"),
    );
    if !(18..=125).contains(&en.chars().count())
        || author.is_empty()
        || author.len() > 100
        || en.contains(['<', '>', '[', ']', '{', '}'])
        || en.contains("http")
        || en.contains("...")
    {
        return None;
    }
    let lower = en.to_lowercase();
    if wiki
        && !lower.split(|c: char| !c.is_alphabetic()).any(|w| {
            matches!(
                w,
                "a" | "i"
                    | "you"
                    | "the"
                    | "of"
                    | "to"
                    | "is"
                    | "it"
                    | "in"
                    | "your"
                    | "for"
                    | "as"
                    | "and"
                    | "are"
                    | "be"
                    | "by"
                    | "an"
                    | "not"
                    | "but"
                    | "that"
                    | "all"
                    | "what"
                    | "my"
                    | "love"
                    | "we"
                    | "with"
                    | "on"
                    | "he"
                    | "who"
                    | "will"
                    | "no"
                    | "our"
                    | "or"
            )
        })
    {
        return None;
    }
    let topic = classify(&en);
    let mut quote = Quote {
        category: if !wiki && topic == "general" {
            "philosophy"
        } else {
            topic
        }
        .into(),
        en,
        author: clean(author),
        source: source.into(),
        link: clean(link),
        ..Default::default()
    };
    quote.id = stable_id(&quote);
    Some(quote)
}

fn key(q: &Quote) -> String {
    let s = if q.en.is_empty() { &q.ar } else { &q.en };
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub fn update(kit: &Kit, file: Option<&Path>, cancel: &AtomicBool) -> Result<String> {
    let mut rows = read(kit)?;
    let before = rows.len();
    let mut paired = 0;
    let mut seen: HashMap<_, _> = rows.iter().enumerate().map(|(i, q)| (key(q), i)).collect();
    let mut arabic: HashSet<_> = rows
        .iter()
        .filter(|q| !q.ar.is_empty())
        .map(|q| q.ar.clone())
        .collect();
    if let Some(path) = file {
        for q in parse_file(path)? {
            let id = key(&q);
            ensure!(!id.is_empty(), "A quote must contain letters or numbers.");
            if !q.ar.is_empty() && !arabic.insert(q.ar.clone()) {
                continue;
            }
            if let Some(&i) = seen.get(&id) {
                if rows[i].ar.is_empty() && !q.ar.is_empty() {
                    rows[i].ar = q.ar;
                    paired += 1;
                }
            } else {
                seen.insert(id, rows.len());
                rows.push(q);
            }
        }
    } else {
        for (url, wiki) in [(WIKI, true), (SAGIUS, false)] {
            let (_dir, input) = download(url, cancel).with_context(|| {
                format!("Downloading {}", if wiki { "Wikiquote" } else { "Sagius" })
            })?;
            let stream: Box<dyn Read> = if wiki {
                Box::new(flate2::read::GzDecoder::new(input))
            } else {
                Box::new(input)
            };
            let mut reader = BufReader::new(stream.take(192 * 1024 * 1024));
            let mut line = String::new();
            let mut valid = 0;
            while reader.read_line(&mut line)? > 0 {
                ensure!(!cancel.load(Ordering::Relaxed), "Canceled.");
                if let Some(q) = online(&serde_json::from_str(&line)?, wiki) {
                    valid += 1;
                    if let std::collections::hash_map::Entry::Vacant(slot) = seen.entry(key(&q)) {
                        slot.insert(rows.len());
                        rows.push(q);
                    }
                }
                line.clear();
            }
            ensure!(
                valid > 0,
                "No compatible records. Kept the offline library."
            );
        }
    }
    ensure!(
        rows.len() <= MAX_QUOTES,
        "This exceeds the 30,000 quote limit. Kept the existing collection."
    );
    ensure!(!cancel.load(Ordering::Relaxed), "Canceled.");
    if rows.len() != before || paired > 0 {
        let mut tmp = tempfile::NamedTempFile::new_in(&kit.root)?;
        tmp.write_all(&serde_json::to_vec(&rows)?)?;
        tmp.write_all(b"\n")?;
        tmp.as_file().sync_all()?;
        tmp.persist(kit.root.join("quotes.json"))?;
    }
    Ok(format!(
        "Added {} quotes and {paired} translations. {} available offline.",
        rows.len() - before,
        rows.len()
    ))
}

/// Puts the library into the title script and returns the notice to install with it.
pub fn embed(kit: &Kit, layers: &mut [Value]) -> Result<Vec<u8>> {
    let rows = read(kit)?;
    let mut lines = Vec::new();
    let mut pages = BTreeSet::new();
    for q in rows {
        if !q.link.is_empty() {
            pages.insert(clean(&q.link));
        }
        let id = stable_id(&q);
        let cols = q
            .collections
            .iter()
            .map(|c| clean(c))
            .filter(|c| !c.is_empty())
            .collect::<Vec<_>>()
            .join(",");
        lines.push(
            [q.en, q.ar, q.author, q.category, q.source, id, cols]
                .map(|s| clean(&s))
                .join("\t"),
        );
    }
    // Keep source lines short enough to inspect in the SceneScript editor.
    let blocks = lines
        .chunks(32)
        .map(|part| serde_json::to_string(&part.join("\n")))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let encoded = format!("[\n{}\n].join('\\n')", blocks.join(",\n"))
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    let layer = layers
        .iter_mut()
        .find(|l| {
            l["text"]["script"]
                .as_str()
                .is_some_and(|s| s.contains(MARKER))
        })
        .context("Missing title quote placeholder.")?;
    let script = layer["text"]["script"]
        .as_str()
        .unwrap()
        .replacen(MARKER, &encoded, 1);
    layer["text"]["script"] = Value::String(script);
    let mut credits =
        crate::project::modules::bounded(&kit.root, "QUOTE-CREDITS.txt", 64 * 1024 * 1024)?;
    credits.push(b'\n');
    for page in pages {
        writeln!(credits, "{page}")?;
    }
    Ok(credits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stable_ids_prefs_validation_and_selective_export() -> Result<()> {
        // 1. Stable IDs survive pairing an Arabic translation onto an English-only entry.
        let mut en_only = Quote {
            en: "Distance makes some details clearer.".into(),
            source: "original".into(),
            category: "wisdom".into(),
            ..Default::default()
        };
        let id_before = stable_id(&en_only);
        assert!(id_before.starts_with("q-"));
        en_only.ar = "تزداد بعض التفاصيل وضوحاً من بعيد.".into();
        assert_eq!(stable_id(&en_only), id_before);

        // 2. Validation for quote-ids, quote-collections, and quote-slots.
        assert!(valid_text("quote-ids", "q-1, q-2; q-3"));
        assert!(!valid_text("quote-ids", "bad id with spaces"));
        assert!(valid_text("quote-collections", "Morning=q-1,q-2; Focus=q-3"));
        assert!(!valid_text("quote-collections", "Morning=q-1; morning=q-2"));
        assert!(!valid_text("quote-collections", "Empty="));
        assert!(valid_text("quote-slots", "06:00=motivation; 18:00=wisdom; 22:30=all"));
        assert!(!valid_text("quote-slots", "24:00=wisdom"));
        assert!(!valid_text("quote-slots", "06:00=unknown"));
        assert!(!valid_text("quote-slots", "06:00=wisdom; 06:00=dark"));

        // 3. Selective export omits private/imported entries and local lists, retains credits, reports missing translations.
        let kit_src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1");
        let scratch = tempfile::tempdir()?;
        let kit = crate::project::Kit::load(kit_src)?;
        let saved = crate::presets::save_new(
            scratch.path(),
            "Quote Export Test",
            &crate::project::spec_values(kit.specs()),
            &kit,
        )?;
        let copy_root = saved.path.parent().unwrap().to_path_buf();
        let copy_kit = crate::project::Kit::load(copy_root.clone())?;

        let secret_phrase = "PRIVATE_ZEPHYR_7742_DO_NOT_EXPORT";
        let mut quotes = crate::project::read_json(&copy_root.join("quotes.json"))?;
        quotes.as_array_mut().unwrap().push(json!({
            "en": secret_phrase,
            "ar": "عبارة خاصة لا تصدّر",
            "author": "Local User",
            "category": "general",
            "source": "imported",
            "private": true,
            "collections": ["PrivateDesk"]
        }));
        crate::project::write_json(&copy_root.join("quotes.json"), &quotes)?;

        let mut prefs = QuotePrefs::default();
        prefs.favorites.insert(id_before.clone());
        prefs.exclusions.insert("q-excluded-local".into());
        prefs
            .collections
            .entry("Morning".into())
            .or_default()
            .insert(id_before.clone());
        write_prefs(&copy_kit, &prefs)?;
        assert_eq!(read_prefs(&copy_kit), prefs);

        // Filter for public original-only subset.
        let mut sel = ExportSelection::public_default();
        sel.sources = ["original".to_owned(), "wikiquote".to_owned()]
            .into_iter()
            .collect();
        let preview = filter_for_export(&copy_kit, Some(&prefs), &sel)?;
        assert!(preview.total_count > 0);
        assert!(preview.paired_count > 0);
        assert!(preview.missing_ar_count > 0);
        assert!(preview.omitted_private_count >= 1);
        assert!(!preview.credit_links.is_empty());
        assert!(!preview.quotes.iter().any(|q| q.en.contains(secret_phrase)));
        let credits_bytes = render_credits(&copy_kit, &preview)?;
        assert!(String::from_utf8_lossy(&credits_bytes).contains("https://en.wikiquote.org/"));

        // Export portable ZIP with public subset and verify EVERY packaged text asset lacks the private phrase and local prefs.
        let mut pkg = crate::presets::Package::prepare_with_quotes(&copy_root, Some(sel))?;
        pkg.rebuild()?;
        let zip_path = scratch.path().join("public-subset.zip");
        pkg.write(&zip_path)?;

        let mut archive = zip::ZipArchive::new(File::open(&zip_path)?)?;
        let mut saw_quotes = false;
        let mut saw_credits = false;
        for i in 0..archive.len() {
            let mut file = archive.by_index(i)?;
            let name = file.name()?.into_owned();
            assert!(
                !name.ends_with(LOCAL_PREFS_FILE),
                "local prefs must never be packaged: {name}"
            );
            if name == "quotes.json" {
                saw_quotes = true;
            }
            if name == "QUOTE-CREDITS.txt" {
                saw_credits = true;
            }
            if [".json", ".txt", ".js", ".frag", ".vert", ".tex-json"]
                .iter()
                .any(|ext| name.to_ascii_lowercase().ends_with(ext))
            {
                let mut content = String::new();
                file.read_to_string(&mut content)?;
                assert!(
                    !content.contains(secret_phrase),
                    "private phrase leaked into {name}"
                );
                assert!(
                    !content.contains("q-excluded-local"),
                    "local exclusion list leaked into {name}"
                );
            }
        }
        assert!(saw_quotes, "filtered quotes.json should be in portable ZIP");
        assert!(saw_credits, "QUOTE-CREDITS.txt should be retained");
        Ok(())
    }
}
