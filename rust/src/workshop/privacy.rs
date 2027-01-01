//! Findings contain only fixed labels and counts. Never store matched text in the report.
use super::*;
use regex::RegexSet;
use std::{collections::BTreeMap, sync::LazyLock};

pub const PATH: &str = "Local path";
pub const ACCOUNT: &str = "Username or account";
pub const SECRET: &str = "Possible secret";
pub const QUOTES: &str = "Personal quote";
pub const EVENTS: &str = "Calendar data";
pub const LYRICS: &str = "Timed lyrics";
const CATEGORIES: [&str; 5] = [PATH, ACCOUNT, SECRET, QUOTES, EVENTS];

static PATTERNS: LazyLock<RegexSet> = LazyLock::new(|| {
    let account = r"(?i)(?:[/\\](?:users|home)[/\\][^/\\\s]+|(?:^|[^a-z0-9])(?:user(?:name)?|login|account)\s*[:=_-]\s*\S+|(?:^|\s)@[a-z0-9_.-]{2,})";
    RegexSet::new([
        r#"(?i)(?:\b[a-z]:[/\\]|file:/{1,3}|(?:^|[\s"'=(])(?:\\\\[^\\\s]+\\|//[^/\s]+/[^/\s]+|~?/(?:home|users|mnt|media|tmp|var|etc|opt|root|volumes|private|srv|usr|storage|data)/))"#,
        account,
        r#"(?i)(?:\b(?:api[ _-]?key|access[ _-]?token|auth[ _-]?token|token|password|passwd|secret|client[ _-]?secret|private[ _-]?key)\b["']?\s*[:=]\s*["']?[^\s"']+|\bbearer\s+[a-z0-9._-]{6,}|(?:sk[-_]|gh[pousr]_|github_pat_|xox[baprs]-|AKIA)[a-z0-9_-]{8,}|-----BEGIN [A-Z ]*PRIVATE KEY|eyJ[a-z0-9_-]{8,}\.[a-z0-9_-]{6,}\.|(?:^|[/\s])(?:password|token|secret|api[_-]?key)[_-][a-z0-9_-]{4,})"#,
        r#"(?i)(?:\\t|\t)(?:imported|personal|private)(?:\\t|\t|\\n|\n|$|")|(?:personal|private)[ _-]?quotes?\s*[:=]"#,
        r"(?i)(?:\b(?:\d{4}-)?\d\d-\d\d\s*\|[^|\n]+\|\s*#[a-f0-9]{6}|BEGIN:VEVENT|(?:event[ _-]?data|local[ _-]?events)\s*[:=]\s*\S+)",
    ]).expect("privacy patterns")
});

pub fn sensitive(text: &str) -> bool {
    PATTERNS.is_match(text)
}

// A local account name can also be a normal word in a label, quote or shader.
// Match it as a filename component, not in arbitrary prose.
pub fn filename(name: &str) -> bool {
    static USER: LazyLock<Option<String>> = LazyLock::new(|| {
        std::env::var("USERNAME")
            .ok()
            .filter(|v| v.chars().count() >= 3)
    });
    sensitive(name)
        || USER.as_ref().is_some_and(|user| {
            name.split(['/', '\\', '.', '-', '_', ' '])
                .any(|part| part.eq_ignore_ascii_case(user))
        })
}

pub fn masked(text: &str) -> &str {
    if sensitive(text) { "[redacted]" } else { text }
}

fn category(key: &str) -> Option<&'static str> {
    let key = key
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    Some(match key.as_str() {
        "username" | "userid" | "login" | "accountname" | "email" | "localuser" | "user"
        | "windowsuser" => ACCOUNT,
        "privatekey" | "apikey" | "secret" | "clientsecret" | "token" | "password" | "passwd"
        | "accesstoken" | "authtoken" | "refreshtoken" | "authorization" | "privatevalue" => SECRET,
        "sourcepath" | "projectpath" | "recentfiles" | "localpath" => PATH,
        "events"
        | "localevents"
        | "eventdata"
        | "calendarevents"
        | "localeventsrows"
        | "resonantlocaleventsrows" => EVENTS,
        "personalquote" | "personalquotes" | "privatequote" | "privatequotes"
        | "importedquotes" | "quotefavorites" | "quoteexclusions" | "quotecollections"
        | "resonantquotefavorites" | "resonantquoteexclusions" | "resonantquotecollections" => QUOTES,
        "resonantlyricspath" | "lyricspath" | "resonantlyricsdata" | "lyricsdata"
        | "resonantlyricsfile" | "lyricsfile" => LYRICS,
        "resonantshortcutallowlist"
        | "shortcutallowlist"
        | "resonantcompanionendpoint"
        | "companionendpoint" => PATH,
        _ if key.ends_with("apikey")
            || key.ends_with("password")
            || key.ends_with("secret")
            || key.ends_with("token") =>
        {
            SECRET
        }
        _ => return None,
    })
}

#[derive(Default, Debug, Clone)]
pub struct Report(pub BTreeMap<(&'static str, &'static str), usize>);

impl Report {
    pub fn hit(&mut self, area: &'static str, kind: &'static str) {
        *self.0.entry((area, kind)).or_default() += 1;
    }

    pub fn text(&mut self, area: &'static str, text: &str) -> bool {
        let hits = PATTERNS.matches(text);
        // Lyrics that Videos, lyrics and depth put inside the scene script.
        if text.contains(project::extras::lyrics::DATA) {
            self.hit(area, LYRICS);
            return true;
        }
        if area == "Filename" && crate::private_files::excluded_file(text) {
            let lower = text.replace('\\', "/").to_ascii_lowercase();
            let kind = if lower.ends_with(".lrc")
                || lower.ends_with(".srt")
                || lower.contains("lyrics")
            {
                LYRICS
            } else {
                PATH
            };
            self.hit(area, kind);
            return true;
        }
        if area == "Filename" && !hits.matched_any() && filename(text) {
            self.hit(area, ACCOUNT);
            return true;
        }
        for i in hits.iter() {
            self.hit(area, CATEGORIES[i]);
        }
        hits.matched_any()
    }

    // Treat private fields as units. Never rewrite scripts, required notices or
    // property IDs to make a review pass. Remaining hits block the staged export.
    pub fn json(&mut self, area: &'static str, data: &mut Value, exclude: bool) {
        match data {
            Value::Object(map) => {
                map.retain(|key, value| {
                    let sensitive_key = self.text(area, key);
                    if let Some(kind) = category(key) {
                        let event_spec =
                            !project::clocks::shareable_key(key) && value.get("type").is_some();
                        let content: &Value = if event_spec { &value["value"] } else { &*value };
                        if !content.is_null() && content != "" {
                            self.hit(area, kind);
                        }
                        self.json(area, value, false);
                        if exclude && event_spec {
                            value["value"] = Value::String(String::new());
                            return true;
                        }
                        return !exclude;
                    }
                    if sensitive_key && exclude && value.get("type").is_none() {
                        return false;
                    }
                    self.json(
                        area,
                        value,
                        exclude && !matches!(key.as_str(), "script" | "notice" | "requiredNotice"),
                    );
                    true
                });
            }
            Value::Array(values) => {
                for value in values {
                    self.json(area, value, exclude);
                }
            }
            Value::String(text) => {
                let found = self.text(area, text);
                let absolute = crate::presets::absolute_string(text);
                if absolute && !found {
                    self.hit(area, PATH);
                }
                if (found || absolute) && exclude {
                    text.clear();
                }
            }
            _ => {}
        }
    }

    pub fn asset(&mut self, name: &str, bytes: &[u8], exclude: bool) -> Result<Option<Vec<u8>>> {
        let lower = name.to_ascii_lowercase();
        let area = match lower.as_str() {
            "project.json" | "settings.json" | "preset.json" | "control-look.json"
            | "modules.json" => "Metadata",
            "quotes.json" => "Quote library",
            _ if credits::notice(name) => "Notice",
            _ => "Asset",
        };
        if lower.ends_with(".json") || lower.ends_with(".tex-json") {
            let mut data = project::modules::parsed(bytes)?;
            if lower == "quotes.json"
                && let Some(rows) = data.as_array_mut()
            {
                rows.retain(|row| {
                    let personal = !matches!(
                        row["source"].as_str(),
                        Some("original" | "wikiquote" | "sagius")
                    ) || row["private"] == true
                        || row["personal"] == true;
                    if personal {
                        self.hit(area, QUOTES);
                    }
                    !(personal && exclude)
                });
            }
            self.json(area, &mut data, exclude);
            if exclude {
                return Ok(Some(serde_json::to_vec(&data)?));
            }
        } else if let Ok(text) = std::str::from_utf8(bytes) {
            if self.text(area, text) && exclude && lower.ends_with(".txt") && !credits::notice(name)
            {
                let clean = text
                    .split_inclusive('\n')
                    .filter(|line| !sensitive(line))
                    .collect::<String>();
                return Ok(Some(clean.into_bytes()));
            }
        } else if credits::notice(name) || lower.ends_with(".txt") || lower.ends_with(".js") {
            anyhow::bail!("Cannot review non-UTF-8 text.");
        }
        Ok(None)
    }
}

pub fn project_report(draft: &Draft, credits: &str) -> Result<Report> {
    draft.check_current()?;
    let root = draft.path.parent().context("Missing project folder")?;
    let mut report = Report::default();
    let mut meta = draft.original.clone();
    meta["title"] = draft.details.title.clone().into();
    meta["description"] = draft.details.description.clone().into();
    report.json("Listing", &mut meta, false);
    report.text("Change notes", &draft.details.notes);
    report.text("Credits", credits);
    project::library::walk(root, |path, info| {
        if !info.is_file() || path == draft.path {
            return Ok(());
        }
        let name = path
            .strip_prefix(root)?
            .to_str()
            .context("Invalid filename")?
            .replace('\\', "/");
        report.text("Filename", &name);
        let ext = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        if !matches!(
            ext.as_str(),
            "mp4"
                | "webm"
                | "mkv"
                | "avi"
                | "gif"
                | "png"
                | "jpeg"
                | "jpg"
                | "flac"
                | "mp3"
                | "wav"
                | "otf"
                | "ttf"
                | "tex"
        ) {
            let bytes = project::modules::bounded(root, &name, 64 * 1024 * 1024)?;
            report.asset(&name, &bytes, false)?;
        }
        Ok(())
    })?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scans_protected_text_without_rewriting_required_notices() -> Result<()> {
        let mut report = Report::default();
        for (area, value, expected) in [
            ("Source", r"Located at \\server\share\asset", PATH),
            ("Scene", r#"encoded\timported\n"#, QUOTES),
            ("Document", "username=DemoUser", ACCOUNT),
            ("Notes", "Synthetic note 12-24|Fixture|#ABCDEF", EVENTS),
            ("Description", "Bearer SYNTHETIC_12345", SECRET),
        ] {
            assert!(report.text(area, value));
            assert!(report.0.contains_key(&(area, expected)));
            assert!(!format!("{report:?}").contains(value));
        }
        let bytes = b"Do not alter\nsecret=synthetic_12345";
        assert!(report.asset("LICENSE.txt", bytes, true)?.is_none());
        assert!(report.0.contains_key(&("Notice", SECRET)));
        assert!(!sensitive("https://example.invalid/path/to/license"));
        assert!(!sensitive("resonant_local_events_enabled"));
        let mut nested = serde_json::json!({"eventData":{"type":"custom","value":"","body":"synthetic"},"safe":"retained"});
        report.json("Metadata", &mut nested, true);
        assert_eq!(nested, serde_json::json!({"safe":"retained"}));
        assert!(report.text("Filename", "lyrics/synthetic.lrc"));
        assert!(report.0.contains_key(&("Filename", LYRICS)));
        let mut lyrics_meta = serde_json::json!({"resonant_lyrics_data":"[00:01.00]Synthetic","safe":"ok"});
        report.json("Metadata", &mut lyrics_meta, true);
        assert_eq!(lyrics_meta, serde_json::json!({"safe":"ok"}));
        assert!(report.0.contains_key(&("Metadata", LYRICS)));
        Ok(())
    }
}
