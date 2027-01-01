//! Attaches keyframe tracks to the scripts of the layers they animate.
//!
//! A layer keeps its original script, which still decides where the widget
//! belongs. The animation wraps it and is removed without a trace when the
//! track is deleted.

use super::{KeyframeTimeline, KeyframeTrackSet};
use anyhow::{Context, Result};
use serde_json::{Value, json};

const MARKER: &str = "\n/*CREATOR_KEYFRAMES:";
const PREFIX: &str = "Resonant Kit - ";

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Origin,
    Alpha,
    Flip,
}

impl Part {
    fn field(self) -> &'static str {
        match self {
            Self::Origin => "origin",
            Self::Alpha => "alpha",
            Self::Flip => "visible",
        }
    }

    fn script(self) -> &'static str {
        match self {
            Self::Origin => include_str!("origin.js"),
            Self::Alpha => include_str!("alpha.js"),
            Self::Flip => include_str!("flip.js"),
        }
    }

    fn animated_by(self, track: &KeyframeTrackSet) -> bool {
        match self {
            Self::Origin => !track.position.is_empty() || !track.scale.is_empty(),
            Self::Alpha => !track.opacity.is_empty(),
            Self::Flip => !track.is_empty(),
        }
    }
}

fn target(name: &str) -> Option<(&'static str, &'static [Part])> {
    let name = name.strip_prefix(PREFIX)?;
    Some(match name {
        "Custom title" | "Quote Arabic" | "Quote author" | "Quote panel" => {
            ("title", &[Part::Origin, Part::Alpha])
        }
        "Local clock" => ("clock", &[Part::Origin, Part::Alpha]),
        "Weekday and date" => ("date", &[Part::Origin, Part::Alpha]),
        "Flip clock" => ("flip_clock", &[Part::Flip]),
        _ if name.starts_with("Flip clock slot ") => ("flip_clock", &[Part::Alpha]),
        _ => return None,
    })
}

/// Updates every animated layer of a scene. Returns whether anything changed.
pub fn bind_scene(scene: &mut Value, timeline: &KeyframeTimeline) -> Result<bool> {
    let mut changed = false;
    for layer in scene["objects"]
        .as_array_mut()
        .context("Missing scene layers.")?
    {
        let Some((name, parts)) = layer["name"].as_str().and_then(target) else {
            continue;
        };
        let track = timeline.tracks.get(name);
        for &part in parts {
            let Some(field) = layer.get(part.field()) else {
                continue;
            };
            let mut next = unbind(field)?;
            if let Some(track) = track.filter(|track| part.animated_by(track))
                && let Some(bound) = bind(&next, part, track, name == "title")?
            {
                next = bound;
            }
            if next != *field {
                layer[part.field()] = next;
                changed = true;
            }
        }
    }
    Ok(changed)
}

fn bind(
    field: &Value,
    part: Part,
    track: &KeyframeTrackSet,
    grouped: bool,
) -> Result<Option<Value>> {
    let original = (!field["script"].is_string()).then(|| field.clone());
    let base = match field["script"].as_str() {
        Some(script) if script.contains("export function update(") => {
            let mut base = script.replace("export function update(", "function creatorBaseUpdate(");
            if base.contains("export function init(") {
                base = base.replace("export function init(", "function creatorBaseInit(");
            } else {
                base.push_str("\nconst creatorBaseInit = creatorBaseUpdate;");
            }
            base
        }
        // A script without an update function can't be animated safely.
        Some(_) => return Ok(None),
        None => {
            let value = field.get("value").unwrap_or(field);
            let constant = match part {
                Part::Origin => {
                    let mut numbers = value
                        .as_str()
                        .unwrap_or_default()
                        .split_whitespace()
                        .map(|n| n.parse::<f64>().unwrap_or_default());
                    let mut next = || numbers.next().unwrap_or_default();
                    format!("new Vec3({}, {}, {})", next(), next(), next())
                }
                Part::Alpha | Part::Flip => value.to_string(),
            };
            let value = match field["user"].as_str() {
                Some(key) => {
                    let key = serde_json::to_string(key)?;
                    format!("engine.userProperties[{key}] === undefined ? {constant} : engine.userProperties[{key}]")
                }
                None => constant,
            };
            format!(
                "'use strict';\nfunction creatorBaseUpdate() {{ return {value}; }}\nconst creatorBaseInit = creatorBaseUpdate;"
            )
        }
    };
    // The saved original sits in a comment, so it must not close it.
    let saved = serde_json::to_string(&original)?.replace("*/", "*\\/");
    let script = format!(
        "{base}{MARKER}{saved}*/\nconst creatorTrack = {};\nconst creatorShared = {grouped};\n{}{}",
        serde_json::to_string(track)?,
        include_str!("pose.js"),
        part.script(),
    );
    let mut bound = if field.is_object() {
        field.clone()
    } else {
        json!({"value": field})
    };
    bound["script"] = json!(script);
    Ok(Some(bound))
}

fn unbind(field: &Value) -> Result<Value> {
    let Some((base, rest)) = field["script"]
        .as_str()
        .and_then(|script| script.split_once(MARKER))
    else {
        return Ok(field.clone());
    };
    let (saved, _) = rest
        .split_once("*/")
        .context("An animated layer's script is damaged.")?;
    let original: Option<Value> =
        serde_json::from_str(saved).context("An animated layer's script is damaged.")?;
    let mut restored = field.clone();
    if let Some(mut original) = original {
        // The setting may have changed since the animation was attached.
        if original.is_object() && original.get("value").is_some() {
            original["value"] = field["value"].clone();
        }
        return Ok(original);
    }
    restored["script"] = json!(
        base.strip_suffix("\nconst creatorBaseInit = creatorBaseUpdate;")
            .unwrap_or(base)
            .replace("function creatorBaseUpdate(", "export function update(")
            .replace("function creatorBaseInit(", "export function init(")
    );
    Ok(restored)
}

#[cfg(test)]
mod tests {
    use super::super::Interpolation;
    use super::*;

    #[test]
    fn animation_wraps_layer_scripts_and_comes_off_cleanly() -> Result<()> {
        let plain = json!({"objects": [
            {"name": "Resonant Kit - Local clock",
             "origin": {"script": "'use strict';\nexport function init() { return 1; }\nexport function update() { return 2; }\n", "value": "1 2 3"},
             "alpha": {"user": "resonant_clock_opacity", "value": 0.8}},
            {"name": "Resonant Kit - Quote panel", "origin": "4 5 6", "alpha": 1},
            {"name": "My clock", "origin": "1 1 0", "alpha": 1}
        ]});
        let mut timeline = KeyframeTimeline::default();
        timeline.set_opacity_key("clock", 0.0, 0.0, Interpolation::Linear);
        timeline.set_position_key("clock", 1.0, 30.0, 10.0, Interpolation::Linear);
        timeline.set_scale_key("title", 0.0, 2.0, Interpolation::Hold);

        let mut scene = plain.clone();
        assert!(bind_scene(&mut scene, &timeline)?);
        let clock = &scene["objects"][0];
        let script = clock["origin"]["script"].as_str().unwrap();
        assert!(script.contains("function creatorBaseInit() { return 1; }"));
        assert_eq!(script.matches("export function update(").count(), 1);
        assert_eq!(clock["alpha"]["user"], "resonant_clock_opacity");
        // Only the scale is animated, so the panel's own opacity stays plain.
        assert!(scene["objects"][1]["origin"]["script"].is_string());
        assert_eq!(scene["objects"][1]["alpha"], 1);
        assert_eq!(scene["objects"][2], plain["objects"][2]);

        // Saving again changes nothing.
        assert!(!bind_scene(&mut scene, &timeline)?);

        // A setting changed while animated survives removal of the animation.
        scene["objects"][0]["alpha"]["value"] = json!(0.5);
        assert!(bind_scene(&mut scene, &KeyframeTimeline::default())?);
        let mut expected = plain;
        expected["objects"][0]["alpha"]["value"] = json!(0.5);
        assert_eq!(scene, expected);
        Ok(())
    }
}
