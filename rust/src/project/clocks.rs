use super::Values;
use serde_json::Value;

pub const PRIVATE_EVENTS: &str = "resonant_local_events_rows";
pub const PRIVATE_QUOTE_FAVORITES: &str = "resonant_quote_favorites";
pub const PRIVATE_QUOTE_EXCLUSIONS: &str = "resonant_quote_exclusions";
pub const PRIVATE_QUOTE_COLLECTIONS: &str = "resonant_quote_collections";

pub fn shareable_key(key: &str) -> bool {
    !crate::advanced::is_private_advanced_key(key)
        && !matches!(
            key,
            PRIVATE_EVENTS
                | "local_events_rows"
                | PRIVATE_QUOTE_FAVORITES
                | "quote_favorites"
                | PRIVATE_QUOTE_EXCLUSIONS
                | "quote_exclusions"
                | PRIVATE_QUOTE_COLLECTIONS
                | "quote_collections"
        )
}

pub fn redact(values: &mut Values) {
    values.retain(|key, _| shareable_key(key));
}

pub fn valid_text(format: &str, text: &str) -> bool {
    match format {
        "clock-target" => {
            text.is_empty()
                || text.split_once(' ').is_some_and(|(date, time)| {
                    date_valid(date, false)
                        && time.split_once(':').is_some_and(|(h, m)| {
                            pair(h).is_some_and(|n| n < 24) && pair(m).is_some_and(|n| n < 60)
                        })
                })
        }
        "clock-zone" => zone(text),
        "clock-glyph" => {
            let mut chars = text.chars();
            chars.next().is_some_and(|c| !c.is_control()) && chars.next().is_none()
        }
        "clock-cities" => rows(text, 8, |fields| match fields {
            [name, id] => label(name, 40) && zone(id),
            [name, id, fallback] => label(name, 40) && zone(id) && fixed(fallback),
            _ => false,
        }),
        "clock-events" => rows(text, 100, |fields| match fields {
            [date, name, color] => {
                date_valid(date, true)
                    && label(name, 64)
                    && color.strip_prefix('#').is_some_and(|rgb| {
                        rgb.len() == 6 && rgb.bytes().all(|b| b.is_ascii_hexdigit())
                    })
            }
            _ => false,
        }),
        "quote-ids" | "quote-collections" | "quote-slots" => {
            crate::quotes::valid_text(format, text)
        }
        _ => super::dynamic::valid_text(format, text),
    }
}

fn label(value: &str, max: usize) -> bool {
    !value.is_empty() && value.chars().count() <= max && !value.chars().any(char::is_control)
}

fn rows(text: &str, max: usize, valid: impl Fn(&[&str]) -> bool) -> bool {
    text.split(';')
        .map(str::trim)
        .filter(|row| !row.is_empty())
        .enumerate()
        .all(|(index, row)| {
            index < max && valid(&row.split('|').map(str::trim).collect::<Vec<_>>())
        })
}

fn pair(text: &str) -> Option<u32> {
    (text.len() == 2 && text.bytes().all(|b| b.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

fn date_valid(date: &str, annual: bool) -> bool {
    let parts: Vec<_> = date.split('-').collect();
    let (year, month, day) = match parts.as_slice() {
        [month, day] if annual => (2000, *month, *day),
        [year, month, day] if year.len() == 4 && year.bytes().all(|b| b.is_ascii_digit()) => {
            let Ok(year) = year.parse::<u32>() else {
                return false;
            };
            if !(1900..=2199).contains(&year) {
                return false;
            }
            (year, *month, *day)
        }
        _ => return false,
    };
    let max = match pair(month) {
        Some(4 | 6 | 9 | 11) => 30,
        Some(2) => {
            28 + u32::from(
                year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)),
            )
        }
        Some(1 | 3 | 5 | 7 | 8 | 10 | 12) => 31,
        _ => return false,
    };
    pair(day).is_some_and(|n| (1..=max).contains(&n))
}

fn fixed(text: &str) -> bool {
    if text == "UTC" {
        return true;
    }
    let Some(offset) = text
        .strip_prefix("UTC+")
        .or_else(|| text.strip_prefix("UTC-"))
    else {
        return false;
    };
    offset.split_once(':').is_some_and(|(h, m)| {
        pair(h)
            .zip(pair(m))
            .is_some_and(|(h, m)| h <= 14 && m < 60 && (h < 14 || m == 0))
    })
}

fn zone(text: &str) -> bool {
    text == "local"
        || fixed(text)
        || (text.len() <= 80
            && text.contains('/')
            && text.split('/').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'+'))
            }))
}

const SHARED: &str = include_str!("clock_shared.js");
const EVENTS: &str = include_str!("clock_events.js");
const LAYOUT: &str = include_str!("clock_widget_layout.js");
const MOTION: &str = include_str!("clock_motion.js");

pub fn prepare(layer: &mut Value) {
    if let Some(text) = layer.get_mut("text") {
        expand(text, "/*CLOCK_SHARED*/", SHARED);
        expand(
            text,
            "/*CLOCK_PRESENTATION*/",
            MOTION.split_once("export function update()").unwrap().0,
        );
    }
    let calendar_click = include_str!("clock_calendar_click.js");
    if has(&layer["text"], "/*CLOCK_CALENDAR_CLICK*/") {
        expand(
            &mut layer["text"],
            "/*CLOCK_CALENDAR_CLICK*/",
            &format!("{SHARED}\n{EVENTS}\n{calendar_click}"),
        );
    }
    if has(&layer["text"], "/*CLOCK_TEXT*/") {
        let helpers = match layer["name"].as_str().unwrap_or_default() {
            "World clocks readout" => concat!(
                "engine.registerAsset('fonts/resonant_kit/NotoSansArabic-Regular.ttf');\n",
                "engine.registerAsset('fonts/RobotoMono-Regular.ttf');\n",
                include_str!("clock_zones.js"),
            ),
            "Countdown readout" => include_str!("clock_zones.js"),
            name if name.starts_with("Pomodoro ") => include_str!("clock_pomodoro.js"),
            "Calendar event list" => EVENTS,
            _ => "",
        };
        let widget = include_str!("clock_widget_text.js");
        expand(
            &mut layer["text"],
            "/*CLOCK_TEXT*/",
            &format!("{SHARED}\n{helpers}\n{widget}"),
        );
    }
    for (marker, requirement) in [
        ("/*CLOCK_LAYOUT*/", ""),
        (
            "/*CLOCK_LAYOUT_RINGS*/",
            " && clockProperty('time_progress_style', 'bars') === 'rings'",
        ),
        (
            "/*CLOCK_LAYOUT_BARS*/",
            " && clockProperty('time_progress_style', 'bars') === 'bars'",
        ),
    ] {
        if has(&layer["visible"], marker) {
            let layout = LAYOUT.replace(
                "widgetAllowed(widgetId);",
                &format!("widgetAllowed(widgetId){requirement};"),
            );
            expand(
                &mut layer["visible"],
                marker,
                &format!("{SHARED}\n{layout}"),
            );
        }
    }
    if has(&layer["visible"], "/*CLOCK_MARKER*/") {
        let marker = include_str!("clock_calendar_marker.js");
        expand(
            &mut layer["visible"],
            "/*CLOCK_MARKER*/",
            &format!("{SHARED}\n{EVENTS}\n{marker}"),
        );
    }
    if let Some(effects) = layer.get_mut("effects").and_then(Value::as_array_mut) {
        for effect in effects {
            let Some(pass) = effect.pointer_mut("/passes/0/constantshadervalues") else {
                continue;
            };
            for (key, marker, body) in [
                ("dial", "/*CLOCK_FACE*/", include_str!("clock_face.js")),
                ("hands", "/*CLOCK_HANDS*/", include_str!("clock_hands.js")),
                (
                    "geometry",
                    "/*CLOCK_GEOMETRY*/",
                    include_str!("clock_geometry.js"),
                ),
                ("motion", "/*CLOCK_MOTION*/", MOTION),
            ] {
                if has(&pass[key], marker) {
                    expand(&mut pass[key], marker, &format!("{SHARED}\n{body}"));
                }
            }
        }
    }
}

fn has(binding: &Value, marker: &str) -> bool {
    binding["script"]
        .as_str()
        .is_some_and(|code| code.contains(marker))
}

fn expand(binding: &mut Value, marker: &str, code: &str) {
    if has(binding, marker) {
        binding["script"] =
            Value::String(binding["script"].as_str().unwrap().replace(marker, code));
    }
}
