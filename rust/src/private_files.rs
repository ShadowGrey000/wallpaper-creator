//! Names of files and settings that hold personal data, such as lyrics or a
//! saved location. Presets, packages and Workshop uploads leave them out.

pub fn excluded_file(name: &str) -> bool {
    let lower = name.replace('\\', "/").to_ascii_lowercase();
    let file_name = lower.rsplit('/').next().unwrap_or(lower.as_str());
    lower.ends_with(".lrc")
        || lower.ends_with(".srt")
        || lower.starts_with("lyrics/")
        || lower.contains("/lyrics/")
        || matches!(
            file_name,
            "lyrics.json"
                | "local-weather-cache.json"
                | "shortcut-allowlist.json"
                | "companion-metrics.json"
                | "mobile-remote.json"
                | "mobile-remote-cert.pem"
                | "mobile-remote-key.pem"
        )
}

pub fn private_key(key: &str) -> bool {
    let normalized = key
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    matches!(
        normalized.as_str(),
        "resonantlyricspath"
            | "lyricspath"
            | "resonantlyricsdata"
            | "lyricsdata"
            | "resonantlyricsfile"
            | "lyricsfile"
            | "resonantweatherapikey"
            | "weatherapikey"
            | "resonantshortcutallowlist"
            | "shortcutallowlist"
            | "resonantcompanionendpoint"
            | "companionendpoint"
            | "mobileremotetoken"
            | "mobileremotepin"
            | "mobileremoteendpoint"
            | "resonantmobileremotetoken"
            | "resonantmobileremoteendpoint"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn personal_files_and_settings_are_recognized() {
        for name in [
            "lyrics/demo.lrc",
            "track.srt",
            "lyrics.json",
            "shortcut-allowlist.json",
            "mobile-remote.json",
            "mobile-remote-key.pem",
        ] {
            assert!(excluded_file(name), "{name}");
        }
        assert!(!excluded_file("scene.json"));
        for key in [
            "resonant_lyrics_path",
            "resonant_weather_api_key",
            "resonant_shortcut_allowlist",
            "mobile_remote_token",
        ] {
            assert!(private_key(key), "{key}");
        }
        assert!(!private_key("resonant_rain_enabled"));
    }
}
