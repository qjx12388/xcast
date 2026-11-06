use anyhow::{bail, Context as _, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::Read,
    net::ToSocketAddrs,
    path::PathBuf,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use xcast_core::{format_conversion, Entry, EntryKind};

const MAX_BYTES: u64 = 128 * 1024;
const TTL: u64 = 24 * 60 * 60;
const HOST: &str = "api.frankfurter.dev";

#[derive(Debug, PartialEq)]
struct Query {
    amount: f64,
    from: String,
    to: String,
}

fn code(value: &str) -> bool {
    value.len() == 3 && value.bytes().all(|ch| ch.is_ascii_uppercase())
}

fn parse(query: &str) -> Option<Query> {
    let words: Vec<_> = query.trim().strip_prefix('=')?.split_whitespace().collect();
    if words.len() != 4 || !matches!(words[2].to_ascii_lowercase().as_str(), "to" | "in") {
        return None;
    }
    let from = words[1].to_ascii_uppercase();
    let to = words[3].to_ascii_uppercase();
    // Three-letter physical units (e.g. lbs) still belong to the local calculator.
    if xcast_core::convert_units(&words.join(" ")).is_some() || !code(&from) || !code(&to) {
        return None;
    }
    let amount: f64 = words[0].parse().ok()?;
    amount.is_finite().then_some(Query { amount, from, to })
}

pub fn is_query(query: &str) -> bool {
    parse(query).is_some()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Rates {
    amount: f64,
    base: String,
    date: String,
    rates: HashMap<String, f64>,
}

impl Rates {
    fn validate(&self) -> Result<()> {
        let date = self.date.as_bytes();
        let year = self
            .date
            .get(..4)
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0);
        let month = self
            .date
            .get(5..7)
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0);
        let day = self
            .date
            .get(8..)
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0);
        let days = match month {
            2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            _ => 0,
        };
        if self.base != "EUR"
            || self.amount != 1.
            || date.len() != 10
            || date[4] != b'-'
            || date[7] != b'-'
            || year < 1999
            || day == 0
            || day > days
            || self.rates.is_empty()
            || self.rates.len() > 200
            || self.rates.iter().any(|(key, value)| {
                !code(key) || !value.is_finite() || *value <= 0. || (key == "EUR" && *value != 1.)
            })
        {
            bail!("Invalid exchange-rate response");
        }
        Ok(())
    }

    fn convert(&self, query: &Query) -> Option<f64> {
        let rate = |code: &str| {
            if code == "EUR" {
                Some(1.)
            } else {
                self.rates.get(code).copied()
            }
        };
        let value = query.amount / rate(&query.from)? * rate(&query.to)?;
        value.is_finite().then_some(value)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Cache {
    fetched_at: u64,
    data: Rates,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Cache {
    fn fresh(&self, at: u64) -> bool {
        self.fetched_at <= at && at - self.fetched_at < TTL
    }
}

pub struct Currency {
    cache: Option<Cache>,
    path: PathBuf,
    pending: bool,
    last_attempt: Option<Instant>,
    error: Option<String>,
}

impl Currency {
    pub fn new(path: PathBuf) -> Self {
        let cache = (|| -> Result<Cache> {
            let mut bytes = Vec::new();
            std::fs::File::open(&path)?
                .take(MAX_BYTES + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 > MAX_BYTES {
                bail!("Exchange cache exceeds limit");
            }
            let cache: Cache = serde_json::from_slice(&bytes)?;
            cache.data.validate()?;
            Ok(cache)
        })()
        .ok();
        Self {
            cache,
            path,
            pending: false,
            last_attempt: None,
            error: None,
        }
    }

    pub fn begin(&mut self, query: &str) -> bool {
        if !is_query(query)
            || self.pending
            || self.cache.as_ref().is_some_and(|cache| cache.fresh(now()))
            || self
                .last_attempt
                .is_some_and(|at| at.elapsed() < Duration::from_secs(60))
        {
            return false;
        }
        self.pending = true;
        self.last_attempt = Some(Instant::now());
        self.error = None;
        true
    }

    pub fn finish(&mut self, result: Result<Cache>) {
        self.pending = false;
        match result {
            Ok(cache) => {
                // Cache failure does not discard a valid in-memory conversion.
                let _ = (|| -> Result<()> {
                    if let Some(parent) = self.path.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    let temp = self
                        .path
                        .with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
                    std::fs::write(&temp, serde_json::to_vec(&cache)?)?;
                    if let Err(error) = std::fs::rename(&temp, &self.path) {
                        let _ = std::fs::remove_file(temp);
                        return Err(error.into());
                    }
                    Ok(())
                })();
                self.cache = Some(cache);
                self.error = None;
            }
            Err(error) => self.error = Some(format!("Exchange rates unavailable: {error}")),
        }
    }

    pub fn result(&self, query: &str) -> (Option<Entry>, Option<String>) {
        let Some(query) = parse(query) else {
            return (None, None);
        };
        if let Some(cache) = &self.cache {
            if let Some(value) = cache.data.convert(&query) {
                let value = format_conversion(value);
                let cached = if cache.fresh(now()) {
                    ""
                } else {
                    " · cached/offline"
                };
                return (
                    Some(Entry {
                        id: "calculator:currency".into(),
                        kind: EntryKind::Calculator,
                        title: format!("{value} {}", query.to),
                        target: value,
                        subtitle: format!(
                            "Copy result · Frankfurter/ECB · {}{cached}",
                            cache.data.date
                        ),
                    }),
                    None,
                );
            }
            return (
                None,
                Some("Currency unsupported or result out of range (Frankfurter/ECB)".into()),
            );
        }
        (
            None,
            Some(
                self.error
                    .clone()
                    .unwrap_or_else(|| "Loading exchange rates…".into()),
            ),
        )
    }
}

pub fn fetch() -> Result<Cache> {
    // The host is fixed, DNS is pinned to a public address, proxies and redirects
    // are disabled. Neither queries nor rate payloads can choose another URL.
    let address = (HOST, 443)
        .to_socket_addrs()?
        .find(|address| crate::remote_image::public_ip(address.ip()))
        .context("Exchange-rate host has no public address")?;
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .resolve(HOST, address)
        .build()?;
    let mut response = client
        .get(format!("https://{HOST}/v1/latest?base=EUR"))
        .send()?
        .error_for_status()?;
    if response
        .content_length()
        .is_some_and(|size| size > MAX_BYTES)
    {
        bail!("Exchange rates exceed size limit");
    }
    let mut bytes = Vec::new();
    (&mut response)
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        bail!("Exchange rates exceed size limit");
    }
    let data: Rates = serde_json::from_slice(&bytes)?;
    data.validate()?;
    Ok(Cache {
        fetched_at: now(),
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache() -> Cache {
        Cache {
            fetched_at: now(),
            data: serde_json::from_value(serde_json::json!({
                "amount":1.,"base":"EUR","date":"2026-11-04","rates":{"USD":1.2,"CNY":8.4}
            }))
            .unwrap(),
        }
    }

    #[test]
    fn currency_parsing_excludes_units_and_nonfinite_amounts() {
        assert_eq!(
            parse("= 100 usd to cny"),
            Some(Query {
                amount: 100.,
                from: "USD".into(),
                to: "CNY".into()
            })
        );
        for query in [
            "100 USD to CNY",
            "= NaN USD to CNY",
            "= 1 lbs to lbs",
            "= 1 USD to https://host",
        ] {
            assert!(parse(query).is_none(), "{query}");
        }
    }

    #[test]
    fn cross_rates_euro_and_overflow_are_handled() {
        let rates = cache().data;
        assert!((rates.convert(&parse("= 100 USD to CNY").unwrap()).unwrap() - 700.).abs() < 1e-9);
        assert_eq!(
            format_conversion(rates.convert(&parse("= 100 USD to CNY").unwrap()).unwrap()),
            "700"
        );
        assert_eq!(rates.convert(&parse("= 10 EUR to USD").unwrap()), Some(12.));
        assert!(rates.convert(&parse("= 1 XYZ to USD").unwrap()).is_none());
        assert!(rates
            .convert(&parse("= 1e308 EUR to CNY").unwrap())
            .is_none());
    }

    #[test]
    fn invalid_rates_and_dates_are_rejected() {
        let valid = cache().data;
        valid.validate().unwrap();
        for date in [
            "2026-02-29",
            "2026-04-31",
            "2026-13-01",
            "2026-11-00",
            "x",
            "2026-11-041",
        ] {
            let mut invalid = valid.clone();
            invalid.date = date.into();
            assert!(invalid.validate().is_err());
        }
        for rate in [0., -1., f64::INFINITY, f64::NAN] {
            let mut invalid = valid.clone();
            invalid.rates.insert("USD".into(), rate);
            assert!(invalid.validate().is_err());
        }
        let mut invalid = valid;
        invalid.base = "USD".into();
        assert!(invalid.validate().is_err());
    }

    #[test]
    fn cache_survives_offline_failure_and_uses_one_refresh_with_backoff() {
        let path =
            std::env::temp_dir().join(format!("xcast-rates-test-{}.json", uuid::Uuid::new_v4()));
        let mut state = Currency::new(path.clone());
        assert!(state.begin("= 100 USD to CNY"));
        assert!(!state.begin("= 1 EUR to USD"));
        state.finish(Ok(cache()));
        assert!(!state.begin("= 1 EUR to USD"));
        let mut reopened = Currency::new(path.clone());
        let cached = reopened.cache.as_mut().unwrap();
        assert!(cached.fresh(now()));
        assert!(!cached.fresh(cached.fetched_at.saturating_sub(1)));
        cached.fetched_at = now() - TTL;
        assert!(reopened.begin("= 1 EUR to USD"));
        reopened.finish(Err(anyhow::anyhow!("offline")));
        let (entry, _) = reopened.result("= 100 USD to CNY");
        let entry = entry.unwrap();
        assert_eq!(entry.target, "700");
        assert!(entry.subtitle.contains("2026-11-04 · cached/offline"));
        assert!(!reopened.begin("= 1 EUR to USD"));
        std::fs::remove_file(path).unwrap();
    }
}
