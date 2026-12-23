//! 17.01 Local weather prototype.
//!
//! Uses an explicit manually selected city and a mock provider by default,
//! maps precipitation, wind, and cloud cover directly to Guide 02 properties,
//! caches timestamped responses, respects provider refresh limits, labels
//! stale results, and reverts to local settings when the cache expires.

use crate::project::Values;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CitySelection {
    pub id: String,
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
}

impl CitySelection {
    pub fn seattle() -> Self {
        Self {
            id: "seattle-us".into(),
            name: "Seattle, US".into(),
            latitude: 47.6062,
            longitude: -122.3321,
        }
    }

    #[allow(dead_code)]
    pub fn reykjavik() -> Self {
        Self {
            id: "reykjavik-is".into(),
            name: "Reykjavik, IS".into(),
            latitude: 64.1466,
            longitude: -21.9426,
        }
    }

    #[allow(dead_code)]
    pub fn cairo() -> Self {
        Self {
            id: "cairo-eg".into(),
            name: "Cairo, EG".into(),
            latitude: 30.0444,
            longitude: 31.2357,
        }
    }

    #[allow(dead_code)]
    pub fn static_catalog() -> Vec<Self> {
        vec![Self::seattle(), Self::reykjavik(), Self::cairo()]
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum PrecipitationKind {
    None,
    Rain,
    Snow,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WeatherObservation {
    pub city_id: String,
    pub condition_label: String,
    pub precipitation_kind: PrecipitationKind,
    /// Precipitation intensity in millimeters per hour (0.0..=25.0+).
    pub precipitation_mm_hr: f64,
    /// Wind speed in meters per second (0.0..=30.0+).
    pub wind_speed_mps: f64,
    /// Wind direction in degrees (0 = right, 90 = up in Guide 02 scene coordinates).
    pub wind_direction_deg: f64,
    /// Cloud cover fraction in 0.0..=1.0.
    pub cloud_cover: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Guide02LocalSettings {
    pub rain_enabled: bool,
    pub rain_density: f64,
    pub rain_speed: f64,
    pub snow_enabled: bool,
    pub snow_density: f64,
    pub wind_speed: f64,
    pub wind_direction: f64,
    pub fog_opacity: f64,
}

impl Default for Guide02LocalSettings {
    fn default() -> Self {
        Self {
            rain_enabled: false,
            rain_density: 0.35,
            rain_speed: 950.0,
            snow_enabled: false,
            snow_density: 0.4,
            wind_speed: 0.15,
            wind_direction: 0.0,
            fog_opacity: 0.18,
        }
    }
}

impl Guide02LocalSettings {
    pub fn to_values(&self) -> Values {
        let mut values = Values::new();
        values.insert("resonant_rain_enabled".into(), json!(self.rain_enabled));
        values.insert("resonant_rain_density".into(), json!(self.rain_density));
        values.insert("resonant_rain_speed".into(), json!(self.rain_speed));
        values.insert("resonant_snow_enabled".into(), json!(self.snow_enabled));
        values.insert("resonant_snow_density".into(), json!(self.snow_density));
        values.insert("resonant_wind_speed".into(), json!(self.wind_speed));
        values.insert("resonant_wind_direction".into(), json!(self.wind_direction));
        values.insert("resonant_fog_opacity".into(), json!(self.fog_opacity));
        values
    }
}

pub fn map_observation_to_guide02(obs: &WeatherObservation) -> Guide02LocalSettings {
    let precip_norm = (obs.precipitation_mm_hr / 10.0).clamp(0.0, 1.0);
    let wind_norm = (obs.wind_speed_mps / 18.0).clamp(0.0, 1.0);
    let cloud_norm = obs.cloud_cover.clamp(0.0, 1.0);

    let rain_enabled = obs.precipitation_kind == PrecipitationKind::Rain && obs.precipitation_mm_hr > 0.05;
    let snow_enabled = obs.precipitation_kind == PrecipitationKind::Snow && obs.precipitation_mm_hr > 0.05;

    Guide02LocalSettings {
        rain_enabled,
        rain_density: if rain_enabled {
            (0.25 + 0.75 * precip_norm).clamp(0.0, 1.0)
        } else {
            0.0
        },
        rain_speed: if rain_enabled {
            (850.0 + 450.0 * precip_norm).clamp(600.0, 1400.0)
        } else {
            950.0
        },
        snow_enabled,
        snow_density: if snow_enabled {
            (0.25 + 0.75 * precip_norm).clamp(0.0, 1.0)
        } else {
            0.0
        },
        wind_speed: wind_norm,
        wind_direction: obs.wind_direction_deg.rem_euclid(360.0),
        fog_opacity: (0.08 + 0.62 * cloud_norm).clamp(0.0, 0.85),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum WeatherProviderError {
    Unavailable(String),
    RateLimited,
    UnknownCity(String),
}

pub trait WeatherProvider {
    fn fetch(&mut self, city: &CitySelection) -> Result<WeatherObservation, WeatherProviderError>;
}

#[derive(Debug, Clone)]
pub struct MockWeatherProvider {
    pub fixtures: BTreeMap<String, WeatherObservation>,
    pub failure_mode: Option<WeatherProviderError>,
    pub fetch_count: u32,
}

impl Default for MockWeatherProvider {
    fn default() -> Self {
        let mut fixtures = BTreeMap::new();
        fixtures.insert(
            "seattle-us".into(),
            WeatherObservation {
                city_id: "seattle-us".into(),
                condition_label: "Steady rain".into(),
                precipitation_kind: PrecipitationKind::Rain,
                precipitation_mm_hr: 6.5,
                wind_speed_mps: 9.0,
                wind_direction_deg: 18.0,
                cloud_cover: 0.85,
            },
        );
        fixtures.insert(
            "reykjavik-is".into(),
            WeatherObservation {
                city_id: "reykjavik-is".into(),
                condition_label: "Light snow".into(),
                precipitation_kind: PrecipitationKind::Snow,
                precipitation_mm_hr: 3.5,
                wind_speed_mps: 11.0,
                wind_direction_deg: 195.0,
                cloud_cover: 0.75,
            },
        );
        fixtures.insert(
            "cairo-eg".into(),
            WeatherObservation {
                city_id: "cairo-eg".into(),
                condition_label: "Clear".into(),
                precipitation_kind: PrecipitationKind::None,
                precipitation_mm_hr: 0.0,
                wind_speed_mps: 3.0,
                wind_direction_deg: 45.0,
                cloud_cover: 0.1,
            },
        );
        Self {
            fixtures,
            failure_mode: None,
            fetch_count: 0,
        }
    }
}

impl WeatherProvider for MockWeatherProvider {
    fn fetch(&mut self, city: &CitySelection) -> Result<WeatherObservation, WeatherProviderError> {
        self.fetch_count += 1;
        if let Some(error) = &self.failure_mode {
            return Err(error.clone());
        }
        self.fixtures
            .get(&city.id)
            .cloned()
            .ok_or_else(|| WeatherProviderError::UnknownCity(city.id.clone()))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CachedWeather {
    pub observation: WeatherObservation,
    pub fetched_at_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LocalWeatherConfig {
    /// Disabled by default so external providers stay off until configured.
    pub enabled: bool,
    pub city: Option<CitySelection>,
    pub min_refresh_interval_secs: u64,
    pub stale_after_secs: u64,
    pub cache_ttl_secs: u64,
}

impl Default for LocalWeatherConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            city: None,
            min_refresh_interval_secs: 300,
            stale_after_secs: 900,
            cache_ttl_secs: 1800,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum WeatherDataStatus {
    Offline,
    Fresh,
    Stale { age_secs: u64, reason: String },
    ExpiredReverted { reason: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WeatherSyncResult {
    pub status: WeatherDataStatus,
    pub status_label: String,
    pub applied_settings: Guide02LocalSettings,
    pub applied_values: Values,
    pub used_provider: bool,
}

pub struct LocalWeatherService<P: WeatherProvider> {
    pub provider: P,
    pub config: LocalWeatherConfig,
    cache: Option<CachedWeather>,
    last_attempt_secs: Option<u64>,
}

impl<P: WeatherProvider> LocalWeatherService<P> {
    pub fn new(provider: P, config: LocalWeatherConfig) -> Self {
        Self {
            provider,
            config,
            cache: None,
            last_attempt_secs: None,
        }
    }

    #[allow(dead_code)]
    pub fn cached(&self) -> Option<&CachedWeather> {
        self.cache.as_ref()
    }

    pub fn sync(&mut self, now_secs: u64, local_defaults: &Guide02LocalSettings) -> WeatherSyncResult {
        if !self.config.enabled {
            return Self::offline(local_defaults, "Weather provider disabled (offline local settings)");
        }
        let Some(city) = self.config.city.clone() else {
            return Self::offline(local_defaults, "No city selected (offline local settings)");
        };

        let cache_matches_city = self
            .cache
            .as_ref()
            .is_some_and(|entry| entry.observation.city_id == city.id);
        if !cache_matches_city {
            self.cache = None;
            self.last_attempt_secs = None;
        }

        let within_refresh_limit = self.last_attempt_secs.is_some_and(|last| {
            now_secs.saturating_sub(last) < self.config.min_refresh_interval_secs
        });

        let needs_fetch = match &self.cache {
            None => !within_refresh_limit,
            Some(entry) => {
                now_secs.saturating_sub(entry.fetched_at_secs) >= self.config.min_refresh_interval_secs
                    && !within_refresh_limit
            }
        };

        let mut fetch_error: Option<WeatherProviderError> = None;
        let mut used_provider = false;
        if needs_fetch {
            self.last_attempt_secs = Some(now_secs);
            used_provider = true;
            match self.provider.fetch(&city) {
                Ok(observation) => {
                    self.cache = Some(CachedWeather {
                        observation,
                        fetched_at_secs: now_secs,
                    });
                }
                Err(error) => {
                    fetch_error = Some(error);
                }
            }
        }

        if let Some(entry) = &self.cache {
            let age = now_secs.saturating_sub(entry.fetched_at_secs);
            if age >= self.config.cache_ttl_secs {
                let reason = match fetch_error {
                    Some(err) => format!("Cache expired ({age}s) and refresh failed: {err:?}"),
                    None => format!("Cache expired after {age}s"),
                };
                self.cache = None;
                return WeatherSyncResult {
                    status: WeatherDataStatus::ExpiredReverted {
                        reason: reason.clone(),
                    },
                    status_label: format!("Expired - reverted to local settings ({reason})"),
                    applied_settings: local_defaults.clone(),
                    applied_values: local_defaults.to_values(),
                    used_provider,
                };
            }

            let mapped = map_observation_to_guide02(&entry.observation);
            if let Some(err) = fetch_error {
                let reason = format!("Provider error: {err:?}");
                return WeatherSyncResult {
                    status: WeatherDataStatus::Stale {
                        age_secs: age,
                        reason: reason.clone(),
                    },
                    status_label: format!("Stale weather data ({age}s old; {reason})"),
                    applied_values: mapped.to_values(),
                    applied_settings: mapped,
                    used_provider,
                };
            }
            if age >= self.config.stale_after_secs {
                let reason = format!("Cached observation older than {}s", self.config.stale_after_secs);
                return WeatherSyncResult {
                    status: WeatherDataStatus::Stale {
                        age_secs: age,
                        reason: reason.clone(),
                    },
                    status_label: format!("Stale weather data ({age}s old)"),
                    applied_values: mapped.to_values(),
                    applied_settings: mapped,
                    used_provider,
                };
            }
            return WeatherSyncResult {
                status: WeatherDataStatus::Fresh,
                status_label: format!(
                    "Fresh weather: {} ({})",
                    city.name, entry.observation.condition_label
                ),
                applied_values: mapped.to_values(),
                applied_settings: mapped,
                used_provider,
            };
        }

        let reason = match fetch_error {
            Some(err) => format!("Provider failed with no cached data: {err:?}"),
            None => "No cached weather data available".into(),
        };
        WeatherSyncResult {
            status: WeatherDataStatus::ExpiredReverted {
                reason: reason.clone(),
            },
            status_label: format!("Unavailable - reverted to local settings ({reason})"),
            applied_settings: local_defaults.clone(),
            applied_values: local_defaults.to_values(),
            used_provider,
        }
    }

    fn offline(local_defaults: &Guide02LocalSettings, label: &str) -> WeatherSyncResult {
        WeatherSyncResult {
            status: WeatherDataStatus::Offline,
            status_label: label.into(),
            applied_settings: local_defaults.clone(),
            applied_values: local_defaults.to_values(),
            used_provider: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_by_default_and_ships_offline_state() {
        let defaults = Guide02LocalSettings::default();
        let mut service =
            LocalWeatherService::new(MockWeatherProvider::default(), LocalWeatherConfig::default());
        let result = service.sync(1_000, &defaults);
        assert_eq!(result.status, WeatherDataStatus::Offline);
        assert!(!result.used_provider);
        assert_eq!(service.provider.fetch_count, 0);
        assert_eq!(result.applied_settings, defaults);
    }

    #[test]
    fn simulates_rain_refresh_limit_provider_failure_stale_and_expiry_revert() {
        let defaults = Guide02LocalSettings::default();
        let mut service = LocalWeatherService::new(
            MockWeatherProvider::default(),
            LocalWeatherConfig {
                enabled: true,
                city: Some(CitySelection::seattle()),
                min_refresh_interval_secs: 300,
                stale_after_secs: 900,
                cache_ttl_secs: 1800,
            },
        );

        // 1. Fresh rain observation mapped to Guide 02 hooks.
        let rain = service.sync(1_000, &defaults);
        assert_eq!(rain.status, WeatherDataStatus::Fresh);
        assert!(rain.used_provider);
        assert!(rain.applied_settings.rain_enabled);
        assert!(rain.applied_settings.rain_density > 0.6);
        assert!(rain.applied_settings.wind_speed > 0.4);
        assert!(rain.applied_settings.fog_opacity > 0.5);
        assert_eq!(rain.applied_values["resonant_rain_enabled"], json!(true));

        // 2. Respects provider refresh limit within min_refresh_interval_secs.
        let cached = service.sync(1_120, &defaults);
        assert_eq!(cached.status, WeatherDataStatus::Fresh);
        assert!(!cached.used_provider);
        assert_eq!(service.provider.fetch_count, 1);

        // 3. Provider failure while cache is still valid labels result stale.
        service.provider.failure_mode =
            Some(WeatherProviderError::Unavailable("mock outage".into()));
        let stale = service.sync(1_400, &defaults);
        assert!(matches!(stale.status, WeatherDataStatus::Stale { .. }));
        assert!(stale.status_label.contains("Stale"));
        assert!(stale.applied_settings.rain_enabled);
        assert_eq!(service.provider.fetch_count, 2);

        // 4. Cache expiry reverts cleanly to local Guide 02 settings.
        let expired = service.sync(2_900, &defaults);
        assert!(matches!(
            expired.status,
            WeatherDataStatus::ExpiredReverted { .. }
        ));
        assert!(expired.status_label.contains("reverted to local settings"));
        assert_eq!(expired.applied_settings, defaults);
        assert_eq!(expired.applied_values["resonant_rain_enabled"], json!(false));
        assert!(service.cached().is_none());
        assert_eq!(CitySelection::static_catalog().len(), 3);
    }
}
