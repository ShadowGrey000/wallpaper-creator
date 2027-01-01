//! Arabic for the interface. egui draws characters one by one from left to
//! right, so Arabic text is joined and put in visual order before it is drawn.
use super::*;
use ar_reshaper::{ArabicReshaper, ReshaperConfig, config::LigaturesFlags};
use std::{cell::Cell, collections::HashMap, sync::LazyLock};
use unicode_bidi::{BidiInfo, Level};

/// One text per line: English, a tab, Arabic. Anything missing stays English.
const TABLE: &str = include_str!("arabic.tsv");

thread_local! {
    // Only the interface thread draws text.
    static ARABIC: Cell<bool> = const { Cell::new(false) };
}
static TEXTS: LazyLock<HashMap<&str, (&str, String)>> = LazyLock::new(|| {
    TABLE
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(english, arabic)| (english, (arabic, visual(arabic))))
        .collect()
});

pub(super) static ARABIC_NAME: LazyLock<String> = LazyLock::new(|| visual("العربية"));

pub(super) fn use_arabic(on: bool) {
    ARABIC.set(on);
}

fn translation(text: &str) -> Option<&'static (&'static str, String)> {
    ARABIC.get().then(|| TEXTS.get(text)).flatten()
}

fn has_arabic(text: &str) -> bool {
    text.chars().any(|c| matches!(c, '\u{600}'..='\u{6ff}' | '\u{750}'..='\u{77f}'))
}

/// A short text in the chosen language, ready to draw.
pub(super) fn t(text: &str) -> &str {
    translation(text).map_or(text, |(_, line)| line)
}

/// Like `t`, but also for names people typed themselves in Arabic.
pub(super) fn heading(text: &str) -> String {
    translation(text).map_or_else(|| visual(text), |(_, line)| line.clone())
}

/// Text for a tooltip, with Arabic broken into lines first.
pub(super) fn tip(text: &str) -> String {
    translation(text).map_or_else(
        || text.to_owned(),
        |(arabic, _)| wrapped(arabic, |line| line.chars().count() <= 60),
    )
}

/// A longer text that wraps to the space left. Also draws Arabic content, such as quotes.
pub(super) fn paragraph(ui: &Ui, text: &str) -> String {
    let arabic = match translation(text) {
        Some((arabic, _)) => arabic,
        None if has_arabic(text) => text,
        None => return text.to_owned(),
    };
    let width = ui.available_width().max(120.);
    let font = egui::TextStyle::Body.resolve(ui.style());
    wrapped(arabic, |line| {
        ui.fonts(|fonts| fonts.layout_no_wrap(visual(line), font.clone(), Color32::WHITE).size().x)
            <= width
    })
}

fn wrapped(text: &str, mut fits: impl FnMut(&str) -> bool) -> String {
    let mut lines = Vec::new();
    for part in text.lines() {
        let mut line = String::new();
        for word in part.split_whitespace() {
            let longer = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
            if line.is_empty() || fits(&longer) {
                line = longer;
            } else {
                lines.push(visual(&line));
                line = word.to_owned();
            }
        }
        lines.push(visual(&line));
    }
    lines.join("\n")
}

/// Joins the letters of one line and orders them the way they appear on screen.
fn visual(line: &str) -> String {
    static RESHAPER: LazyLock<ArabicReshaper> = LazyLock::new(|| {
        let mut config =
            ReshaperConfig::new(ar_reshaper::Language::Arabic, LigaturesFlags::default());
        // The default set holds the lam-alef forms, but stays off unless asked for.
        config.support_ligatures = true;
        ArabicReshaper::new(config)
    });
    if !has_arabic(line) {
        return line.to_owned();
    }
    let joined = RESHAPER.reshape(line);
    let bidi = BidiInfo::new(&joined, Some(Level::rtl()));
    let Some(paragraph) = bidi.paragraphs.first() else {
        return joined;
    };
    let (levels, runs) = bidi.visual_runs(paragraph, paragraph.range.clone());
    let mut out = String::with_capacity(joined.len());
    for run in runs {
        if levels[run.start].is_rtl() {
            out.extend(joined[run].chars().rev().map(mirrored));
        } else {
            out.push_str(&joined[run]);
        }
    }
    out
}

fn mirrored(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '«' => '»',
        '»' => '«',
        '<' => '>',
        '>' => '<',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arabic_is_joined_ordered_and_wrapped() {
        // "سلام" drawn from its last letter: meem, the lam-alef ligature, seen.
        assert_eq!(visual("سلام"), "\u{fee1}\u{fefc}\u{feb3}");
        // Latin words and numbers keep their own direction.
        assert!(visual("تثبيت FFmpeg 8 الآن").contains("FFmpeg 8"));
        assert!(visual("(سلام)").starts_with('('));
        assert_eq!(visual("Plain text"), "Plain text");
        // The first words must stay on the first line.
        let lines = wrapped("سلام سلام Two", |line| line.chars().count() < 10);
        assert_eq!(lines.lines().count(), 2);
        assert!(lines.lines().last().unwrap().contains("Two"));
    }

    #[test]
    fn every_translated_text_is_still_in_the_app() {
        fn read(folder: &Path, out: &mut String) {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    read(&path, out);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    out.push_str(&std::fs::read_to_string(path).unwrap());
                }
            }
        }
        let mut source = String::new();
        read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut source);
        // The names of wallpaper settings come from the kit.
        source.push_str(include_str!("../../../presets/control-resonant-1/settings.json"));
        let mut seen = std::collections::HashSet::new();
        for line in TABLE.lines() {
            let (english, arabic) = line.split_once('\t').expect("English, a tab, Arabic");
            assert!(has_arabic(arabic), "{english}");
            assert!(seen.insert(english), "Twice: {english}");
            assert!(source.contains(&format!("\"{english}\"")), "Unused: {english}");
        }
    }
}
