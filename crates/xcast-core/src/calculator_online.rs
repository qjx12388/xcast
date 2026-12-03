use crate::{default_db_path, focus::write_json_atomic};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    path::{Path, PathBuf},
};

const MAX_SETTINGS_BYTES: u64 = 32 * 1024;
#[cfg(feature = "ai")]
const MAX_HTTP_BYTES: u64 = 64 * 1024;
#[cfg(feature = "ai")]
const TTL_SECS: i64 = 600;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OnlineCalculatorSettings {
    /// Disabled by default: never send typed queries over the network unless explicitly opted in.
    pub enabled: bool,
    pub metric: bool,
    pub flight_api_url: Option<String>,
}

impl Default for OnlineCalculatorSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            metric: true,
            flight_api_url: None,
        }
    }
}

impl OnlineCalculatorSettings {
    pub fn default_path() -> PathBuf {
        default_db_path().with_file_name("online-calculator.json")
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let file = std::fs::File::open(path)?;
        let mut bytes = Vec::new();
        file.take(MAX_SETTINGS_BYTES + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= MAX_SETTINGS_BYTES,
            "Online calculator config exceeds 32 KiB"
        );
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(url) = self.flight_api_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            ensure!(
                url.starts_with("https://"),
                "Flight API URL must use https://"
            );
        }
        write_json_atomic(path, self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnlineCalcQuery {
    Weather { location: String, forecast: bool },
    Distance { origin: String, destination: String },
    Flight { code: String },
}

pub fn parse_weather_query(raw: &str) -> Option<(String, bool)> {
    let trimmed = raw.trim().strip_prefix('=')?.trim();
    let lower = trimmed.to_ascii_lowercase();
    for (prefix, forecast) in [
        ("weather in ", false),
        ("weather for ", false),
        ("weather ", false),
        ("forecast in ", true),
        ("forecast for ", true),
        ("forecast ", true),
    ] {
        if lower.starts_with(prefix) {
            let loc = trimmed[prefix.len()..].trim();
            if !loc.is_empty() && loc.len() <= 80 && !loc.contains(['\n', '\r']) {
                return Some((loc.to_owned(), forecast));
            }
        }
    }
    None
}

pub fn parse_distance_query(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim().strip_prefix('=')?.trim();
    let lower = trimmed.to_ascii_lowercase();
    let body = if let Some(rest) = lower.strip_prefix("distance between ").map(|_| &trimmed["distance between ".len()..]) {
        rest.trim()
    } else if let Some(rest) = lower.strip_prefix("distance from ").map(|_| &trimmed["distance from ".len()..]) {
        rest.trim()
    } else if let Some(rest) = lower.strip_prefix("distance ").map(|_| &trimmed["distance ".len()..]) {
        rest.trim()
    } else {
        let rest = lower.strip_prefix("travel time from ").map(|_| &trimmed["travel time from ".len()..])?;
        rest.trim()
    };
    let lower_body = body.to_ascii_lowercase();
    for sep in [" to ", " and "] {
        if let Some(idx) = lower_body.find(sep) {
            let a = body[..idx].trim();
            let b = body[idx + sep.len()..].trim();
            if !a.is_empty() && !b.is_empty() && a.len() <= 80 && b.len() <= 80 {
                return Some((a.to_owned(), b.to_owned()));
            }
        }
    }
    None
}

pub fn parse_flight_query(raw: &str) -> Option<String> {
    let trimmed = raw.trim().strip_prefix('=')?.trim();
    let lower = trimmed.to_ascii_lowercase();
    let token = lower
        .strip_prefix("flight ")
        .map(|_| trimmed["flight ".len()..].trim())
        .unwrap_or(trimmed);
    let compact: String = token
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != '-')
        .collect();
    if compact.len() < 3 || compact.len() > 8 {
        return None;
    }
    let bytes = compact.as_bytes();
    let prefix_len = if bytes.get(..2).is_some_and(|b| b[0].is_ascii_alphabetic() && b[1].is_ascii_alphabetic()) {
        2
    } else if bytes.get(..3).is_some_and(|b| b[0].is_ascii_alphabetic() && b[1].is_ascii_alphabetic() && b[2].is_ascii_alphabetic()) {
        3
    } else {
        return None;
    };
    let digits = &compact[prefix_len..];
    if !digits.is_empty() && digits.len() <= 4 && digits.bytes().all(|b| b.is_ascii_digit()) {
        return Some(compact.to_ascii_uppercase());
    }
    None
}

pub fn parse_online_query(raw: &str) -> Option<OnlineCalcQuery> {
    if let Some((location, forecast)) = parse_weather_query(raw) {
        return Some(OnlineCalcQuery::Weather { location, forecast });
    }
    if let Some((origin, destination)) = parse_distance_query(raw) {
        return Some(OnlineCalcQuery::Distance { origin, destination });
    }
    parse_flight_query(raw).map(|code| OnlineCalcQuery::Flight { code })
}

pub fn haversine_km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let r_km = 6371.0088_f64;
    let d_lat = (lat2 - lat1).to_radians();
    let d_lon = (lon2 - lon1).to_radians();
    let a = (d_lat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (d_lon / 2.0).sin().powi(2);
    2.0 * r_km * a.sqrt().clamp(0.0, 1.0).asin()
}

pub fn weather_code_label(code: i64) -> &'static str {
    match code {
        0 => "Clear sky",
        1..=3 => "Partly cloudy",
        45 | 48 => "Fog",
        51 | 53 | 55 => "Drizzle",
        61 | 63 | 65 => "Rain",
        66 | 67 => "Freezing rain",
        71 | 73 | 75 | 77 => "Snow",
        80..=82 => "Showers",
        85 | 86 => "Snow showers",
        95 | 96 | 99 => "Thunderstorm",
        _ => "Conditions",
    }
}

#[allow(clippy::too_many_arguments)]
pub fn format_weather_result(
    place: &str,
    temp_c: f64,
    apparent_c: f64,
    code: i64,
    wind_kmh: f64,
    high_c: Option<f64>,
    low_c: Option<f64>,
    metric: bool,
    fetched_at: i64,
) -> OnlineCalcResult {
    let fmt_temp = |c: f64| -> String {
        if metric {
            format!("{:.1}°C", c)
        } else {
            format!("{:.1}°F", c * 9.0 / 5.0 + 32.0)
        }
    };
    let fmt_wind = |kmh: f64| -> String {
        if metric {
            format!("{:.0} km/h", kmh)
        } else {
            format!("{:.0} mph", kmh * 0.621371)
        }
    };
    let label = weather_code_label(code);
    let temp = fmt_temp(temp_c);
    let range = match (low_c, high_c) {
        (Some(lo), Some(hi)) => format!(" · Low {} / High {}", fmt_temp(lo), fmt_temp(hi)),
        _ => String::new(),
    };
    OnlineCalcResult {
        title: format!("{place}: {temp} · {label}"),
        subtitle: format!(
            "Feels like {} · Wind {}{} · Open-Meteo",
            fmt_temp(apparent_c),
            fmt_wind(wind_kmh),
            range
        ),
        copy_value: format!("{place}: {temp}, {label}"),
        source: "Open-Meteo".into(),
        fetched_at,
    }
}

pub fn format_distance_result(
    origin_name: &str,
    dest_name: &str,
    geometric_km: f64,
    route_meters: Option<f64>,
    route_seconds: Option<f64>,
    metric: bool,
    fetched_at: i64,
) -> OnlineCalcResult {
    let dist_str = if metric {
        format!("{geometric_km:.1} km")
    } else {
        format!("{:.1} mi", geometric_km * 0.621371)
    };
    let route_note = match (route_meters, route_seconds) {
        (Some(m), Some(s)) if m.is_finite() && s.is_finite() && s > 0.0 => {
            let road = if metric {
                format!("{:.1} km", m / 1000.0)
            } else {
                format!("{:.1} mi", (m / 1000.0) * 0.621371)
            };
            let mins = (s / 60.0).round() as u64;
            let hrs = mins / 60;
            let rem = mins % 60;
            let dur = if hrs > 0 {
                format!("{hrs}h {rem}m")
            } else {
                format!("{mins}m")
            };
            format!(" · Estimated driving route {road}, ~{dur} (non-live traffic)")
        }
        _ => " · Routing unavailable".into(),
    };
    OnlineCalcResult {
        title: format!("{origin_name} → {dest_name}: {dist_str}"),
        subtitle: format!("Great-circle distance (geometric){route_note}"),
        copy_value: dist_str,
        source: "Nominatim / OSRM".into(),
        fetched_at,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnlineCalcResult {
    pub title: String,
    pub subtitle: String,
    pub copy_value: String,
    pub source: String,
    pub fetched_at: i64,
}

#[cfg(feature = "ai")]
mod network {
    use super::*;
    use anyhow::Context;
    use serde_json::Value;
    use std::{
        collections::HashMap,
        sync::{Mutex, OnceLock},
        time::Duration,
    };

    static CACHE: OnceLock<Mutex<HashMap<String, OnlineCalcResult>>> = OnceLock::new();

    fn get_pinned_json(raw_url: &str, query_pairs: &[(&str, &str)]) -> Result<Value> {
        let mut parsed = reqwest::Url::parse(raw_url)?;
        if !query_pairs.is_empty() {
            parsed.query_pairs_mut().extend_pairs(query_pairs.iter().copied());
        }
        let (url, pinned_addr) = crate::ai::validate_public_https_url(parsed.as_str())?;
        let host = url.host_str().context("Missing host")?.to_owned();
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .resolve(&host, pinned_addr)
            .connect_timeout(Duration::from_secs(4))
            .timeout(Duration::from_secs(5))
            .build()?;
        let mut resp = client
            .get(url)
            .header(reqwest::header::USER_AGENT, concat!("XCast/", env!("CARGO_PKG_VERSION"), " (opt-in-calculator)"))
            .send()?
            .error_for_status()?;
        if resp
            .content_length()
            .is_some_and(|len| len > MAX_HTTP_BYTES)
        {
            anyhow::bail!("Online calculator response exceeds 64 KiB");
        }
        let mut bytes = Vec::new();
        resp.by_ref()
            .take(MAX_HTTP_BYTES + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= MAX_HTTP_BYTES,
            "Online calculator response exceeds 64 KiB"
        );
        Ok(serde_json::from_slice(&bytes)?)
    }

    fn geocode_place(place: &str) -> Result<(String, f64, f64)> {
        let json = get_pinned_json(
            "https://geocoding-api.open-meteo.com/v1/search",
            &[("name", place), ("count", "1"), ("language", "en"), ("format", "json")],
        )?;
        let first = json["results"]
            .as_array()
            .and_then(|arr| arr.first())
            .with_context(|| format!("Location not found: {place}"))?;
        let lat = first["latitude"].as_f64().context("Missing latitude")?;
        let lon = first["longitude"].as_f64().context("Missing longitude")?;
        let name = first["name"].as_str().unwrap_or(place);
        let country = first["country_code"].as_str().unwrap_or("");
        let label = if country.is_empty() {
            name.to_owned()
        } else {
            format!("{name}, {country}")
        };
        Ok((label, lat, lon))
    }

    pub fn evaluate_online_query(
        settings: &OnlineCalculatorSettings,
        raw: &str,
    ) -> Result<Option<OnlineCalcResult>> {
        if !settings.enabled {
            return Ok(None);
        }
        let Some(query) = parse_online_query(raw) else {
            return Ok(None);
        };
        let now = crate::focus::unix_now();
        let cache_key = format!("{}|{}|{}", raw.trim().to_ascii_lowercase(), settings.metric, settings.flight_api_url.as_deref().unwrap_or(""));
        let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        if let Ok(guard) = cache.lock() {
            if let Some(hit) = guard.get(&cache_key) {
                if now.saturating_sub(hit.fetched_at) < TTL_SECS {
                    return Ok(Some(hit.clone()));
                }
            }
        }

        let result = match query {
            OnlineCalcQuery::Weather { location, forecast } => {
                let (label, lat, lon) = geocode_place(&location)?;
                let lat_s = format!("{lat:.4}");
                let lon_s = format!("{lon:.4}");
                let json = get_pinned_json(
                    "https://api.open-meteo.com/v1/forecast",
                    &[
                        ("latitude", &lat_s),
                        ("longitude", &lon_s),
                        ("current", "temperature_2m,apparent_temperature,weather_code,wind_speed_10m"),
                        ("daily", "temperature_2m_max,temperature_2m_min"),
                        ("forecast_days", if forecast { "3" } else { "1" }),
                        ("timezone", "auto"),
                    ],
                )?;
                let current = &json["current"];
                let temp = current["temperature_2m"].as_f64().context("Missing temperature")?;
                let apparent = current["apparent_temperature"].as_f64().unwrap_or(temp);
                let code = current["weather_code"].as_i64().unwrap_or(0);
                let wind = current["wind_speed_10m"].as_f64().unwrap_or(0.0);
                let high = json["daily"]["temperature_2m_max"].as_array().and_then(|a| a.first()).and_then(|v| v.as_f64());
                let low = json["daily"]["temperature_2m_min"].as_array().and_then(|a| a.first()).and_then(|v| v.as_f64());
                format_weather_result(&label, temp, apparent, code, wind, high, low, settings.metric, now)
            }
            OnlineCalcQuery::Distance { origin, destination } => {
                let (label_a, lat_a, lon_a) = geocode_place(&origin)?;
                let (label_b, lat_b, lon_b) = geocode_place(&destination)?;
                let geom_km = haversine_km(lat_a, lon_a, lat_b, lon_b);
                let route_url = format!(
                    "https://router.project-osrm.org/route/v1/driving/{lon_a:.4},{lat_a:.4};{lon_b:.4},{lat_b:.4}"
                );
                let route = get_pinned_json(&route_url, &[("overview", "false")]).ok();
                let route_dist = route
                    .as_ref()
                    .and_then(|r| r["routes"][0]["distance"].as_f64());
                let route_dur = route
                    .as_ref()
                    .and_then(|r| r["routes"][0]["duration"].as_f64());
                format_distance_result(&label_a, &label_b, geom_km, route_dist, route_dur, settings.metric, now)
            }
            OnlineCalcQuery::Flight { code } => {
                let Some(endpoint) = settings
                    .flight_api_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|u| !u.is_empty())
                else {
                    return Ok(Some(OnlineCalcResult {
                        title: format!("Flight {code}: configure HTTPS flight status endpoint"),
                        subtitle: "Open Online Calculator Settings to supply a flight_api_url endpoint".into(),
                        copy_value: code,
                        source: "Flight tracker".into(),
                        fetched_at: now,
                    }));
                };
                let json = get_pinned_json(endpoint, &[("flight", &code)])?;
                let status = json["status"].as_str().unwrap_or("Status unknown");
                let dep = json["departure"].as_str().unwrap_or("");
                let arr = json["arrival"].as_str().unwrap_or("");
                let route = if !dep.is_empty() && !arr.is_empty() {
                    format!(" ({dep} → {arr})")
                } else {
                    String::new()
                };
                OnlineCalcResult {
                    title: format!("Flight {code}: {status}{route}"),
                    subtitle: "User-configured flight endpoint".into(),
                    copy_value: format!("{code}: {status}{route}"),
                    source: "Configured endpoint".into(),
                    fetched_at: now,
                }
            }
        };

        if let Ok(mut guard) = cache.lock() {
            if guard.len() > 64 {
                guard.clear();
            }
            guard.insert(cache_key, result.clone());
        }
        Ok(Some(result))
    }
}

#[cfg(feature = "ai")]
pub use network::evaluate_online_query;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_default_disabled_and_parse_queries() {
        let defaults = OnlineCalculatorSettings::default();
        assert!(!defaults.enabled);
        assert!(defaults.metric);

        assert_eq!(
            parse_online_query("= weather in Tokyo"),
            Some(OnlineCalcQuery::Weather {
                location: "Tokyo".into(),
                forecast: false
            })
        );
        assert_eq!(
            parse_online_query("= forecast for Berlin"),
            Some(OnlineCalcQuery::Weather {
                location: "Berlin".into(),
                forecast: true
            })
        );
        assert_eq!(
            parse_online_query("= distance from Tokyo to Osaka"),
            Some(OnlineCalcQuery::Distance {
                origin: "Tokyo".into(),
                destination: "Osaka".into()
            })
        );
        assert_eq!(
            parse_online_query("= flight UA123"),
            Some(OnlineCalcQuery::Flight { code: "UA123".into() })
        );
        assert_eq!(parse_online_query("weather in Tokyo"), None);
    }

    #[test]
    fn haversine_and_result_formatters_distinguish_geometric_vs_route() {
        // Tokyo (35.6762, 139.6503) to Osaka (34.6937, 135.5023) ~ 396 km
        let km = haversine_km(35.6762, 139.6503, 34.6937, 135.5023);
        assert!((390.0..=406.0).contains(&km), "unexpected km {km}");

        let w = format_weather_result("Tokyo, JP", 20.0, 19.0, 0, 10.0, Some(22.0), Some(14.0), false, 100);
        assert!(w.title.contains("68.0°F"));
        assert!(w.title.contains("Clear sky"));

        let d = format_distance_result("Tokyo", "Osaka", km, Some(502_000.0), Some(21_600.0), true, 100);
        assert!(d.subtitle.contains("Great-circle distance (geometric)"));
        assert!(d.subtitle.contains("non-live traffic"));
    }

    #[cfg(feature = "ai")]
    #[test]
    fn disabled_opt_in_gate_never_hits_network() {
        let settings = OnlineCalculatorSettings::default();
        assert_eq!(evaluate_online_query(&settings, "= weather in Paris").unwrap(), None);
        assert_eq!(evaluate_online_query(&settings, "= distance from Paris to Lyon").unwrap(), None);
        assert_eq!(evaluate_online_query(&settings, "= flight AF123").unwrap(), None);
    }
}
