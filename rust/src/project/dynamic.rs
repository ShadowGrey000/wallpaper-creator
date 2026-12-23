use super::{Values, parse_color};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const PREFIX: &str = "resonant_dynamic_";

fn time(text: &str) -> bool {
    text.len() == 5
        && text.as_bytes()[2] == b':'
        && text
            .bytes()
            .enumerate()
            .all(|(i, b)| i == 2 || b.is_ascii_digit())
        && text[..2].parse::<u8>().is_ok_and(|n| n < 24)
        && text[3..].parse::<u8>().is_ok_and(|n| n < 60)
}

fn rows(text: &str) -> impl Iterator<Item = &str> {
    text.split(';').map(str::trim).filter(|row| !row.is_empty())
}

fn entry(row: &str) -> Option<(&str, &str)> {
    let (name, value) = row.split_once('=')?;
    let (name, value) = (name.trim(), value.trim());
    (!name.is_empty() && !value.is_empty() && !value.contains('=')).then_some((name, value))
}

fn number(text: &str, low: f32, high: f32) -> bool {
    text.bytes()
        .all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.'))
        && text.parse::<f32>().is_ok_and(|v| (low..=high).contains(&v))
}

pub fn valid_text(format: &str, text: &str) -> bool {
    let mut keys = BTreeSet::new();
    match format {
        "time" => time(text),
        "months" => {
            text.is_empty()
                || text.split_once('-').is_some_and(|(first, last)| {
                    [first, last].into_iter().all(|month| {
                        month.len() == 2
                            && month.bytes().all(|b| b.is_ascii_digit())
                            && month.parse::<u8>().is_ok_and(|n| (1..=12).contains(&n))
                    })
                })
        }
        "schedule" => rows(text)
            .all(|row| entry(row).is_some_and(|(start, _)| time(start) && keys.insert(start))),
        "styles" => rows(text).all(|row| {
            entry(row).is_some_and(|(name, grade)| {
                let parts: Vec<_> = grade.split('/').map(str::trim).collect();
                keys.insert(name)
                    && parts.len() == 3
                    && parse_color(&json!(parts[0])).is_some()
                    && parts[0].split_whitespace().all(|v| number(v, 0.0, 1.0))
                    && number(parts[1], -3.0, 3.0)
                    && number(parts[2], 0.0, 2.0)
            })
        }),
        "pool" => rows(text).all(|name| !name.contains('=')),
        _ => true,
    }
}

pub fn missing_styles(values: &Values) -> BTreeSet<&str> {
    let text = |key| {
        values
            .get(&format!("{PREFIX}{key}"))
            .and_then(Value::as_str)
            .unwrap_or("")
    };
    let names: BTreeSet<_> = rows(text("styles"))
        .filter_map(entry)
        .map(|(name, _)| name)
        .collect();
    rows(text("schedule"))
        .filter_map(entry)
        .map(|(_, name)| name)
        .chain(rows(text("pool")))
        .filter(|name| !names.contains(name))
        .collect()
}

fn wrap(layer: &mut Value, key: &str, default: Value, body: &str, transform: &str) {
    let original = layer.get(key).unwrap_or(&default);
    let mut binding = original.as_object().cloned().unwrap_or_default();
    let value = binding
        .entry("value")
        .or_insert_with(|| {
            if original.is_object() {
                default.clone()
            } else {
                original.clone()
            }
        })
        .clone();
    let fallback = if let Some(user) = binding.get("user") {
        format!("engine.userProperties[{}] ?? {value}", user)
    } else if key == "alpha" {
        value
            .as_str()
            .and_then(|v| v.parse::<f64>().ok())
            .map_or(value.to_string(), |v| v.to_string())
    } else {
        value.to_string()
    };
    let original_script = binding.get("script").and_then(Value::as_str).unwrap_or("");
    let has_init = original_script.contains("export function init(");
    let has_update = original_script.contains("export function update(");
    let script = original_script
        .replace("export function init(", "function creatorOriginalInit(")
        .replace("export function update(", "function creatorOriginalUpdate(");
    let base_value = if has_update {
        "creatorOriginalUpdate(value)"
    } else {
        &fallback
    };
    let init_value = if has_init {
        "creatorOriginalInit(value)"
    } else {
        base_value
    };
    binding.insert("script".into(), json!(format!(
        "{script}\n{body}\nexport function init(value) {{ return {transform}({init_value}); }}\nexport function update(value) {{ return {transform}({base_value}); }}\n"
    )));
    layer[key] = Value::Object(binding);
}

pub fn prepare_layer(layer: &mut Value) {
    let Some(name) = layer["name"].as_str() else {
        return;
    };
    let clickable = match name {
        "Custom title" => "p.resonant_title_click_quotes || p.resonant_widget_edit_mode",
        "Local clock" => "p.resonant_clock_click_stopwatch || p.resonant_widget_edit_mode",
        "Weekday and date" => "p.resonant_date_click_calendar || p.resonant_widget_edit_mode",
        n if n.starts_with("Flip clock ") => "p.resonant_clock_click_stopwatch",
        _ => "false",
    };
    let fade = matches!(
        name,
        "Custom title" | "Quote Arabic" | "Quote author" | "Local clock" | "Weekday and date"
    ) || name.starts_with("Flip clock ");
    let hide = fade
        || name == "Flip clock"
        || name == "Quote panel"
        || name.ends_with(" button")
        || name.starts_with("Calendar ")
        || matches!(name, "Cursor click pulse" | "Cursor trail" | "Custom cursor artwork");
    if fade {
        let size = layer["size"]
            .as_str()
            .unwrap_or("")
            .split_whitespace()
            .filter_map(|v| v.parse::<u32>().ok())
            .collect::<Vec<_>>();
        let body = include_str!("dynamic_widget.js")
            .replace("/*CREATOR_CLICKABLE*/", clickable)
            .replace(
                "/*CREATOR_WIDTH*/",
                &size.first().copied().unwrap_or(0).to_string(),
            )
            .replace(
                "/*CREATOR_HEIGHT*/",
                &size.get(1).copied().unwrap_or(0).to_string(),
            );
        wrap(layer, "alpha", json!(1), &body, "creatorProximity");
    }
    if hide {
        wrap(
            layer,
            "visible",
            json!(true),
            "function creatorVisible(base) { return base && !(shared.resonantDynamic && shared.resonantDynamic.hidden); }",
            "creatorVisible",
        );
    }
    if layer["name"] == "Custom title"
        && let Some(script) = layer["text"]["script"].as_str()
    {
        layer["text"]["script"] = json!(script.replace(
            "if (shared.resonantMusic && shared.resonantMusic.replaceQuotes) {",
            "if ((shared.resonantMusic && shared.resonantMusic.replaceQuotes) || (shared.resonantDynamic && shared.resonantDynamic.hidden)) {",
        ));
    }
    if layer["name"] == "Audio spectrum"
        && let Some(script) = layer["alpha"]["script"].as_str()
    {
        layer["alpha"]["script"] = json!(script.replace(
            "if (!enabled || opacity <= 0)",
            "if (!enabled || opacity <= 0 || (shared.resonantDynamic && shared.resonantDynamic.hidden))",
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_schedules_and_reports_deleted_styles() {
        assert!(valid_text("schedule", "22:00=Evening; 06:00=Day"));
        assert!(!valid_text("schedule", "22:00=Evening;22:00=Day"));
        assert!(!valid_text("time", "é🕛"));
        assert!(!valid_text("time", "24:00"));
        assert!(valid_text("months", "12-02"));
        assert!(!valid_text("months", "00-12"));
        assert!(!valid_text("styles", "Bright=1 1 1 / 4 / 1"));
        let values = json!({
            "resonant_dynamic_styles": "Day=1 1 1 / 0.3 / 1",
            "resonant_dynamic_schedule": "22:00=Deleted;06:00=Day",
            "resonant_dynamic_pool": "Day;Deleted;Unavailable"
        });
        assert_eq!(
            missing_styles(values.as_object().unwrap()),
            BTreeSet::from(["Deleted", "Unavailable"])
        );
    }
}
