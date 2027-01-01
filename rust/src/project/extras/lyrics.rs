//! Synced lyrics that follow the song Windows is playing.
use super::*;
use crate::lyrics::Song;
use crate::private_files;

const LAYER: &str = "Creator - Lyrics";
const KEYS: &str = "creator_lyrics_";
pub(crate) const DATA: &str = "const creatorSongs = ";
/// Artist, title, and lines with their start in milliseconds.
type SavedSong = (String, String, Vec<(u64, String)>);
const MOST_BYTES: usize = 2 * 1024 * 1024;

pub fn load(path: &Path) -> Result<Vec<Song>> {
    let scene = read_editor_scene(path)?;
    let script = scene["objects"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|layer| layer["name"] == LAYER)
        .and_then(|layer| layer["text"]["script"].as_str());
    let Some(data) = script
        .and_then(|script| script.split_once(DATA))
        .and_then(|(_, rest)| rest.split_once(";\n"))
    else {
        return Ok(Vec::new());
    };
    let songs: Vec<SavedSong> =
        serde_json::from_str(data.0).context("The saved lyrics are damaged.")?;
    Ok(songs
        .into_iter()
        .map(|(artist, title, lines)| Song { artist, title, lines })
        .collect())
}

/// Reads an LRC file. Files without tags take the song from `Artist - Title.lrc`.
pub fn read_file(path: &Path) -> Result<Song> {
    ensure!(private_files::excluded_file(&path.to_string_lossy()), "Choose an .lrc file.");
    ensure!(fs::metadata(path)?.len() < 1024 * 1024, "This lyrics file is too large.");
    let bytes = fs::read(path)?;
    let mut song = crate::lyrics::parse_lrc(&String::from_utf8_lossy(&bytes))?;
    if song.title.is_empty() {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        match stem.split_once(" - ") {
            Some((artist, title)) => {
                if song.artist.is_empty() {
                    song.artist = artist.trim().to_owned();
                }
                song.title = title.trim().to_owned();
            }
            None => song.title = stem,
        }
    }
    Ok(song)
}

fn specs(old: &Value) -> Vec<(String, Value)> {
    let slider = |text: &str, value: f64, min: f64, max: f64, step: f64| {
        json!({"type": "slider", "text": text, "value": value, "min": min, "max": max, "step": step, "precision": 2})
    };
    [
        ("group", json!({"type": "group", "text": "Lyrics"})),
        ("show", json!({"type": "bool", "text": "Show lyrics", "value": true})),
        ("size", slider("Lyrics size", 22.0, 8.0, 72.0, 1.0)),
        ("height", slider("Lyrics height (%)", 14.0, 0.0, 100.0, 1.0)),
        ("opacity", slider("Lyrics opacity", 0.95, 0.0, 1.0, 0.05)),
        ("color", json!({"type": "color", "text": "Lyrics color", "value": "1 1 1"})),
        ("offset", slider("Lyrics timing (seconds)", 0.0, -5.0, 5.0, 0.1)),
        ("group_end", json!({"type": "groupend", "text": ""})),
    ]
    .into_iter()
    .map(|(key, mut spec)| {
        let key = format!("{KEYS}{key}");
        // Keep what the person already chose.
        let value = property(old, &key);
        if !value.is_null() {
            spec["value"] = value;
        }
        (key, spec)
    })
    .collect()
}

pub fn save(path: &Path, songs: &[Song]) -> Result<()> {
    let mut draft = Draft::open(path)?;
    draft.remove_layers(LAYER);
    if songs.is_empty() {
        draft.set_properties(KEYS, Vec::new())?;
        return draft.save();
    }
    let data: Vec<_> = songs
        .iter()
        .map(|song| (&song.artist, &song.title, &song.lines))
        .collect();
    let data = serde_json::to_string(&data)?;
    ensure!(data.len() <= MOST_BYTES, "These lyrics are too long for one wallpaper.");
    let arabic = songs
        .iter()
        .flat_map(|song| &song.lines)
        .any(|(_, text)| text.chars().any(|c| ('\u{600}'..='\u{6ff}').contains(&c)));
    let kit_font = "fonts/resonant_kit/Tajawal-Regular.ttf";
    let font = if arabic && draft.folder.join(kit_font).is_file() {
        kit_font
    } else {
        "fonts/NotoSans-Regular.ttf"
    };
    let specs = specs(&draft.metadata);
    let value = |key: &str| {
        specs
            .iter()
            .find(|(name, _)| name.strip_prefix(KEYS) == Some(key))
            .map(|(_, spec)| spec["value"].clone())
            .unwrap_or_default()
    };
    let width = draft.scene["general"]["orthogonalprojection"]["width"]
        .as_f64()
        .context("The wallpaper has no size.")?;
    let height = draft.scene["general"]["orthogonalprojection"]["height"]
        .as_f64()
        .context("The wallpaper has no size.")?;
    let layer = json!({
        "id": draft.next_id(),
        "name": LAYER,
        "font": font,
        "text": {"value": "", "script": format!("'use strict';\n{DATA}{data};\n{}", include_str!("lyrics.js"))},
        "origin": {"value": format!("{} {} 0", width / 2.0, height * 0.14), "script": include_str!("lyrics_place.js")},
        "angles": "0 0 0", "scale": "1 1 1", "parallaxDepth": "0 0", "anchor": "none",
        "horizontalalign": "center", "verticalalign": "center",
        "limitwidth": true, "maxwidth": (width * 0.8).round(), "limitrows": false, "maxrows": 3,
        "padding": "24 24", "spacing": "0 0",
        "pointsize": {"user": format!("{KEYS}size"), "value": value("size")},
        "color": {"user": format!("{KEYS}color"), "value": value("color")},
        "alpha": {"user": format!("{KEYS}opacity"), "value": value("opacity")},
        "visible": {"user": format!("{KEYS}show"), "value": value("show")}
    });
    draft.layers().push(layer);
    draft.set_properties(KEYS, specs)?;
    draft.save()
}
