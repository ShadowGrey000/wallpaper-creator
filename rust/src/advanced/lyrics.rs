//! 17.04 Synchronized lyrics prototype.
//!
//! Parses user-provided LRC timed text, indexes sorted lines, selects the
//! active line from Guide 01 media timeline position, resynchronizes on
//! backward seek / pause / track changes, and hides lyrics when no matching
//! file exists. Timed text is excluded from packages by default.

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TimedLine {
    pub time_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LyricsTrack {
    pub track_key: String,
    pub lines: Vec<TimedLine>,
}

impl LyricsTrack {
    pub fn active_index(&self, position_ms: u64) -> Option<usize> {
        if self.lines.is_empty() {
            return None;
        }
        let next = self.lines.partition_point(|line| line.time_ms <= position_ms);
        next.checked_sub(1)
    }

    pub fn active_line(&self, position_ms: u64) -> Option<&TimedLine> {
        self.active_index(position_ms)
            .and_then(|index| self.lines.get(index))
    }

    pub fn estimated_memory_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.track_key.len()
            + self
                .lines
                .iter()
                .map(|line| std::mem::size_of::<TimedLine>() + line.text.len())
                .sum::<usize>()
    }
}

pub fn normalize_track_key(artist: &str, title: &str) -> String {
    let clean = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase()
    };
    let artist = clean(artist);
    let title = clean(title);
    if artist.is_empty() {
        title
    } else if title.is_empty() {
        artist
    } else {
        format!("{artist} - {title}")
    }
}

/// Parses standard LRC timed text (`[mm:ss.xx]` or `[mm:ss.xxx]`), supports
/// multiple timestamps per line and optional `[offset:+/-ms]`, and returns
/// lines indexed in sorted timestamp order.
pub fn parse_lrc(track_key: &str, input: &str) -> Result<LyricsTrack> {
    let mut offset_ms: i64 = 0;
    let mut raw_entries: Vec<(i64, usize, String)> = Vec::new();
    let mut order = 0usize;

    for raw_line in input.lines() {
        let mut rest = raw_line.trim();
        if rest.is_empty() {
            continue;
        }
        let mut timestamps: Vec<i64> = Vec::new();
        while rest.starts_with('[') {
            let Some(close) = rest.find(']') else {
                break;
            };
            let tag = &rest[1..close];
            if let Some(ms) = parse_timestamp_ms(tag) {
                timestamps.push(ms as i64);
                rest = &rest[close + 1..];
            } else if let Some(raw_offset) = tag.strip_prefix("offset:") {
                if let Ok(parsed) = raw_offset.trim().parse::<i64>() {
                    offset_ms = parsed;
                }
                rest = "";
                break;
            } else {
                // Metadata tag like [ti:...], [ar:...], [al:...]
                rest = "";
                break;
            }
        }
        let text = rest.trim().to_owned();
        if !timestamps.is_empty() {
            for ts in timestamps {
                raw_entries.push((ts, order, text.clone()));
                order += 1;
            }
        }
    }

    if raw_entries.is_empty() {
        bail!("Timed text contains no valid LRC timestamps.");
    }

    let mut lines: Vec<(u64, usize, String)> = raw_entries
        .into_iter()
        .map(|(ts, seq, text)| {
            let adjusted = (ts + offset_ms).max(0) as u64;
            (adjusted, seq, text)
        })
        .collect();
    lines.sort_by_key(|(time_ms, seq, _)| (*time_ms, *seq));

    Ok(LyricsTrack {
        track_key: track_key.to_owned(),
        lines: lines
            .into_iter()
            .map(|(time_ms, _, text)| TimedLine { time_ms, text })
            .collect(),
    })
}

fn parse_timestamp_ms(tag: &str) -> Option<u64> {
    let (minutes_str, seconds_part) = tag.split_once(':')?;
    if minutes_str.is_empty() || !minutes_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let minutes: u64 = minutes_str.parse().ok()?;
    let (seconds_str, frac_str) = match seconds_part.split_once('.') {
        Some((s, f)) => (s, Some(f)),
        None => (seconds_part, None),
    };
    if seconds_str.is_empty() || !seconds_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let seconds: u64 = seconds_str.parse().ok()?;
    if seconds >= 60 {
        return None;
    }
    let frac_ms: u64 = match frac_str {
        None => 0,
        Some(frac) if !frac.is_empty() && frac.bytes().all(|b| b.is_ascii_digit()) => {
            match frac.len() {
                1 => frac.parse::<u64>().ok()? * 100,
                2 => frac.parse::<u64>().ok()? * 10,
                _ => frac[..3].parse::<u64>().ok()?,
            }
        }
        _ => return None,
    };
    Some(minutes * 60_000 + seconds * 1_000 + frac_ms)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MediaTimelineState {
    pub title: String,
    pub artist: String,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub playing: bool,
    pub paused: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LyricsHighlight {
    pub visible: bool,
    pub track_key: Option<String>,
    pub active_index: Option<usize>,
    pub active_text: Option<String>,
    pub paused: bool,
}

#[derive(Debug, Default)]
pub struct LocalLyricsLibrary {
    tracks: BTreeMap<String, LyricsTrack>,
}

impl LocalLyricsLibrary {
    pub fn insert_lrc(&mut self, artist: &str, title: &str, lrc: &str) -> Result<()> {
        let key = normalize_track_key(artist, title);
        let parsed = parse_lrc(&key, lrc)?;
        self.tracks.insert(key, parsed);
        Ok(())
    }

    pub fn sync(&self, media: &MediaTimelineState) -> LyricsHighlight {
        if !media.playing && !media.paused {
            return LyricsHighlight {
                visible: false,
                track_key: None,
                active_index: None,
                active_text: None,
                paused: false,
            };
        }
        let full_key = normalize_track_key(&media.artist, &media.title);
        let title_key = normalize_track_key("", &media.title);
        let track = self
            .tracks
            .get(&full_key)
            .or_else(|| self.tracks.get(&title_key));
        let Some(track) = track else {
            return LyricsHighlight {
                visible: false,
                track_key: None,
                active_index: None,
                active_text: None,
                paused: media.paused,
            };
        };
        let active_index = track.active_index(media.position_ms);
        let active_text = active_index
            .and_then(|idx| track.lines.get(idx))
            .map(|line| line.text.clone())
            .filter(|text| !text.is_empty());
        LyricsHighlight {
            visible: active_text.is_some(),
            track_key: Some(track.track_key.clone()),
            active_index,
            active_text,
            paused: media.paused,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_unsorted_multi_timestamp_lrc_and_syncs_seek_pause_and_track_changes() -> Result<()> {
        let mut library = LocalLyricsLibrary::default();
        // Deliberately unsorted timestamps + repeated chorus tag.
        library.insert_lrc(
            "Synth Artist",
            "Signal One",
            "[ti:Signal One]\n[00:10.00][00:20.00]Synthetic chorus\n[00:02.50]Synthetic verse one\n[00:15.00]Synthetic bridge\n",
        )?;

        // Forward playback highlights bridge at 16s.
        let mut media = MediaTimelineState {
            artist: "Synth Artist".into(),
            title: "Signal One".into(),
            position_ms: 16_000,
            duration_ms: 30_000,
            playing: true,
            paused: false,
        };
        let bridge = library.sync(&media);
        assert!(bridge.visible);
        assert_eq!(bridge.active_text.as_deref(), Some("Synthetic bridge"));

        // Seek backward to 4s resynchronizes immediately to verse one.
        media.position_ms = 4_000;
        let rewound = library.sync(&media);
        assert!(rewound.visible);
        assert_eq!(rewound.active_text.as_deref(), Some("Synthetic verse one"));

        // Pause holds current highlight without advancing.
        media.playing = false;
        media.paused = true;
        let paused = library.sync(&media);
        assert!(paused.visible);
        assert!(paused.paused);
        assert_eq!(paused.active_text.as_deref(), Some("Synthetic verse one"));

        // Track change to a song with no matching timed text hides lyrics.
        media.title = "Unmatched Instrumental".into();
        media.playing = true;
        media.paused = false;
        media.position_ms = 5_000;
        let missing = library.sync(&media);
        assert!(!missing.visible);
        assert_eq!(missing.active_text, None);
        assert_eq!(missing.active_index, None);
        Ok(())
    }
}
