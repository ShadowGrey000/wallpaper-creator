//! Reads LRC files, the usual format for synced lyrics.
use anyhow::{Result, ensure};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Song {
    pub artist: String,
    pub title: String,
    /// Milliseconds from the start, and the text. An empty line hides the lyrics.
    pub lines: Vec<(u64, String)>,
}

/// Parses `[mm:ss.xx]` lines, several timestamps per line, `[offset:ms]`,
/// `[ar:…]` and `[ti:…]`.
pub fn parse_lrc(input: &str) -> Result<Song> {
    let mut song = Song::default();
    let mut offset = 0_i64;
    let mut lines = Vec::new();
    for raw in input.trim_start_matches('\u{feff}').lines() {
        let mut rest = raw.trim();
        let mut times = Vec::new();
        while let Some((tag, after)) = rest.strip_prefix('[').and_then(|rest| rest.split_once(']'))
        {
            if let Some(time) = timestamp(tag) {
                times.push(time);
                rest = after;
                continue;
            }
            let (name, value) = tag.split_once(':').unwrap_or((tag, ""));
            let value = value.trim();
            match name.trim().to_ascii_lowercase().as_str() {
                "ar" => song.artist = value.to_owned(),
                "ti" => song.title = value.to_owned(),
                "offset" => offset = value.parse().unwrap_or(0),
                _ => {}
            }
            break;
        }
        // Word timings, as in <00:12.34>, are finer than one line needs.
        let text = strip_word_times(rest);
        lines.extend(times.into_iter().map(|time| (time, text.clone())));
    }
    ensure!(!lines.is_empty(), "This file has no timed lines. Choose a synced .lrc file.");
    // A positive offset shows the lyrics sooner.
    song.lines = lines
        .into_iter()
        .map(|(time, text)| ((time as i64 - offset).max(0) as u64, text))
        .collect();
    song.lines.sort_by_key(|(time, _)| *time);
    Ok(song)
}

fn strip_word_times(text: &str) -> String {
    let mut clean = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        let Some(end) = rest[start..].find('>') else { break };
        clean.push_str(&rest[..start]);
        if timestamp(&rest[start + 1..start + end]).is_none() {
            clean.push_str(&rest[start..=start + end]);
        }
        rest = &rest[start + end + 1..];
    }
    clean.push_str(rest);
    clean.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn timestamp(tag: &str) -> Option<u64> {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let (minutes, rest) = tag.trim().split_once(':')?;
    let (seconds, fraction) = rest.split_once(['.', ':']).unwrap_or((rest, "0"));
    if !digits(minutes) || !digits(seconds) || !digits(fraction) {
        return None;
    }
    let seconds: u64 = seconds.parse().ok().filter(|seconds| *seconds < 60)?;
    let fraction = format!("{fraction:0<3}")[..3].parse::<u64>().ok()?;
    Some(minutes.parse::<u64>().ok()?.checked_mul(60_000)? + seconds * 1000 + fraction)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lrc_lines_are_read_in_order_with_their_details() -> Result<()> {
        let song = parse_lrc(
            "\u{feff}[ar:Synth Artist]\r\n[ti: Signal One ]\r\n[offset:500]\r\n\
             [00:10.00][00:20.5]Chorus\r\n[00:02.00]<00:02.00>First <00:02.50>verse\r\n[01:00.123]\r\nplain text\r\n",
        )?;
        assert_eq!((song.artist.as_str(), song.title.as_str()), ("Synth Artist", "Signal One"));
        assert_eq!(
            song.lines,
            [
                (1500, "First verse".to_owned()),
                (9500, "Chorus".to_owned()),
                (20_000, "Chorus".to_owned()),
                (59_623, String::new()),
            ]
        );
        assert!(parse_lrc("Just words\n[ar:Someone]").is_err());
        assert!(parse_lrc("[00:75.00]Bad time").is_err());
        Ok(())
    }
}
