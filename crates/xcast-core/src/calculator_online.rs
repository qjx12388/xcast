use crate::{default_db_path, focus::write_json_atomic};
use anyhow::{ensure, Context as _, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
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
    /// Opt-in BYO stock quote gate (disabled by default; requires both `enabled` and `enable_stock_quotes`).
    #[serde(default)]
    pub enable_stock_quotes: bool,
    /// User-supplied HTTPS stock quote endpoint (SSRF-pinned, no redirects, no cloud proxy).
    #[serde(default)]
    pub stock_api_url: Option<String>,
    /// Optional user-supplied API key sent via HTTPS auth headers (never logged or placed in URLs).
    #[serde(default)]
    pub stock_api_key: Option<String>,
}

impl Default for OnlineCalculatorSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            metric: true,
            flight_api_url: None,
            enable_stock_quotes: false,
            stock_api_url: None,
            stock_api_key: None,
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
        if let Some(url) = self.stock_api_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            ensure!(
                url.starts_with("https://"),
                "Stock API URL must use https://"
            );
        }
        write_json_atomic(path, self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StockCalcOp {
    Quote,
    MultiplyShares { shares: String },
    DivideBudget { amount: String, currency: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnlineCalcQuery {
    Weather { location: String, forecast: bool },
    Distance { origin: String, destination: String },
    Flight { code: String },
    Stock {
        symbol: String,
        op: StockCalcOp,
        target_currency: Option<String>,
    },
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TravelTimeUnit {
    Seconds,
    Minutes,
    Hours,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DistanceQueryOptions {
    pub origin: String,
    pub destination: String,
    pub offset_seconds: i64,
    pub output_unit: Option<TravelTimeUnit>,
    pub travel_time_mode: bool,
}

const MAX_TRAVEL_TIME_OFFSET_SECS: i64 = 365 * 86_400;

fn parse_travel_time_unit(token: &str) -> Option<TravelTimeUnit> {
    match token.to_ascii_lowercase().as_str() {
        "s" | "sec" | "secs" | "second" | "seconds" => Some(TravelTimeUnit::Seconds),
        "m" | "min" | "mins" | "minute" | "minutes" => Some(TravelTimeUnit::Minutes),
        "h" | "hr" | "hrs" | "hour" | "hours" => Some(TravelTimeUnit::Hours),
        _ => None,
    }
}

fn strip_trailing_travel_unit(body: &str) -> (&str, Option<TravelTimeUnit>) {
    let lower = body.to_ascii_lowercase();
    if let Some(idx) = lower.rfind(" in ") {
        let unit_str = body[idx + 4..].trim();
        if let Some(unit) = parse_travel_time_unit(unit_str) {
            return (body[..idx].trim(), Some(unit));
        }
    }
    (body, None)
}

fn parse_duration_terms(raw: &str) -> Option<i64> {
    let mut rest = raw.trim();
    if rest.is_empty() {
        return None;
    }
    let mut total: i64 = 0;
    let mut matched = false;
    while !rest.is_empty() {
        let digits_len = rest
            .bytes()
            .take_while(|b| b.is_ascii_digit() || *b == b'.')
            .count();
        if digits_len == 0 {
            return None;
        }
        let num: f64 = rest[..digits_len].parse().ok()?;
        if !num.is_finite() || num < 0.0 {
            return None;
        }
        rest = rest[digits_len..].trim_start();
        let unit_len = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
        if unit_len == 0 {
            return None;
        }
        let unit = parse_travel_time_unit(&rest[..unit_len])?;
        let mult = match unit {
            TravelTimeUnit::Seconds => 1.0,
            TravelTimeUnit::Minutes => 60.0,
            TravelTimeUnit::Hours => 3600.0,
        };
        let secs = (num * mult).round();
        if !secs.is_finite() || secs > MAX_TRAVEL_TIME_OFFSET_SECS as f64 {
            return None;
        }
        total = total.checked_add(secs as i64)?;
        if total > MAX_TRAVEL_TIME_OFFSET_SECS {
            return None;
        }
        rest = rest[unit_len..].trim_start();
        matched = true;
    }
    matched.then_some(total)
}

fn strip_trailing_travel_offsets(mut body: &str) -> (&str, i64) {
    let mut total_offset: i64 = 0;
    for _ in 0..8 {
        let Some((idx, sign)) = body
            .rfind(" + ")
            .map(|i| (i, 1i64))
            .into_iter()
            .chain(body.rfind(" - ").map(|i| (i, -1i64)))
            .max_by_key(|(i, _)| *i)
        else {
            break;
        };
        let rhs = body[idx + 3..].trim();
        let Some(secs) = parse_duration_terms(rhs) else {
            break;
        };
        let signed = secs.saturating_mul(sign);
        let next = total_offset.saturating_add(signed);
        if next.abs() > MAX_TRAVEL_TIME_OFFSET_SECS {
            break;
        }
        total_offset = next;
        body = body[..idx].trim();
    }
    (body, total_offset)
}

pub fn parse_distance_query_extended(raw: &str) -> Option<DistanceQueryOptions> {
    let trimmed = raw.trim().strip_prefix('=')?.trim();
    let lower = trimmed.to_ascii_lowercase();
    let (body, travel_time_mode) = if let Some(rest) = lower
        .strip_prefix("distance between ")
        .map(|_| &trimmed["distance between ".len()..])
    {
        (rest.trim(), false)
    } else if let Some(rest) = lower
        .strip_prefix("distance from ")
        .map(|_| &trimmed["distance from ".len()..])
    {
        (rest.trim(), false)
    } else if let Some(rest) = lower
        .strip_prefix("distance ")
        .map(|_| &trimmed["distance ".len()..])
    {
        (rest.trim(), false)
    } else if let Some(rest) = lower
        .strip_prefix("travel time between ")
        .map(|_| &trimmed["travel time between ".len()..])
    {
        (rest.trim(), true)
    } else if let Some(rest) = lower
        .strip_prefix("travel time from ")
        .map(|_| &trimmed["travel time from ".len()..])
    {
        (rest.trim(), true)
    } else if let Some(rest) = lower
        .strip_prefix("driving time from ")
        .map(|_| &trimmed["driving time from ".len()..])
    {
        (rest.trim(), true)
    } else {
        let rest = lower
            .strip_prefix("drive time from ")
            .map(|_| &trimmed["drive time from ".len()..])?;
        (rest.trim(), true)
    };
    let (body, output_unit) = strip_trailing_travel_unit(body);
    let (body, offset_seconds) = strip_trailing_travel_offsets(body);
    let lower_body = body.to_ascii_lowercase();
    for sep in [" to ", " and "] {
        if let Some(idx) = lower_body.find(sep) {
            let a = body[..idx].trim();
            let b = body[idx + sep.len()..].trim();
            if !a.is_empty() && !b.is_empty() && a.len() <= 80 && b.len() <= 80 {
                return Some(DistanceQueryOptions {
                    origin: a.to_owned(),
                    destination: b.to_owned(),
                    offset_seconds,
                    output_unit,
                    travel_time_mode,
                });
            }
        }
    }
    None
}

pub fn parse_distance_query(raw: &str) -> Option<(String, String)> {
    parse_distance_query_extended(raw).map(|q| (q.origin, q.destination))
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

fn is_iso_currency_code(raw: &str) -> bool {
    raw.len() == 3 && raw.bytes().all(|b| b.is_ascii_alphabetic())
}

fn parse_dollar_ticker(token: &str) -> Option<String> {
    let rest = token.trim().strip_prefix('$')?;
    if rest.is_empty() || rest.len() > 10 {
        return None;
    }
    let bytes = rest.as_bytes();
    // Ticker must start with an ASCII letter so currency values like `$100` never match.
    if !bytes[0].is_ascii_alphabetic() {
        return None;
    }
    let mut dot_or_dash = false;
    for (idx, &b) in bytes.iter().enumerate() {
        if b.is_ascii_alphanumeric() {
            continue;
        }
        if matches!(b, b'.' | b'-') && !dot_or_dash && idx > 0 && idx + 1 < bytes.len() {
            dot_or_dash = true;
            continue;
        }
        return None;
    }
    Some(rest.to_ascii_uppercase())
}

fn parse_positive_decimal_token(raw: &str) -> Option<String> {
    let compact: String = raw.trim().chars().filter(|&c| c != ',').collect();
    if compact.is_empty() || compact.len() > 24 || compact.starts_with(['+', '-']) {
        return None;
    }
    let val: f64 = compact.parse().ok()?;
    if !val.is_finite() || val <= 0.0 {
        return None;
    }
    Some(compact)
}

fn parse_budget_lhs(lhs: &str) -> Option<(String, Option<String>)> {
    let s = lhs.trim();
    if let Some(rest) = s.strip_prefix('$') {
        return Some((parse_positive_decimal_token(rest)?, Some("USD".into())));
    }
    if let Some(rest) = s.strip_prefix('€') {
        return Some((parse_positive_decimal_token(rest)?, Some("EUR".into())));
    }
    if let Some(rest) = s.strip_prefix('£') {
        return Some((parse_positive_decimal_token(rest)?, Some("GBP".into())));
    }
    if let Some(rest) = s.strip_prefix('¥') {
        return Some((parse_positive_decimal_token(rest)?, Some("JPY".into())));
    }
    let parts: Vec<&str> = s.split_whitespace().collect();
    match parts.as_slice() {
        [num] => Some((parse_positive_decimal_token(num)?, None)),
        [num, ccy] if is_iso_currency_code(ccy) => Some((
            parse_positive_decimal_token(num)?,
            Some(ccy.to_ascii_uppercase()),
        )),
        [ccy, num] if is_iso_currency_code(ccy) => Some((
            parse_positive_decimal_token(num)?,
            Some(ccy.to_ascii_uppercase()),
        )),
        _ => None,
    }
}

/// Parses ONLY explicit stock queries (`stock <query>`, `$<TICKER>`) and composable
/// stock math expressions (`25 $AAPL`, `25 * $AAPL`, `$AAPL in EUR`, `1000 USD / $MSFT`).
/// Bare tickers like `AAPL` or `MSFT` are always rejected.
pub fn parse_stock_query(raw: &str) -> Option<(String, StockCalcOp, Option<String>)> {
    let trimmed = raw.trim();
    let body = trimmed.strip_prefix('=').unwrap_or(trimmed).trim();
    if body.is_empty() || body.len() > 96 || body.contains(['\n', '\r']) {
        return None;
    }

    // Extract optional trailing ` in <CCY>` or ` to <CCY>` currency target.
    let lower_body = body.to_ascii_lowercase();
    let (expr, target_currency) = [" in ", " to "]
        .into_iter()
        .find_map(|sep| {
            let pos = lower_body.rfind(sep)?;
            let lhs = body[..pos].trim();
            let rhs = body[pos + sep.len()..].trim();
            (is_iso_currency_code(rhs) && !lhs.is_empty())
                .then(|| (lhs, Some(rhs.to_ascii_uppercase())))
        })
        .unwrap_or((body, None));

    // Form 1: explicit `stock <query>` (never bare `stock` or `stocks`).
    let lower_expr = expr.to_ascii_lowercase();
    if let Some(rest) = lower_expr
        .strip_prefix("stock ")
        .map(|_| expr["stock ".len()..].trim())
    {
        if rest.is_empty()
            || rest.len() > 48
            || !rest
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '.' | '-' | '&' | '$'))
        {
            return None;
        }
        let symbol = if let Some(sym) = parse_dollar_ticker(rest) {
            sym
        } else if !rest.contains(char::is_whitespace) && rest.len() <= 10 {
            rest.to_ascii_uppercase()
        } else {
            rest.to_owned()
        };
        return Some((symbol, StockCalcOp::Quote, target_currency));
    }

    // Form 2: budget division `<amount> [CCY] / $<TICKER>` (e.g. `1000 USD / $MSFT`, `$500 / $AAPL`).
    if let Some((lhs, rhs)) = expr.split_once('/') {
        if !rhs.contains('/') {
            if let Some(symbol) = parse_dollar_ticker(rhs) {
                let (amount, currency) = parse_budget_lhs(lhs)?;
                return Some((
                    symbol,
                    StockCalcOp::DivideBudget { amount, currency },
                    target_currency,
                ));
            }
        }
        return None;
    }

    // Form 3: explicit `$<TICKER>` standalone quote.
    if let Some(symbol) = parse_dollar_ticker(expr) {
        return Some((symbol, StockCalcOp::Quote, target_currency));
    }

    // Form 4: share multiplication `25 * $AAPL` or `$AAPL * 25`.
    if let Some((lhs, rhs)) = expr.split_once('*') {
        if rhs.contains('*') {
            return None;
        }
        if let Some(symbol) = parse_dollar_ticker(rhs) {
            let shares = parse_positive_decimal_token(lhs)?;
            return Some((symbol, StockCalcOp::MultiplyShares { shares }, target_currency));
        }
        if let Some(symbol) = parse_dollar_ticker(lhs) {
            let shares = parse_positive_decimal_token(rhs)?;
            return Some((symbol, StockCalcOp::MultiplyShares { shares }, target_currency));
        }
        return None;
    }

    // Form 5: implicit multiplication `25 $AAPL` or `$AAPL 25` (exactly two whitespace tokens).
    let tokens: Vec<&str> = expr.split_whitespace().collect();
    if tokens.len() == 2 {
        if let Some(symbol) = parse_dollar_ticker(tokens[1]) {
            let shares = parse_positive_decimal_token(tokens[0])?;
            return Some((symbol, StockCalcOp::MultiplyShares { shares }, target_currency));
        }
        if let Some(symbol) = parse_dollar_ticker(tokens[0]) {
            let shares = parse_positive_decimal_token(tokens[1])?;
            return Some((symbol, StockCalcOp::MultiplyShares { shares }, target_currency));
        }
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
    if let Some((symbol, op, target_currency)) = parse_stock_query(raw) {
        return Some(OnlineCalcQuery::Stock {
            symbol,
            op,
            target_currency,
        });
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

fn format_adjusted_duration(seconds: f64, unit: Option<TravelTimeUnit>) -> String {
    let clamped = seconds.max(0.0);
    match unit {
        Some(TravelTimeUnit::Seconds) => format!("{} seconds", clamped.round() as u64),
        Some(TravelTimeUnit::Minutes) => {
            let mins = clamped / 60.0;
            if (mins - mins.round()).abs() < 0.05 {
                format!("{} minutes", mins.round() as u64)
            } else {
                format!("{mins:.1} minutes")
            }
        }
        Some(TravelTimeUnit::Hours) => {
            let hrs = clamped / 3600.0;
            format!("{hrs:.2} hours")
        }
        None => {
            let mins = (clamped / 60.0).round() as u64;
            let hrs = mins / 60;
            let rem = mins % 60;
            if hrs > 0 {
                format!("{hrs}h {rem}m")
            } else {
                format!("{mins}m")
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn format_distance_result_adjusted(
    origin_name: &str,
    dest_name: &str,
    geometric_km: f64,
    route_meters: Option<f64>,
    route_seconds: Option<f64>,
    metric: bool,
    offset_seconds: i64,
    output_unit: Option<TravelTimeUnit>,
    travel_time_mode: bool,
    fetched_at: i64,
) -> OnlineCalcResult {
    if offset_seconds == 0 && output_unit.is_none() && !travel_time_mode {
        return format_distance_result(
            origin_name,
            dest_name,
            geometric_km,
            route_meters,
            route_seconds,
            metric,
            fetched_at,
        );
    }
    let dist_str = if metric {
        format!("{geometric_km:.1} km")
    } else {
        format!("{:.1} mi", geometric_km * 0.621371)
    };
    let Some(base_secs) = route_seconds.filter(|s| s.is_finite() && *s > 0.0) else {
        return format_distance_result(
            origin_name,
            dest_name,
            geometric_km,
            route_meters,
            route_seconds,
            metric,
            fetched_at,
        );
    };
    let adjusted_secs = (base_secs + offset_seconds as f64).max(0.0);
    let dur_str = format_adjusted_duration(adjusted_secs, output_unit);
    let road = route_meters
        .filter(|m| m.is_finite() && *m > 0.0)
        .map(|m| {
            if metric {
                format!(" · Driving route {:.1} km", m / 1000.0)
            } else {
                format!(" · Driving route {:.1} mi", (m / 1000.0) * 0.621371)
            }
        })
        .unwrap_or_default();
    let offset_note = if offset_seconds != 0 {
        let sign = if offset_seconds > 0 { "+" } else { "-" };
        format!(" (base {} {sign} {})", format_adjusted_duration(base_secs, None), format_adjusted_duration(offset_seconds.abs() as f64, None))
    } else {
        String::new()
    };
    OnlineCalcResult {
        title: format!("{origin_name} → {dest_name}: {dur_str}"),
        subtitle: format!("Travel time{offset_note} · Great-circle {dist_str}{road} (non-live traffic)"),
        copy_value: dur_str,
        source: "Nominatim / OSRM".into(),
        fetched_at,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StockQuote {
    pub symbol: String,
    pub name: Option<String>,
    pub price: f64,
    pub currency: String,
    pub change_percent: Option<f64>,
    pub fx_rates: HashMap<String, f64>,
}

fn json_to_f64(v: &serde_json::Value) -> Option<f64> {
    if let Some(n) = v.as_f64() {
        return n.is_finite().then_some(n);
    }
    let s = v.as_str()?.trim().trim_end_matches('%').trim();
    let n: f64 = s.parse().ok()?;
    n.is_finite().then_some(n)
}

/// Decodes a BYO stock quote JSON payload into a validated [`StockQuote`].
///
/// Accepts clean generic payloads (`{ "symbol", "price", "currency", "change_percent", "fx_rates" }`)
/// as well as Finnhub (`{ "c", "dp" }`) and Alpha Vantage (`{ "Global Quote": { "05. price", ... } }`)
/// shapes without scraping HTML or depending on any hosted proxy.
pub fn decode_stock_quote_json(
    fallback_symbol: &str,
    json: &serde_json::Value,
) -> Result<StockQuote> {
    let price = json_to_f64(&json["price"])
        .or_else(|| json_to_f64(&json["c"]))
        .or_else(|| json_to_f64(&json["regularMarketPrice"]))
        .or_else(|| json_to_f64(&json["quote"]["price"]))
        .or_else(|| json_to_f64(&json["data"]["price"]))
        .or_else(|| json_to_f64(&json["Global Quote"]["05. price"]))
        .context("Stock quote response missing numeric price")?;
    ensure!(
        price.is_finite() && price > 0.0,
        "Stock quote price must be positive and finite"
    );

    let symbol_raw = json["symbol"]
        .as_str()
        .or_else(|| json["ticker"].as_str())
        .or_else(|| json["quote"]["symbol"].as_str())
        .or_else(|| json["Global Quote"]["01. symbol"].as_str())
        .unwrap_or(fallback_symbol)
        .trim();
    let symbol: String = symbol_raw
        .chars()
        .filter(|c| !c.is_control())
        .take(24)
        .collect::<String>()
        .to_ascii_uppercase();
    ensure!(!symbol.is_empty(), "Stock quote symbol is empty");

    let name = json["name"]
        .as_str()
        .or_else(|| json["companyName"].as_str())
        .or_else(|| json["shortName"].as_str())
        .map(|s| {
            s.trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(80)
                .collect::<String>()
        })
        .filter(|s| !s.is_empty());

    let currency = json["currency"]
        .as_str()
        .or_else(|| json["quote"]["currency"].as_str())
        .map(str::trim)
        .filter(|c| is_iso_currency_code(c))
        .map(str::to_ascii_uppercase)
        .unwrap_or_else(|| "USD".to_owned());

    let change_percent = json_to_f64(&json["change_percent"])
        .or_else(|| json_to_f64(&json["changePercent"]))
        .or_else(|| json_to_f64(&json["dp"]))
        .or_else(|| json_to_f64(&json["quote"]["change_percent"]))
        .or_else(|| json_to_f64(&json["Global Quote"]["10. change percent"]));

    let mut fx_rates = HashMap::new();
    if let Some(obj) = json["fx_rates"]
        .as_object()
        .or_else(|| json["rates"].as_object())
    {
        for (k, v) in obj.iter().take(64) {
            if is_iso_currency_code(k) {
                if let Some(rate) = json_to_f64(v).filter(|&r| r > 0.0) {
                    fx_rates.insert(k.to_ascii_uppercase(), rate);
                }
            }
        }
    }

    Ok(StockQuote {
        symbol,
        name,
        price,
        currency,
        change_percent,
        fx_rates,
    })
}

fn format_stock_money(amount: f64, currency: &str) -> String {
    let places = if currency == "JPY" { 0 } else { 2 };
    let sign = if amount < 0.0 { "-" } else { "" };
    let abs = amount.abs();
    let formatted = format!("{abs:.places$}");
    let (whole, frac) = formatted.split_once('.').unwrap_or((&formatted, ""));
    let mut grouped = String::with_capacity(whole.len() + whole.len() / 3);
    for (idx, ch) in whole.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    let whole_grouped: String = grouped.chars().rev().collect();
    let num = if frac.is_empty() {
        whole_grouped
    } else {
        format!("{whole_grouped}.{frac}")
    };
    match currency {
        "USD" => format!("{sign}${num}"),
        "EUR" => format!("{sign}€{num}"),
        "GBP" => format!("{sign}£{num}"),
        "JPY" => format!("{sign}¥{num}"),
        _ => format!("{sign}{num} {currency}"),
    }
}

fn format_shares_trim(shares: f64) -> String {
    let s = format!("{shares:.4}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Evaluates and formats a stock quote or composable stock math expression cleanly offline.
pub fn format_stock_result(
    quote: &StockQuote,
    op: &StockCalcOp,
    target_currency: Option<&str>,
    fx_rate: Option<f64>,
    fetched_at: i64,
) -> Result<OnlineCalcResult> {
    ensure!(
        quote.price.is_finite() && quote.price > 0.0,
        "Stock price must be finite and positive"
    );
    let unit_price_str = format_stock_money(quote.price, &quote.currency);
    let change_suffix = quote
        .change_percent
        .filter(|c| c.is_finite())
        .map(|c| format!(" ({c:+.2}%)"))
        .unwrap_or_default();
    let name_prefix = quote
        .name
        .as_deref()
        .map(|n| format!("{n} · "))
        .unwrap_or_default();

    let resolve_rate = |target: &str| -> Result<f64> {
        if target.eq_ignore_ascii_case(&quote.currency) {
            return Ok(1.0);
        }
        let target_upper = target.to_ascii_uppercase();
        let rate = fx_rate
            .or_else(|| quote.fx_rates.get(&target_upper).copied())
            .filter(|r| r.is_finite() && *r > 0.0)
            .with_context(|| {
                format!(
                    "Exchange rate {} → {} not provided by configured stock endpoint",
                    quote.currency, target_upper
                )
            })?;
        Ok(rate)
    };

    match op {
        StockCalcOp::Quote => {
            let display_ccy = target_currency
                .map(str::to_ascii_uppercase)
                .unwrap_or_else(|| quote.currency.clone());
            let rate = resolve_rate(&display_ccy)?;
            let converted = quote.price * rate;
            ensure!(converted.is_finite(), "Converted stock price overflowed");
            let price_str = format_stock_money(converted, &display_ccy);
            let fx_note = if display_ccy != quote.currency {
                format!(" ({unit_price_str} {})", quote.currency)
            } else {
                String::new()
            };
            Ok(OnlineCalcResult {
                title: format!("{}: {price_str}{change_suffix}", quote.symbol),
                subtitle: format!("{name_prefix}Stock quote{fx_note} · User-configured stock endpoint"),
                copy_value: price_str,
                source: "Configured stock endpoint".into(),
                fetched_at,
            })
        }
        StockCalcOp::MultiplyShares { shares } => {
            let qty: f64 = shares.parse().context("Invalid share count")?;
            ensure!(qty.is_finite() && qty > 0.0, "Share count must be positive");
            let display_ccy = target_currency
                .map(str::to_ascii_uppercase)
                .unwrap_or_else(|| quote.currency.clone());
            let rate = resolve_rate(&display_ccy)?;
            let total = qty * quote.price * rate;
            ensure!(total.is_finite(), "Stock value calculation overflowed");
            let total_str = format_stock_money(total, &display_ccy);
            Ok(OnlineCalcResult {
                title: format!("{shares} × {} = {total_str}", quote.symbol),
                subtitle: format!(
                    "{name_prefix}{} @ {unit_price_str}{change_suffix} · User-configured stock endpoint",
                    quote.symbol
                ),
                copy_value: total_str,
                source: "Configured stock endpoint".into(),
                fetched_at,
            })
        }
        StockCalcOp::DivideBudget { amount, currency } => {
            let budget: f64 = amount.parse().context("Invalid budget amount")?;
            ensure!(budget.is_finite() && budget > 0.0, "Budget amount must be positive");
            let budget_ccy = currency
                .as_deref()
                .map(str::to_ascii_uppercase)
                .unwrap_or_else(|| quote.currency.clone());
            let budget_in_quote_ccy = if budget_ccy == quote.currency {
                budget
            } else {
                // `fx_rate` / `fx_rates[budget_ccy]` maps 1 unit of quote.currency -> budget_ccy.
                let rate = resolve_rate(&budget_ccy)?;
                budget / rate
            };
            let shares = budget_in_quote_ccy / quote.price;
            ensure!(shares.is_finite() && shares > 0.0, "Share division overflowed");
            let shares_str = format_shares_trim(shares);
            let label = if (shares - 1.0).abs() < 1e-9 {
                "share"
            } else {
                "shares"
            };
            let budget_str = format_stock_money(budget, &budget_ccy);
            Ok(OnlineCalcResult {
                title: format!("{budget_str} / {} = {shares_str} {label}", quote.symbol),
                subtitle: format!(
                    "{name_prefix}{} @ {unit_price_str}{change_suffix} · User-configured stock endpoint",
                    quote.symbol
                ),
                copy_value: format!("{shares_str} {label}"),
                source: "Configured stock endpoint".into(),
                fetched_at,
            })
        }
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
        get_pinned_json_with_api_key(raw_url, query_pairs, None)
    }

    fn get_pinned_json_with_api_key(
        raw_url: &str,
        query_pairs: &[(&str, &str)],
        api_key: Option<&str>,
    ) -> Result<Value> {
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
        let mut req = client.get(url).header(
            reqwest::header::USER_AGENT,
            concat!("XCast/", env!("CARGO_PKG_VERSION"), " (opt-in-calculator)"),
        );
        if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
            req = req
                .header(reqwest::header::AUTHORIZATION, format!("Bearer {key}"))
                .header("X-Api-Key", key);
        }
        let mut resp = req.send()?.error_for_status()?;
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
        if matches!(query, OnlineCalcQuery::Stock { .. }) && !settings.enable_stock_quotes {
            return Ok(None);
        }
        let now = crate::focus::unix_now();
        let key_digest = settings
            .stock_api_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(|k| {
                use sha2::{Digest, Sha256};
                format!("{:x}", Sha256::digest(k.as_bytes()))
            })
            .unwrap_or_default();
        let cache_key = format!(
            "{}|{}|{}|{}|{}",
            raw.trim().to_ascii_lowercase(),
            settings.metric,
            settings.flight_api_url.as_deref().unwrap_or(""),
            settings.stock_api_url.as_deref().unwrap_or(""),
            key_digest
        );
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
                let ext = parse_distance_query_extended(raw);
                format_distance_result_adjusted(
                    &label_a,
                    &label_b,
                    geom_km,
                    route_dist,
                    route_dur,
                    settings.metric,
                    ext.as_ref().map_or(0, |e| e.offset_seconds),
                    ext.as_ref().and_then(|e| e.output_unit),
                    ext.as_ref().is_some_and(|e| e.travel_time_mode),
                    now,
                )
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
            OnlineCalcQuery::Stock {
                symbol,
                op,
                target_currency,
            } => {
                let Some(endpoint) = settings
                    .stock_api_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|u| !u.is_empty())
                else {
                    return Ok(Some(OnlineCalcResult {
                        title: format!("Stock {symbol}: configure HTTPS stock quote endpoint"),
                        subtitle: "Open Online Calculator Settings to supply a stock_api_url endpoint".into(),
                        copy_value: symbol,
                        source: "Stock quotes".into(),
                        fetched_at: now,
                    }));
                };
                let requested_ccy = target_currency.as_deref().or(match &op {
                    StockCalcOp::DivideBudget { currency, .. } => currency.as_deref(),
                    _ => None,
                });
                let mut params = vec![("symbol", symbol.as_str())];
                if let Some(ccy) = requested_ccy {
                    params.push(("currency", ccy));
                }
                let json = get_pinned_json_with_api_key(
                    endpoint,
                    &params,
                    settings.stock_api_key.as_deref(),
                )?;
                let quote = decode_stock_quote_json(&symbol, &json)?;
                format_stock_result(&quote, &op, target_currency.as_deref(), None, now)?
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
        assert!(!settings.enable_stock_quotes);
        assert_eq!(evaluate_online_query(&settings, "= weather in Paris").unwrap(), None);
        assert_eq!(evaluate_online_query(&settings, "= distance from Paris to Lyon").unwrap(), None);
        assert_eq!(evaluate_online_query(&settings, "= flight AF123").unwrap(), None);
        assert_eq!(evaluate_online_query(&settings, "$AAPL").unwrap(), None);
        assert_eq!(evaluate_online_query(&settings, "stock AAPL").unwrap(), None);

        // Even when general online calculator is enabled, stock quotes stay off until opted in.
        let general_only = OnlineCalculatorSettings {
            enabled: true,
            ..Default::default()
        };
        assert_eq!(evaluate_online_query(&general_only, "$AAPL").unwrap(), None);
        assert_eq!(evaluate_online_query(&general_only, "25 $AAPL").unwrap(), None);

        // When opted in without a stock_api_url, returns a configuration hint without hitting network.
        let stock_no_url = OnlineCalculatorSettings {
            enabled: true,
            enable_stock_quotes: true,
            ..Default::default()
        };
        let hint = evaluate_online_query(&stock_no_url, "$AAPL").unwrap().unwrap();
        assert!(hint.title.contains("configure HTTPS stock quote endpoint"));
    }

    #[test]
    fn stock_query_parsing_requires_explicit_prefix_and_supports_math() {
        assert_eq!(
            parse_online_query("stock AAPL"),
            Some(OnlineCalcQuery::Stock {
                symbol: "AAPL".into(),
                op: StockCalcOp::Quote,
                target_currency: None,
            })
        );
        assert_eq!(
            parse_online_query("= stock Apple Inc"),
            Some(OnlineCalcQuery::Stock {
                symbol: "Apple Inc".into(),
                op: StockCalcOp::Quote,
                target_currency: None,
            })
        );
        assert_eq!(
            parse_online_query("$AAPL"),
            Some(OnlineCalcQuery::Stock {
                symbol: "AAPL".into(),
                op: StockCalcOp::Quote,
                target_currency: None,
            })
        );
        assert_eq!(
            parse_online_query("$BRK.B"),
            Some(OnlineCalcQuery::Stock {
                symbol: "BRK.B".into(),
                op: StockCalcOp::Quote,
                target_currency: None,
            })
        );
        assert_eq!(
            parse_online_query("25 $AAPL"),
            Some(OnlineCalcQuery::Stock {
                symbol: "AAPL".into(),
                op: StockCalcOp::MultiplyShares { shares: "25".into() },
                target_currency: None,
            })
        );
        assert_eq!(
            parse_online_query("= 2.5 * $NVDA in EUR"),
            Some(OnlineCalcQuery::Stock {
                symbol: "NVDA".into(),
                op: StockCalcOp::MultiplyShares { shares: "2.5".into() },
                target_currency: Some("EUR".into()),
            })
        );
        assert_eq!(
            parse_online_query("$AAPL in EUR"),
            Some(OnlineCalcQuery::Stock {
                symbol: "AAPL".into(),
                op: StockCalcOp::Quote,
                target_currency: Some("EUR".into()),
            })
        );
        assert_eq!(
            parse_online_query("1000 USD / $MSFT"),
            Some(OnlineCalcQuery::Stock {
                symbol: "MSFT".into(),
                op: StockCalcOp::DivideBudget {
                    amount: "1000".into(),
                    currency: Some("USD".into()),
                },
                target_currency: None,
            })
        );
        assert_eq!(
            parse_online_query("$1,000 / $MSFT"),
            Some(OnlineCalcQuery::Stock {
                symbol: "MSFT".into(),
                op: StockCalcOp::DivideBudget {
                    amount: "1000".into(),
                    currency: Some("USD".into()),
                },
                target_currency: None,
            })
        );

        // Bare tickers, currency amounts, and unrelated words MUST be rejected.
        for bad in [
            "AAPL",
            "= AAPL",
            "MSFT",
            "NVDA",
            "Stocks",
            "stock",
            "$100",
            "$100 + $20",
            "$ 100",
            "$ AAPL",
            "-5 $AAPL",
            "0 $AAPL",
            "0 USD / $MSFT",
            "1000 USD / MSFT",
        ] {
            assert_eq!(parse_stock_query(bad), None, "should reject {bad:?}");
        }
    }

    #[test]
    fn stock_quote_decoding_math_composability_and_settings_validation() -> Result<()> {
        // Generic BYO payload with fx_rates
        let generic = serde_json::json!({
            "symbol": "AAPL",
            "name": "Apple Inc.",
            "price": 200.0,
            "currency": "USD",
            "change_percent": 1.5,
            "fx_rates": { "EUR": 0.90 }
        });
        let quote = decode_stock_quote_json("AAPL", &generic)?;
        assert_eq!(quote.symbol, "AAPL");
        assert_eq!(quote.price, 200.0);
        assert_eq!(quote.currency, "USD");
        assert_eq!(quote.change_percent, Some(1.5));

        let q_res = format_stock_result(&quote, &StockCalcOp::Quote, None, None, 100)?;
        assert_eq!(q_res.title, "AAPL: $200.00 (+1.50%)");
        assert_eq!(q_res.copy_value, "$200.00");

        let eur_res = format_stock_result(&quote, &StockCalcOp::Quote, Some("EUR"), None, 100)?;
        assert_eq!(eur_res.title, "AAPL: €180.00 (+1.50%)");
        assert_eq!(eur_res.copy_value, "€180.00");

        let mult_res = format_stock_result(
            &quote,
            &StockCalcOp::MultiplyShares { shares: "25".into() },
            None,
            None,
            100,
        )?;
        assert_eq!(mult_res.title, "25 × AAPL = $5,000.00");
        assert_eq!(mult_res.copy_value, "$5,000.00");

        let mult_eur = format_stock_result(
            &quote,
            &StockCalcOp::MultiplyShares { shares: "25".into() },
            Some("EUR"),
            None,
            100,
        )?;
        assert_eq!(mult_eur.title, "25 × AAPL = €4,500.00");

        // Division: `1000 USD / $MSFT` @ $400 -> 2.5 shares
        let msft = decode_stock_quote_json(
            "MSFT",
            &serde_json::json!({ "c": 400.0, "dp": -0.75 }),
        )?;
        assert_eq!(msft.symbol, "MSFT");
        assert_eq!(msft.price, 400.0);
        assert_eq!(msft.change_percent, Some(-0.75));
        let div_res = format_stock_result(
            &msft,
            &StockCalcOp::DivideBudget {
                amount: "1000".into(),
                currency: Some("USD".into()),
            },
            None,
            None,
            100,
        )?;
        assert_eq!(div_res.title, "$1,000.00 / MSFT = 2.5 shares");
        assert_eq!(div_res.copy_value, "2.5 shares");

        // Alpha Vantage nested payload
        let av = decode_stock_quote_json(
            "GOOG",
            &serde_json::json!({
                "Global Quote": {
                    "01. symbol": "GOOG",
                    "05. price": "175.25",
                    "10. change percent": "2.10%"
                }
            }),
        )?;
        assert_eq!(av.symbol, "GOOG");
        assert_eq!(av.price, 175.25);
        assert_eq!(av.change_percent, Some(2.1));

        // Invalid quote payloads rejected
        assert!(decode_stock_quote_json("AAPL", &serde_json::json!({ "price": 0.0 })).is_err());
        assert!(decode_stock_quote_json("AAPL", &serde_json::json!({ "price": -5.0 })).is_err());
        assert!(decode_stock_quote_json("AAPL", &serde_json::json!({})).is_err());

        // Missing FX rate for target currency errors cleanly
        assert!(format_stock_result(&msft, &StockCalcOp::Quote, Some("JPY"), None, 100).is_err());

        // Settings backward-compat deserialization & HTTPS enforcement
        let legacy: OnlineCalculatorSettings =
            serde_json::from_str(r#"{"enabled":true,"metric":false}"#)?;
        assert!(!legacy.enable_stock_quotes);
        assert_eq!(legacy.stock_api_url, None);
        assert_eq!(legacy.stock_api_key, None);

        let dir = tempfile::tempdir()?;
        let path = dir.path().join("online-calculator.json");
        let insecure = OnlineCalculatorSettings {
            enabled: true,
            enable_stock_quotes: true,
            stock_api_url: Some("http://example.com/quote".into()),
            ..Default::default()
        };
        assert!(insecure.save_to(&path).is_err());
        let secure = OnlineCalculatorSettings {
            enabled: true,
            enable_stock_quotes: true,
            stock_api_url: Some("https://quotes.example.com/v1/quote".into()),
            stock_api_key: Some("test-key-placeholder".into()),
            ..Default::default()
        };
        secure.save_to(&path)?;
        assert_eq!(OnlineCalculatorSettings::load_from(&path)?, secure);
        Ok(())
    }

    #[test]
    fn extended_distance_and_travel_time_arithmetic_and_units() {
        let q1 = parse_distance_query_extended("= travel time from NYC to Boston + 2h").unwrap();
        assert_eq!(q1.origin, "NYC");
        assert_eq!(q1.destination, "Boston");
        assert_eq!(q1.offset_seconds, 7200);
        assert_eq!(q1.output_unit, None);
        assert!(q1.travel_time_mode);

        let q2 = parse_distance_query_extended(
            "= travel time from NYC to Boston - 15m in minutes",
        )
        .unwrap();
        assert_eq!(q2.offset_seconds, -900);
        assert_eq!(q2.output_unit, Some(TravelTimeUnit::Minutes));

        let q3 =
            parse_distance_query_extended("= distance from Paris to Lyon in hours").unwrap();
        assert_eq!(q3.origin, "Paris");
        assert_eq!(q3.destination, "Lyon");
        assert_eq!(q3.offset_seconds, 0);
        assert_eq!(q3.output_unit, Some(TravelTimeUnit::Hours));
        assert!(!q3.travel_time_mode);

        let q4 =
            parse_distance_query_extended("= drive time from SF to LA + 1h 30m").unwrap();
        assert_eq!(q4.offset_seconds, 5400);
        assert_eq!(parse_distance_query("= travel time from NYC to Boston + 2h"), Some(("NYC".into(), "Boston".into())));

        let res = format_distance_result_adjusted(
            "NYC",
            "Boston",
            306.0,
            Some(346_000.0),
            Some(14_400.0),
            true,
            7200,
            None,
            true,
            100,
        );
        assert_eq!(res.copy_value, "6h 0m");
        assert!(res.title.contains("6h 0m"));
        assert!(res.subtitle.contains("base 4h 0m + 2h 0m"));

        let mins = format_distance_result_adjusted(
            "NYC",
            "Boston",
            306.0,
            Some(346_000.0),
            Some(5400.0),
            true,
            -900,
            Some(TravelTimeUnit::Minutes),
            true,
            100,
        );
        assert_eq!(mins.copy_value, "75 minutes");

        let hrs = format_distance_result_adjusted(
            "Paris",
            "Lyon",
            392.0,
            Some(465_000.0),
            Some(16_200.0),
            true,
            0,
            Some(TravelTimeUnit::Hours),
            false,
            100,
        );
        assert_eq!(hrs.copy_value, "4.50 hours");
    }
}
