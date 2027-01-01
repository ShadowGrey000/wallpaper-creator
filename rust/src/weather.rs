//! Live local weather: reads the current conditions for a chosen place and
//! sets the rain, snow, wind, fog and lightning of the active wallpapers.
//!
//! It runs only while the person has it turned on, as a small tray helper.
//! The place goes to Open-Meteo and nowhere else.

mod helper;
pub use helper::{refresh, running, serve, start, start_with_windows, starts_with_windows, stop, turn_off};

use crate::{media, net, project::{self, Values}, support};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub const MINUTES: u64 = 15;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub place: Option<Place>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    pub checked: u64,
    pub text: String,
    pub error: bool,
}

pub fn folder() -> Result<PathBuf> {
    Ok(support::data_folder().context("Windows has no local app folder.")?.join("weather"))
}

fn read<T: Default + for<'a> Deserialize<'a>>(name: &str) -> T {
    folder()
        .and_then(|folder| project::read_json(&folder.join(name)))
        .ok()
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}

fn write(name: &str, value: &impl Serialize) -> Result<()> {
    let folder = folder()?;
    fs::create_dir_all(&folder)?;
    project::write_json(&folder.join(name), &serde_json::to_value(value)?)
}

pub fn config() -> Config {
    read("config.json")
}

pub fn save_config(config: &Config) -> Result<()> {
    write("config.json", config)
}

pub fn status() -> Status {
    read("status.json")
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

pub fn search(name: &str, cancel: &AtomicBool) -> Result<Vec<Place>> {
    // The service finds Arabic names only when asked in Arabic.
    let arabic = name.chars().any(|letter| matches!(letter, '\u{600}'..='\u{6ff}'));
    let answer = net::json(
        &format!(
            "https://geocoding-api.open-meteo.com/v1/search?count=8&language={}&name={}",
            if arabic { "ar" } else { "en" },
            net::encode(name.trim())
        ),
        cancel,
    )?;
    let places: Vec<_> = answer["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|found| {
            let parts: Vec<_> = ["name", "admin1", "country"]
                .iter()
                .filter_map(|key| found[*key].as_str())
                .collect();
            Some(Place {
                name: parts.join(", "),
                latitude: found["latitude"].as_f64()?,
                longitude: found["longitude"].as_f64()?,
            })
        })
        .collect();
    ensure!(!places.is_empty(), "No place has that name. Try the nearest city.");
    Ok(places)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conditions {
    /// WMO weather code.
    pub code: u64,
    /// Millimeters per hour.
    pub precipitation: f64,
    /// Meters per second.
    pub wind: f64,
    /// Where the wind comes from, in degrees clockwise from north.
    pub wind_from: f64,
}

impl Conditions {
    fn read(answer: &Value) -> Result<Self> {
        let current = &answer["current"];
        let interval = current["interval"].as_f64().filter(|s| *s > 0.0).unwrap_or(900.0);
        Ok(Self {
            code: current["weather_code"].as_u64().context("The weather service sent no conditions.")?,
            precipitation: current["precipitation"].as_f64().unwrap_or(0.0) * 3600.0 / interval,
            wind: current["wind_speed_10m"].as_f64().unwrap_or(0.0),
            wind_from: current["wind_direction_10m"].as_f64().unwrap_or(0.0),
        })
    }

    fn rain(self) -> bool {
        matches!(self.code, 51..=67 | 80..=82 | 95..=99)
    }

    fn snow(self) -> bool {
        matches!(self.code, 71..=77 | 85 | 86)
    }

    fn fog(self) -> bool {
        matches!(self.code, 45 | 48)
    }

    fn thunder(self) -> bool {
        matches!(self.code, 95..=99)
    }

    pub fn label(self) -> &'static str {
        match self.code {
            _ if self.thunder() => "Thunderstorm",
            _ if self.snow() => "Snow",
            51..=57 => "Drizzle",
            _ if self.rain() => "Rain",
            _ if self.fog() => "Fog",
            0 | 1 => "Clear",
            _ => "Cloudy",
        }
    }

    /// Wallpaper settings for this weather. Everything else, such as colors and
    /// quality, stays as the person set it.
    pub fn values(self) -> Values {
        // Light weather should still show, and a downpour shouldn't hide the wallpaper.
        let heavy = match self.code {
            55 | 57 | 65 | 67 | 75 | 82 | 86 | 99 => 0.7,
            53 | 63 | 73 | 81 | 95..=98 => 0.5,
            _ => 0.3,
        };
        let amount = (self.precipitation / 10.0).clamp(0.0, 1.0).max(heavy);
        let strength = (self.wind / 18.0).clamp(0.0, 1.0);
        // The screen shows east on the right, so only that part of the wind is visible.
        let east = -self.wind_from.to_radians().sin();
        let mut values = Values::new();
        let mut set = |key: &str, value: Value| {
            values.insert(format!("resonant_{key}"), value);
        };
        set("rain_enabled", json!(self.rain()));
        set("snow_enabled", json!(self.snow()));
        if self.rain() {
            set("rain_density", json!(round(amount)));
            set("rain_speed", json!((850.0 + 450.0 * amount).round()));
            set("rain_angle", json!((east * strength * 50.0).round()));
        }
        if self.snow() {
            set("snow_density", json!(round(amount)));
        }
        set("wind_speed", json!(round(strength * east.abs().max(0.3))));
        set("wind_direction", json!(if east < 0.0 { 180 } else { 0 }));
        set("lightning_enabled", json!(self.thunder()));
        if self.fog() {
            set("show_fog", json!(true));
            set("fog_opacity", json!(0.6));
        }
        values
    }
}

fn round(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

pub fn conditions(place: &Place, cancel: &AtomicBool) -> Result<Conditions> {
    // Two decimals are about one kilometer, which is all the forecast needs.
    let answer = net::json(
        &format!(
            "https://api.open-meteo.com/v1/forecast?latitude={:.2}&longitude={:.2}&current=weather_code,precipitation,wind_speed_10m,wind_direction_10m&wind_speed_unit=ms",
            place.latitude, place.longitude
        ),
        cancel,
    )?;
    Conditions::read(&answer)
}

/// Settings every weather update may touch. Their earlier values are kept so
/// that turning live weather off puts them back.
const TOUCHED: [&str; 11] = [
    "resonant_rain_enabled",
    "resonant_rain_density",
    "resonant_rain_speed",
    "resonant_rain_angle",
    "resonant_snow_enabled",
    "resonant_snow_density",
    "resonant_wind_speed",
    "resonant_wind_direction",
    "resonant_show_fog",
    "resonant_fog_opacity",
    "resonant_lightning_enabled",
];

/// Earlier values by wallpaper file and display.
type Originals = BTreeMap<String, Values>;

struct Target {
    location: String,
    file: String,
    /// The wallpaper's weather settings before any live update.
    own: Values,
}

fn same_file(a: &str, b: &str) -> bool {
    let plain = |path: &str| path.replace('\\', "/").to_lowercase();
    plain(a) == plain(b)
}

/// Creator wallpapers that Wallpaper Engine shows now, one per display.
fn targets(config: &Value) -> Vec<Target> {
    let Ok(account) = std::env::var("USERNAME") else {
        return Vec::new();
    };
    let account = &config[account];
    let Some(shown) = account["general"]["wallpaperconfig"]["selectedwallpapers"].as_object()
    else {
        return Vec::new();
    };
    shown
        .iter()
        .filter_map(|(location, entry)| {
            let file = entry["file"].as_str()?;
            let metadata = project::read_json(&Path::new(file).with_file_name("project.json")).ok()?;
            let specs = metadata["general"]["properties"].as_object()?;
            specs.get("resonant_rain_enabled")?;
            let changed = account["wproperties"].as_object().and_then(|all| {
                all.iter()
                    .find(|(path, _)| same_file(path, file))
                    .map(|(_, displays)| &displays[location])
            });
            let own = TOUCHED
                .iter()
                .filter_map(|key| {
                    let spec = specs.get(*key)?;
                    let value = changed
                        .and_then(|values| values.get(*key))
                        .unwrap_or(&spec["value"]);
                    Some(((*key).to_owned(), value.clone()))
                })
                .collect();
            Some(Target { location: location.clone(), file: file.to_owned(), own })
        })
        .collect()
}

fn original_key(target: &Target) -> String {
    format!("{}|{}", target.location, target.file.replace('\\', "/").to_lowercase())
}

/// What to send to a wallpaper: the weather on top of its own settings. Only
/// settings the wallpaper has are included.
fn blend(own: &Values, weather: &Values) -> Values {
    own.iter()
        .map(|(key, value)| (key.clone(), weather.get(key).unwrap_or(value).clone()))
        .collect()
}

fn send(engine: &Path, location: &str, values: &Values, cancel: &AtomicBool) -> Result<()> {
    let executable = crate::engine::running(engine).context("Wallpaper Engine is not running.")?;
    let mut command = media::command(executable);
    command.current_dir(engine).args([
        "-control",
        "applyProperties",
        "-properties",
        &crate::engine::properties_argument(values)?,
        "-location",
        location,
    ]);
    media::run(command, cancel, Some(Duration::from_secs(8)), |_| {})?;
    Ok(())
}

fn engine_config(engine: &Path) -> Result<Value> {
    project::read_json(&engine.join("config.json"))
}

/// Sends the weather to every active wallpaper. Returns how many were updated.
fn apply(engine: &Path, weather: Conditions, cancel: &AtomicBool) -> Result<usize> {
    let mut originals: Originals = read("originals.json");
    let found = targets(&engine_config(engine)?);
    for target in &found {
        originals
            .entry(original_key(target))
            .or_insert_with(|| target.own.clone());
    }
    // Saved first, so the earlier values survive even if the PC loses power.
    write("originals.json", &originals)?;
    let values = weather.values();
    for target in &found {
        let own = &originals[&original_key(target)];
        send(engine, &target.location, &blend(own, &values), cancel)?;
    }
    Ok(found.len())
}

/// Puts the earlier settings back on the wallpapers that are still shown.
fn restore(engine: &Path, cancel: &AtomicBool) -> Result<()> {
    let mut originals: Originals = read("originals.json");
    for target in targets(&engine_config(engine)?) {
        let key = original_key(&target);
        if let Some(own) = originals.get(&key) {
            send(engine, &target.location, own, cancel)?;
            originals.remove(&key);
        }
    }
    write("originals.json", &originals)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs the internet"]
    fn the_weather_service_still_answers_as_expected() -> Result<()> {
        let cancel = AtomicBool::new(false);
        let places = search("القاهرة", &cancel)?;
        let place = places.first().context("no place")?;
        assert!((place.latitude - 30.0).abs() < 1.0 && (place.longitude - 31.2).abs() < 1.0);
        assert!(search("zzzzqqqqxxxx", &cancel).is_err());
        assert!(!search("Cairo", &cancel)?.is_empty());
        conditions(place, &cancel)?;
        Ok(())
    }

    fn weather(code: u64, precipitation: f64, wind: f64, wind_from: f64) -> Conditions {
        Conditions { code, precipitation, wind, wind_from }
    }

    #[test]
    fn current_conditions_become_wallpaper_settings() -> Result<()> {
        let answer = json!({"current": {
            "interval": 900, "weather_code": 63, "precipitation": 1.5,
            "wind_speed_10m": 9.0, "wind_direction_10m": 270
        }});
        let rain = Conditions::read(&answer)?;
        assert_eq!(rain.precipitation, 6.0);
        let values = rain.values();
        assert_eq!(values["resonant_rain_enabled"], true);
        assert_eq!(values["resonant_snow_enabled"], false);
        assert_eq!(values["resonant_rain_density"], 0.6);
        // A west wind blows to the right of the screen.
        assert_eq!(values["resonant_wind_direction"], 0);
        assert_eq!(values["resonant_rain_angle"], 25.0);
        assert_eq!(weather(63, 0.0, 9.0, 90.0).values()["resonant_wind_direction"], 180);

        let snow = weather(75, 0.0, 2.0, 0.0);
        assert_eq!(snow.label(), "Snow");
        assert_eq!(snow.values()["resonant_snow_density"], 0.7);
        let clear = weather(0, 0.0, 1.0, 0.0).values();
        assert_eq!(clear["resonant_rain_enabled"], false);
        assert!(!clear.contains_key("resonant_fog_opacity"));
        assert_eq!(weather(95, 3.0, 5.0, 0.0).values()["resonant_lightning_enabled"], true);
        assert!(Conditions::read(&json!({"error": true})).is_err());
        Ok(())
    }

    #[test]
    fn weather_covers_only_known_settings_and_keeps_the_rest() {
        let own = json!({"resonant_rain_enabled": false, "resonant_rain_density": 0.9, "resonant_show_fog": true});
        let own = own.as_object().unwrap();
        let sent = blend(own, &weather(0, 0.0, 1.0, 0.0).values());
        assert_eq!(&sent, own);
        let sent = blend(own, &weather(61, 0.5, 1.0, 0.0).values());
        assert_eq!(sent["resonant_rain_enabled"], true);
        assert_eq!(sent["resonant_rain_density"], 0.3);
        assert_eq!(sent.len(), 3);
    }

    #[test]
    fn active_wallpapers_and_their_changed_settings_are_found() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let scene = folder.path().join("scene.json");
        project::write_json(
            &folder.path().join("project.json"),
            &json!({"general": {"properties": {
                "resonant_rain_enabled": {"value": false},
                "resonant_rain_density": {"value": 0.5},
                "resonant_title_text": {"value": "Hi"}
            }}}),
        )?;
        let file = scene.to_string_lossy().replace('\\', "/");
        let other = file.to_uppercase();
        let config = json!({std::env::var("USERNAME").unwrap_or_default(): {
            "general": {"wallpaperconfig": {"selectedwallpapers": {
                "Monitor0": {"file": file},
                "Monitor1": {"file": "C:/missing/scene.json"}
            }}},
            "wproperties": {other: {"Monitor0": {"resonant_rain_density": 0.8}}}
        }});
        if std::env::var_os("USERNAME").is_some() {
            let found = targets(&config);
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].location, "Monitor0");
            assert_eq!(found[0].own["resonant_rain_density"], 0.8);
            assert_eq!(found[0].own["resonant_rain_enabled"], false);
            assert_eq!(found[0].own.len(), 2);
        }
        Ok(())
    }
}
