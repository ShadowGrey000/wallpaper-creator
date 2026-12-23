//! 17.10 Web wallpaper export prototype.
//!
//! Separate offline local HTML/CSS/JS output type (`type: "web"`) with
//! pre-export feature compatibility reporting, Wallpaper Engine
//! `wallpaperPropertyListener` mapping, optional 17.11 keyframe playback,
//! and strict preservation of existing Scene exports.

use crate::advanced::keyframes::KeyframeTimeline;
use crate::project::Values;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MappedProperty {
    pub scene_key: String,
    pub web_property: String,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UnsupportedFeature {
    pub scene_key: String,
    pub feature_name: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WebCompatibilityReport {
    pub output_type: String,
    pub offline_only: bool,
    pub preserves_scene_export: bool,
    pub supported_properties: Vec<MappedProperty>,
    pub unsupported_scene_features: Vec<UnsupportedFeature>,
}

#[derive(Debug, Clone)]
pub struct WebExportRequest {
    pub title: String,
    pub output_dir: PathBuf,
    pub values: Values,
    pub local_asset: Option<PathBuf>,
    pub keyframes: Option<KeyframeTimeline>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebExportResult {
    pub output_dir: PathBuf,
    pub project_json: PathBuf,
    pub index_html: PathBuf,
    pub style_css: PathBuf,
    pub app_js: PathBuf,
    pub asset_relative_path: String,
    pub report: WebCompatibilityReport,
}

/// Inspects Scene settings before export and reports both mapped Web
/// properties and unsupported Scene-only shaders/particles/effects.
pub fn analyze_compatibility(values: &Values) -> WebCompatibilityReport {
    let supported_properties = vec![
        MappedProperty {
            scene_key: "resonant_show_clock".into(),
            web_property: "web_show_clock".into(),
            summary: "Digital clock visibility".into(),
        },
        MappedProperty {
            scene_key: "resonant_clock_24h".into(),
            web_property: "web_clock_24h".into(),
            summary: "24-hour vs 12-hour clock format".into(),
        },
        MappedProperty {
            scene_key: "resonant_clock_seconds".into(),
            web_property: "web_clock_seconds".into(),
            summary: "Show seconds in clock readout".into(),
        },
        MappedProperty {
            scene_key: "resonant_clock_size".into(),
            web_property: "web_clock_scale".into(),
            summary: "Clock typography scale".into(),
        },
        MappedProperty {
            scene_key: "resonant_clock_offset_x / y".into(),
            web_property: "web_clock_offset_x / y".into(),
            summary: "Clock horizontal and vertical offset".into(),
        },
        MappedProperty {
            scene_key: "resonant_clock_color".into(),
            web_property: "web_clock_color".into(),
            summary: "Clock foreground color".into(),
        },
        MappedProperty {
            scene_key: "resonant_show_date".into(),
            web_property: "web_show_date".into(),
            summary: "Local weekday and date readout".into(),
        },
        MappedProperty {
            scene_key: "resonant_custom_title".into(),
            web_property: "web_custom_title".into(),
            summary: "Custom title text overlay".into(),
        },
        MappedProperty {
            scene_key: "keyframes.json (17.11)".into(),
            web_property: "CREATOR_WEB_KEYFRAMES".into(),
            summary: "Position, opacity, and scale keyframe tracks".into(),
        },
    ];

    let scene_only_checks: &[(&str, &str, &str)] = &[
        ("resonant_bloom_enabled", "Bloom shader", "Wallpaper Engine HLSL post-process shader is Scene-only."),
        ("resonant_glitch_enabled", "Glitch shader", "Wallpaper Engine HLSL post-process shader is Scene-only."),
        ("resonant_rain_enabled", "Rain streaks", "SceneScript vertex-buffer rain layer is Scene-only."),
        ("resonant_rain_glass_enabled", "Rain on glass", "Wallpaper Engine refraction shader is Scene-only."),
        ("resonant_water_ripples_enabled", "Water ripples", "Wallpaper Engine ripple shader is Scene-only."),
        ("resonant_show_fog", "Fog particles", "Wallpaper Engine particle system (.json) is Scene-only."),
        ("resonant_show_dust", "Dust particles", "Wallpaper Engine particle system (.json) is Scene-only."),
        ("resonant_crt_enabled", "CRT display", "Wallpaper Engine CRT shader is Scene-only."),
        ("resonant_vhs_enabled", "VHS effect", "Wallpaper Engine VHS shader is Scene-only."),
        ("resonant_dof_enabled", "Depth of field", "Wallpaper Engine DOF shader is Scene-only."),
        ("resonant_ca_enabled", "Chromatic aberration", "Wallpaper Engine CA shader is Scene-only."),
        ("resonant_flare_enabled", "Lens flare", "Wallpaper Engine lens flare shader is Scene-only."),
        ("resonant_dream_enabled", "Dream diffusion", "Wallpaper Engine diffusion shader is Scene-only."),
        ("resonant_kaleido_enabled", "Kaleidoscope", "Wallpaper Engine kaleidoscope shader is Scene-only."),
        ("resonant_pixel_enabled", "Pixelation", "Wallpaper Engine pixelation shader is Scene-only."),
        ("resonant_selmono_enabled", "Selective monochrome", "Wallpaper Engine selective monochrome shader is Scene-only."),
        ("resonant_lut_enabled", "3D LUT grading", "Wallpaper Engine 3D LUT texture shader is Scene-only."),
        ("resonant_visualizer_enabled", "Audio spectrum visualizer", "Scene audio buffer shader binding is Scene-only."),
        ("resonant_cursor_flashlight_enabled", "Cursor flashlight", "Scene pointer shader is Scene-only."),
        ("resonant_cursor_distort_enabled", "Cursor distortion", "Scene pointer distortion shader is Scene-only."),
    ];

    let mut unsupported_scene_features = Vec::new();
    for &(key, name, reason) in scene_only_checks {
        if values.get(key).and_then(Value::as_bool).unwrap_or(false) {
            unsupported_scene_features.push(UnsupportedFeature {
                scene_key: key.into(),
                feature_name: name.into(),
                reason: reason.into(),
            });
        }
    }

    WebCompatibilityReport {
        output_type: "web".into(),
        offline_only: true,
        preserves_scene_export: true,
        supported_properties,
        unsupported_scene_features,
    }
}

/// Exports a separate offline Web wallpaper (`type: "web"`) into `req.output_dir`.
/// Refuses to overwrite an existing Scene project (`scene.json`) so Scene
/// outputs always remain independent and untouched.
pub fn export_web_wallpaper(req: &WebExportRequest) -> Result<WebExportResult> {
    ensure!(
        !req.output_dir.join("scene.json").exists(),
        "Refusing to export Web wallpaper into an existing Scene project folder ({}). Choose a separate output folder.",
        req.output_dir.display()
    );

    let report = analyze_compatibility(&req.values);
    let assets_dir = req.output_dir.join("assets");
    fs::create_dir_all(&assets_dir)
        .with_context(|| format!("Failed to create {}", assets_dir.display()))?;

    let asset_relative_path = if let Some(src) = &req.local_asset {
        ensure!(src.is_file(), "Local asset does not exist: {}", src.display());
        let file_name = src
            .file_name()
            .and_then(|n| n.to_str())
            .map(sanitize_filename)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "backdrop.bin".into());
        let dest = assets_dir.join(&file_name);
        fs::copy(src, &dest)
            .with_context(|| format!("Failed to copy local asset to {}", dest.display()))?;
        format!("assets/{file_name}")
    } else {
        let default_svg = assets_dir.join("backdrop.svg");
        fs::write(&default_svg, DEFAULT_OFFLINE_BACKDROP_SVG)
            .with_context(|| format!("Failed to write {}", default_svg.display()))?;
        "assets/backdrop.svg".into()
    };

    let show_clock = bool_setting(&req.values, "resonant_show_clock", true);
    let clock_24h = bool_setting(&req.values, "resonant_clock_24h", true);
    let clock_seconds = bool_setting(&req.values, "resonant_clock_seconds", false);
    let show_date = bool_setting(&req.values, "resonant_show_date", true);
    let clock_scale = (num_setting(&req.values, "resonant_clock_size", 18.0) / 18.0).clamp(0.4, 3.0);
    let offset_x = num_setting(&req.values, "resonant_clock_offset_x", 0.0);
    let offset_y = num_setting(&req.values, "resonant_clock_offset_y", 0.0);
    let clock_color_hex = color_setting(&req.values, "resonant_clock_color", "#f2f5fa");
    let clock_color_we = hex_to_we_rgb(&clock_color_hex);
    let custom_title = str_setting(&req.values, "resonant_custom_title", &req.title);

    let project_json_value = json!({
        "title": req.title,
        "type": "web",
        "file": "index.html",
        "general": {
            "properties": {
                "web_show_clock": {
                    "type": "bool",
                    "text": "Show clock",
                    "value": show_clock
                },
                "web_clock_24h": {
                    "type": "bool",
                    "text": "24-hour clock",
                    "value": clock_24h
                },
                "web_clock_seconds": {
                    "type": "bool",
                    "text": "Show seconds",
                    "value": clock_seconds
                },
                "web_show_date": {
                    "type": "bool",
                    "text": "Show date",
                    "value": show_date
                },
                "web_clock_scale": {
                    "type": "slider",
                    "text": "Clock scale",
                    "min": 0.4,
                    "max": 3.0,
                    "value": clock_scale
                },
                "web_clock_offset_x": {
                    "type": "slider",
                    "text": "Clock X offset",
                    "min": -600,
                    "max": 600,
                    "value": offset_x
                },
                "web_clock_offset_y": {
                    "type": "slider",
                    "text": "Clock Y offset",
                    "min": -400,
                    "max": 400,
                    "value": offset_y
                },
                "web_clock_color": {
                    "type": "color",
                    "text": "Clock color",
                    "value": clock_color_we
                },
                "web_custom_title": {
                    "type": "textinput",
                    "text": "Custom title",
                    "value": custom_title
                }
            }
        }
    });

    let initial_config = json!({
        "showClock": show_clock,
        "clock24h": clock_24h,
        "clockSeconds": clock_seconds,
        "showDate": show_date,
        "clockScale": clock_scale,
        "offsetX": offset_x,
        "offsetY": offset_y,
        "clockColor": clock_color_hex,
        "customTitle": custom_title,
        "backdropAsset": asset_relative_path
    });

    let keyframes_json = match &req.keyframes {
        Some(kf) if !kf.is_empty() => serde_json::to_string(kf)?,
        _ => "null".into(),
    };

    let index_html_str = render_index_html(&req.title, &asset_relative_path);
    let style_css_str = render_style_css();
    let app_js_str = render_app_js(&serde_json::to_string_pretty(&initial_config)?, &keyframes_json);

    let project_json = req.output_dir.join("project.json");
    let index_html = req.output_dir.join("index.html");
    let style_css = req.output_dir.join("style.css");
    let app_js = req.output_dir.join("app.js");
    let report_json = req.output_dir.join("compatibility-report.json");

    fs::write(&project_json, serde_json::to_string_pretty(&project_json_value)?)?;
    fs::write(&index_html, index_html_str)?;
    fs::write(&style_css, style_css_str)?;
    fs::write(&app_js, app_js_str)?;
    fs::write(&report_json, serde_json::to_string_pretty(&report)?)?;

    Ok(WebExportResult {
        output_dir: req.output_dir.clone(),
        project_json,
        index_html,
        style_css,
        app_js,
        asset_relative_path,
        report,
    })
}

fn sanitize_filename(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect::<String>()
        .trim_start_matches('.')
        .to_owned()
}

fn bool_setting(values: &Values, key: &str, default: bool) -> bool {
    values.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn num_setting(values: &Values, key: &str, default: f64) -> f64 {
    values
        .get(key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .unwrap_or(default)
}

fn str_setting(values: &Values, key: &str, default: &str) -> String {
    values
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or(default)
        .to_owned()
}

fn color_setting(values: &Values, key: &str, default_hex: &str) -> String {
    let Some(raw) = values.get(key).and_then(Value::as_str) else {
        return default_hex.to_owned();
    };
    let parts: Vec<f64> = raw
        .split_whitespace()
        .filter_map(|p| p.parse::<f64>().ok())
        .collect();
    if parts.len() == 3 {
        let r = (parts[0].clamp(0.0, 1.0) * 255.0).round() as u8;
        let g = (parts[1].clamp(0.0, 1.0) * 255.0).round() as u8;
        let b = (parts[2].clamp(0.0, 1.0) * 255.0).round() as u8;
        return format!("#{r:02x}{g:02x}{b:02x}");
    }
    if raw.starts_with('#') && raw.len() == 7 {
        return raw.to_owned();
    }
    default_hex.to_owned()
}

fn hex_to_we_rgb(hex: &str) -> String {
    let h = hex.trim_start_matches('#');
    if h.len() == 6
        && let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&h[0..2], 16),
            u8::from_str_radix(&h[2..4], 16),
            u8::from_str_radix(&h[4..6], 16),
        )
    {
        return format!(
            "{:.3} {:.3} {:.3}",
            r as f64 / 255.0,
            g as f64 / 255.0,
            b as f64 / 255.0
        );
    }
    "0.949 0.961 0.980".into()
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

const DEFAULT_OFFLINE_BACKDROP_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1920 1080">
  <defs>
    <radialGradient id="g" cx="50%" cy="42%" r="72%">
      <stop offset="0%" stop-color="#1e293b"/>
      <stop offset="100%" stop-color="#0b0f17"/>
    </radialGradient>
  </defs>
  <rect width="1920" height="1080" fill="url(#g)"/>
</svg>
"##;

fn render_index_html(title: &str, asset_rel: &str) -> String {
    let safe_title = escape_html(title);
    let safe_asset = escape_html(asset_rel);
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <meta http-equiv="Content-Security-Policy" content="default-src 'self' 'unsafe-inline' data:;">
  <title>{safe_title}</title>
  <link rel="stylesheet" href="style.css">
</head>
<body>
  <main id="stage" class="stage">
    <img id="backdrop" class="backdrop" src="{safe_asset}" alt="">
    <section id="clock-widget" class="clock-widget" aria-live="polite">
      <div id="custom-title" class="custom-title"></div>
      <div id="clock-time" class="clock-time">00:00</div>
      <div id="clock-date" class="clock-date"></div>
    </section>
  </main>
  <script src="app.js"></script>
</body>
</html>
"#
    )
}

fn render_style_css() -> String {
    r#":root {
  --clock-color: #f2f5fa;
  --clock-scale: 1;
  --clock-offset-x: 0px;
  --clock-offset-y: 0px;
}

* {
  box-sizing: border-box;
  margin: 0;
  padding: 0;
}

html, body {
  width: 100%;
  height: 100%;
  overflow: hidden;
  background: #0b0f17;
  color: var(--clock-color);
  font-family: "Segoe UI", system-ui, -apple-system, sans-serif;
}

.stage {
  position: relative;
  width: 100vw;
  height: 100vh;
  display: grid;
  place-items: center;
  overflow: hidden;
}

.backdrop {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: cover;
  user-select: none;
  pointer-events: none;
}

.clock-widget {
  position: relative;
  z-index: 2;
  text-align: center;
  color: var(--clock-color);
  transform: translate(var(--clock-offset-x), var(--clock-offset-y)) scale(var(--clock-scale));
  text-shadow: 0 4px 24px rgba(0, 0, 0, 0.45);
  will-change: transform, opacity;
}

.custom-title {
  font-size: 1.15rem;
  letter-spacing: 0.14em;
  text-transform: uppercase;
  opacity: 0.82;
  margin-bottom: 0.4rem;
}

.clock-time {
  font-size: clamp(3rem, 9vw, 7rem);
  font-weight: 600;
  letter-spacing: 0.04em;
  line-height: 1.05;
}

.clock-date {
  margin-top: 0.5rem;
  font-size: clamp(1rem, 2vw, 1.5rem);
  opacity: 0.85;
}
"#
    .to_owned()
}

fn render_app_js(initial_config_json: &str, keyframes_json: &str) -> String {
    format!(
        r#"'use strict';
// Offline Web wallpaper runtime generated by Wallpaper Creator (17.10).
const CREATOR_WEB_CONFIG = {initial_config_json};
const CREATOR_WEB_KEYFRAMES = {keyframes_json};

const state = Object.assign({{}}, CREATOR_WEB_CONFIG);

function parseWeColor(raw) {{
  if (typeof raw !== 'string') return null;
  const parts = raw.trim().split(/\s+/).map(Number);
  if (parts.length !== 3 || parts.some(n => !Number.isFinite(n))) return null;
  const ch = parts.map(v => Math.max(0, Math.min(255, Math.round(v * 255))));
  return '#' + ch.map(v => v.toString(16).padStart(2, '0')).join('');
}}

function ease(mode, u) {{
  if (mode === 'hold') return 0;
  if (mode === 'ease_in_out') return u * u * (3 - 2 * u);
  return u;
}}

function evalScalar(keys, t) {{
  if (!keys || keys.length === 0) return null;
  if (t <= keys[0].time_secs) return keys[0].value;
  const last = keys[keys.length - 1];
  if (t >= last.time_secs) return last.value;
  for (let i = 0; i < keys.length - 1; i++) {{
    const a = keys[i];
    const b = keys[i + 1];
    if (t >= a.time_secs && t <= b.time_secs) {{
      const span = b.time_secs - a.time_secs;
      if (span <= 1e-9 || a.interpolation === 'hold') return a.value;
      const u = ease(a.interpolation, (t - a.time_secs) / span);
      return a.value + (b.value - a.value) * u;
    }}
  }}
  return last.value;
}}

function evalPosition(keys, t) {{
  if (!keys || keys.length === 0) return null;
  if (t <= keys[0].time_secs) return [keys[0].x, keys[0].y];
  const last = keys[keys.length - 1];
  if (t >= last.time_secs) return [last.x, last.y];
  for (let i = 0; i < keys.length - 1; i++) {{
    const a = keys[i];
    const b = keys[i + 1];
    if (t >= a.time_secs && t <= b.time_secs) {{
      const span = b.time_secs - a.time_secs;
      if (span <= 1e-9 || a.interpolation === 'hold') return [a.x, a.y];
      const u = ease(a.interpolation, (t - a.time_secs) / span);
      return [a.x + (b.x - a.x) * u, a.y + (b.y - a.y) * u];
    }}
  }}
  return [last.x, last.y];
}}

function evaluateTargetKeyframes(target, timeSecs) {{
  if (!CREATOR_WEB_KEYFRAMES || !CREATOR_WEB_KEYFRAMES.tracks || !CREATOR_WEB_KEYFRAMES.tracks[target]) {{
    return null;
  }}
  const track = CREATOR_WEB_KEYFRAMES.tracks[target];
  let t = Number.isFinite(timeSecs) ? Math.max(0, timeSecs) : 0;
  if (track.looping && track.duration_secs > 0) t = t % track.duration_secs;
  return {{
    position: evalPosition(track.position, t),
    opacity: evalScalar(track.opacity, t),
    scale: evalScalar(track.scale, t)
  }};
}}

function evaluateClockKeyframes(timeSecs) {{
  return evaluateTargetKeyframes('clock', timeSecs);
}}

function formatClock(now) {{
  let h = now.getHours();
  const m = String(now.getMinutes()).padStart(2, '0');
  const s = String(now.getSeconds()).padStart(2, '0');
  let suffix = '';
  if (!state.clock24h) {{
    suffix = h >= 12 ? ' PM' : ' AM';
    h = h % 12 || 12;
  }}
  const hh = String(h).padStart(2, '0');
  return state.clockSeconds ? `${{hh}}:${{m}}:${{s}}${{suffix}}` : `${{hh}}:${{m}}${{suffix}}`;
}}

function render(now, elapsedSecs) {{
  if (typeof document === 'undefined') return;
  const widget = document.getElementById('clock-widget');
  const timeEl = document.getElementById('clock-time');
  const dateEl = document.getElementById('clock-date');
  const titleEl = document.getElementById('custom-title');
  if (!widget || !timeEl || !dateEl || !titleEl) return;

  widget.style.display = state.showClock ? 'block' : 'none';
  timeEl.textContent = formatClock(now || new Date());
  dateEl.style.display = state.showDate ? 'block' : 'none';
  dateEl.textContent = (now || new Date()).toLocaleDateString(undefined, {{
    weekday: 'long',
    month: 'long',
    day: 'numeric'
  }});
  titleEl.textContent = state.customTitle || '';
  titleEl.style.display = state.customTitle ? 'block' : 'none';

  let x = Number(state.offsetX) || 0;
  let y = Number(state.offsetY) || 0;
  let scale = Number(state.clockScale) || 1;
  let opacity = 1;

  const kf = evaluateClockKeyframes(elapsedSecs || 0);
  if (kf) {{
    if (kf.position) {{ x += kf.position[0]; y += kf.position[1]; }}
    if (kf.scale !== null) scale *= kf.scale;
    if (kf.opacity !== null) opacity = kf.opacity;
  }}

  widget.style.color = state.clockColor || '#f2f5fa';
  widget.style.opacity = String(opacity);
  widget.style.transform = `translate(${{x}}px, ${{y}}px) scale(${{scale}})`;

  const applySubTrack = (el, target) => {{
    const sub = evaluateTargetKeyframes(target, elapsedSecs || 0);
    if (!sub) return;
    if (sub.opacity !== null) el.style.opacity = String(sub.opacity);
    const tx = sub.position ? sub.position[0] : 0;
    const ty = sub.position ? sub.position[1] : 0;
    const sc = sub.scale !== null ? sub.scale : 1;
    el.style.transform = `translate(${{tx}}px, ${{ty}}px) scale(${{sc}})`;
  }};
  applySubTrack(titleEl, 'title');
  applySubTrack(dateEl, 'date');
}}

const startMs = Date.now();
function tick() {{
  render(new Date(), (Date.now() - startMs) / 1000);
}}

if (typeof window !== 'undefined') {{
  window.wallpaperPropertyListener = {{
    applyUserProperties(props) {{
      if (!props) return;
      if (props.web_show_clock) state.showClock = Boolean(props.web_show_clock.value);
      if (props.web_clock_24h) state.clock24h = Boolean(props.web_clock_24h.value);
      if (props.web_clock_seconds) state.clockSeconds = Boolean(props.web_clock_seconds.value);
      if (props.web_show_date) state.showDate = Boolean(props.web_show_date.value);
      if (props.web_clock_scale) state.clockScale = Number(props.web_clock_scale.value) || 1;
      if (props.web_clock_offset_x) state.offsetX = Number(props.web_clock_offset_x.value) || 0;
      if (props.web_clock_offset_y) state.offsetY = Number(props.web_clock_offset_y.value) || 0;
      if (props.web_clock_color) {{
        const hex = parseWeColor(props.web_clock_color.value);
        if (hex) state.clockColor = hex;
      }}
      if (props.web_custom_title) state.customTitle = String(props.web_custom_title.value || '');
      tick();
    }}
  }};
  if (typeof document !== 'undefined') {{
    tick();
    if (CREATOR_WEB_KEYFRAMES && typeof requestAnimationFrame === 'function') {{
      const rafLoop = () => {{
        tick();
        requestAnimationFrame(rafLoop);
      }};
      requestAnimationFrame(rafLoop);
    }} else if (typeof setInterval === 'function') {{
      setInterval(tick, 1000);
    }}
  }}
}}
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::advanced::keyframes::Interpolation;
    use crate::project::{self, Kit};
    use tempfile::tempdir;

    #[test]
    fn reports_supported_and_unsupported_scene_features_before_export() {
        let mut values = Values::new();
        values.insert("resonant_show_clock".into(), json!(true));
        values.insert("resonant_bloom_enabled".into(), json!(true));
        values.insert("resonant_rain_enabled".into(), json!(true));
        values.insert("resonant_crt_enabled".into(), json!(true));

        let report = analyze_compatibility(&values);
        assert_eq!(report.output_type, "web");
        assert!(report.offline_only);
        assert!(report.preserves_scene_export);
        assert!(!report.supported_properties.is_empty());
        let unsupported_keys: Vec<_> = report
            .unsupported_scene_features
            .iter()
            .map(|u| u.scene_key.as_str())
            .collect();
        assert!(unsupported_keys.contains(&"resonant_bloom_enabled"));
        assert!(unsupported_keys.contains(&"resonant_rain_enabled"));
        assert!(unsupported_keys.contains(&"resonant_crt_enabled"));
    }

    #[test]
    fn exports_offline_clock_with_local_asset_and_preserves_scene_export() -> Result<()> {
        let temp = tempdir()?;
        let local_img = temp.path().join("custom-bg.svg");
        fs::write(&local_img, DEFAULT_OFFLINE_BACKDROP_SVG)?;

        let web_dir = temp.path().join("web-clock");
        let mut values = Values::new();
        values.insert("resonant_show_clock".into(), json!(true));
        values.insert("resonant_clock_24h".into(), json!(true));
        values.insert("resonant_clock_seconds".into(), json!(true));
        values.insert("resonant_bloom_enabled".into(), json!(true));

        let mut kf = KeyframeTimeline::default();
        kf.set_opacity_key("clock", 0.0, 0.0, Interpolation::Linear);
        kf.set_opacity_key("clock", 2.0, 1.0, Interpolation::Linear);

        let result = export_web_wallpaper(&WebExportRequest {
            title: "Offline Clock Demo".into(),
            output_dir: web_dir.clone(),
            values,
            local_asset: Some(local_img),
            keyframes: Some(kf),
        })?;

        assert!(result.project_json.is_file());
        assert!(result.index_html.is_file());
        assert!(result.style_css.is_file());
        assert!(result.app_js.is_file());
        assert!(web_dir.join(&result.asset_relative_path).is_file());
        assert_eq!(result.report.unsupported_scene_features.len(), 1);

        let proj: Value = serde_json::from_str(&fs::read_to_string(&result.project_json)?)?;
        assert_eq!(proj["type"], "web");
        assert_eq!(proj["file"], "index.html");

        let html = fs::read_to_string(&result.index_html)?;
        let css = fs::read_to_string(&result.style_css)?;
        let js = fs::read_to_string(&result.app_js)?;
        for content in [&html, &css, &js] {
            assert!(!content.contains("http://"), "Web export must be 100% offline");
            assert!(!content.contains("https://"), "Web export must be 100% offline");
        }
        assert!(js.contains("wallpaperPropertyListener"));
        assert!(js.contains("CREATOR_WEB_KEYFRAMES"));

        // Verify existing Scene output still builds independently in its own directory,
        // and Web export refuses to overwrite a Scene project directory.
        let scene_dir = temp.path().join("scene-project");
        fs::create_dir_all(scene_dir.join("materials"))?;
        let kit_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../presets/control-resonant-1");
        let kit = Kit::load(kit_root)?;
        let scene_proj = project::new_scene(&scene_dir, "Scene Still Works", 1920, 1080, "preview.jpg", true)?;
        project::install(&scene_proj, &kit, true)?;
        let scene_meta = project::read_json(&scene_proj)?;
        assert_eq!(scene_meta["type"], "scene");
        assert!(scene_dir.join("scene.json").is_file());

        let overwrite_attempt = export_web_wallpaper(&WebExportRequest {
            title: "Should Not Clobber Scene".into(),
            output_dir: scene_dir,
            values: Values::new(),
            local_asset: None,
            keyframes: None,
        });
        assert!(overwrite_attempt.is_err());
        Ok(())
    }
}
