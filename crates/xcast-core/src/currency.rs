use crate::{format_conversion, Entry, EntryKind};
use anyhow::{bail, Context as _, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::Read,
    net::ToSocketAddrs,
    path::PathBuf,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAX_BYTES: u64 = 128 * 1024;
const TTL: u64 = 24 * 60 * 60;
const HOST: &str = "api.frankfurter.dev";
const CRYPTO_MAX_BYTES: u64 = 64 * 1024;
const CRYPTO_TTL: u64 = 5 * 60;
const CRYPTO_HOST: &str = "api.coingecko.com";

pub const SUPPORTED_CRYPTO: &[(&str, &str)] = &[
    ("BTC", "bitcoin"),
    ("ETH", "ethereum"),
    ("SOL", "solana"),
    ("USDC", "usd-coin"),
    ("USDT", "tether"),
    ("HYPE", "hyperliquid"),
    ("ZEC", "zcash"),
    ("DAI", "dai"),
    ("NEAR", "near"),
    ("SUI", "sui"),
    ("HBAR", "hedera-hashgraph"),
    ("TAO", "bittensor"),
    ("CRO", "crypto-com-chain"),
    ("QNT", "quant-network"),
];

#[derive(Debug, PartialEq)]
struct Query {
    amount: f64,
    from: String,
    to: String,
}

fn code(value: &str) -> bool {
    value.len() == 3 && value.bytes().all(|ch| ch.is_ascii_uppercase())
}

pub fn is_crypto_ticker(value: &str) -> bool {
    let upper = value.to_ascii_uppercase();
    SUPPORTED_CRYPTO.iter().any(|(ticker, _)| *ticker == upper)
}

fn ticker_code(value: &str) -> bool {
    code(value) || is_crypto_ticker(value)
}

fn parse(query: &str) -> Option<Query> {
    let words: Vec<_> = query.trim().strip_prefix('=')?.split_whitespace().collect();
    if words.len() != 4 || !matches!(words[2].to_ascii_lowercase().as_str(), "to" | "in") {
        return None;
    }
    let from = words[1].to_ascii_uppercase();
    let to = words[3].to_ascii_uppercase();
    // Three-letter physical units (e.g. lbs) still belong to the local calculator.
    if crate::convert_units(&words.join(" ")).is_some() || !ticker_code(&from) || !ticker_code(&to)
    {
        return None;
    }
    let amount: f64 = words[0].parse().ok()?;
    amount.is_finite().then_some(Query { amount, from, to })
}

pub fn is_query(query: &str) -> bool {
    parse(query).is_some()
}

pub fn is_crypto_query(query: &str) -> bool {
    parse(query).is_some_and(|q| is_crypto_ticker(&q.from) || is_crypto_ticker(&q.to))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CryptoRates {
    pub fetched_at: u64,
    pub usd_prices: HashMap<String, f64>,
}

impl CryptoRates {
    fn fresh(&self, at: u64) -> bool {
        self.fetched_at <= at && at - self.fetched_at < CRYPTO_TTL
    }
}

pub fn convert_crypto_amount(
    amount: f64,
    from: &str,
    to: &str,
    crypto_usd: &HashMap<String, f64>,
    fiat_eur_rates: Option<&HashMap<String, f64>>,
) -> Option<f64> {
    if !amount.is_finite() {
        return None;
    }
    let unit_usd = |ticker: &str| -> Option<f64> {
        let upper = ticker.to_ascii_uppercase();
        let price = if upper == "USD" {
            1.0
        } else if is_crypto_ticker(&upper) {
            *crypto_usd.get(&upper)?
        } else {
            let rates = fiat_eur_rates?;
            let usd_per_eur = *rates.get("USD")?;
            if upper == "EUR" {
                usd_per_eur
            } else {
                usd_per_eur / *rates.get(&upper)?
            }
        };
        (price.is_finite() && price > 0.0).then_some(price)
    };
    let result = amount * unit_usd(from)? / unit_usd(to)?;
    result.is_finite().then_some(result)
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
    crypto_cache: Option<CryptoRates>,
    crypto_pending: bool,
    crypto_last_attempt: Option<Instant>,
    crypto_error: Option<String>,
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
            crypto_cache: None,
            crypto_pending: false,
            crypto_last_attempt: None,
            crypto_error: None,
        }
    }

    pub fn begin(&mut self, query: &str) -> bool {
        let Some(parsed) = parse(query) else {
            return false;
        };
        let needs_fiat = (!is_crypto_ticker(&parsed.from) && parsed.from != "USD")
            || (!is_crypto_ticker(&parsed.to) && parsed.to != "USD");
        if !needs_fiat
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

    pub fn begin_crypto(&mut self, query: &str, online_enabled: bool) -> bool {
        if !online_enabled
            || !is_crypto_query(query)
            || self.crypto_pending
            || self
                .crypto_cache
                .as_ref()
                .is_some_and(|cache| cache.fresh(now()))
            || self
                .crypto_last_attempt
                .is_some_and(|at| at.elapsed() < Duration::from_secs(60))
        {
            return false;
        }
        self.crypto_pending = true;
        self.crypto_last_attempt = Some(Instant::now());
        self.crypto_error = None;
        true
    }

    pub fn finish_crypto(&mut self, result: Result<CryptoRates>) {
        self.crypto_pending = false;
        match result {
            Ok(rates) => {
                self.crypto_cache = Some(rates);
                self.crypto_error = None;
            }
            Err(error) => self.crypto_error = Some(format!("Crypto prices unavailable: {error}")),
        }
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
        self.result_with_online(query, false)
    }

    pub fn result_with_online(
        &self,
        query: &str,
        online_enabled: bool,
    ) -> (Option<Entry>, Option<String>) {
        let Some(query) = parse(query) else {
            return (None, None);
        };
        if is_crypto_ticker(&query.from) || is_crypto_ticker(&query.to) {
            if !online_enabled {
                return (
                    None,
                    Some(
                        "Enable Online Calculator in Settings for live crypto prices (CoinGecko)"
                            .into(),
                    ),
                );
            }
            let needs_fiat = (!is_crypto_ticker(&query.from) && query.from != "USD")
                || (!is_crypto_ticker(&query.to) && query.to != "USD");
            let Some(crypto) = &self.crypto_cache else {
                return (
                    None,
                    Some(
                        self.crypto_error
                            .clone()
                            .unwrap_or_else(|| "Loading crypto prices…".into()),
                    ),
                );
            };
            if needs_fiat && self.cache.is_none() {
                return (
                    None,
                    Some(
                        self.error
                            .clone()
                            .unwrap_or_else(|| "Loading exchange rates…".into()),
                    ),
                );
            }
            if let Some(value) = convert_crypto_amount(
                query.amount,
                &query.from,
                &query.to,
                &crypto.usd_prices,
                self.cache.as_ref().map(|c| &c.data.rates),
            ) {
                let value = format_conversion(value);
                let cached = if crypto.fresh(now()) {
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
                        subtitle: format!("Copy result · CoinGecko{cached}"),
                    }),
                    None,
                );
            }
            return (
                None,
                Some("Currency unsupported or result out of range (CoinGecko)".into()),
            );
        }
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
        .find(|address| !crate::ai::is_blocked_ip(address.ip()))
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

pub fn fetch_crypto_rates() -> Result<CryptoRates> {
    // Fixed host and fixed 14-coin query: user-typed text is never sent to CoinGecko.
    let address = (CRYPTO_HOST, 443)
        .to_socket_addrs()?
        .find(|address| !crate::ai::is_blocked_ip(address.ip()))
        .context("Crypto price host has no public address")?;
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .resolve(CRYPTO_HOST, address)
        .build()?;
    let ids = SUPPORTED_CRYPTO
        .iter()
        .map(|(_, id)| *id)
        .collect::<Vec<_>>()
        .join(",");
    let url = format!("https://{CRYPTO_HOST}/api/v3/simple/price?ids={ids}&vs_currencies=usd");
    let mut response = client.get(url).send()?.error_for_status()?;
    if response
        .content_length()
        .is_some_and(|size| size > CRYPTO_MAX_BYTES)
    {
        bail!("Crypto price response exceeds size limit");
    }
    let mut bytes = Vec::new();
    (&mut response)
        .take(CRYPTO_MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > CRYPTO_MAX_BYTES {
        bail!("Crypto price response exceeds size limit");
    }
    let payload: serde_json::Value = serde_json::from_slice(&bytes)?;
    let mut usd_prices = HashMap::new();
    for (ticker, id) in SUPPORTED_CRYPTO {
        if let Some(price) = payload
            .get(*id)
            .and_then(|v| v.get("usd"))
            .and_then(serde_json::Value::as_f64)
            .filter(|p| p.is_finite() && *p > 0.0)
        {
            usd_prices.insert((*ticker).to_owned(), price);
        }
    }
    if usd_prices.is_empty() {
        bail!("No valid crypto prices returned");
    }
    Ok(CryptoRates {
        fetched_at: now(),
        usd_prices,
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

    #[test]
    fn crypto_tickers_conversion_and_offline_gate() {
        assert_eq!(SUPPORTED_CRYPTO.len(), 14);
        for ticker in ["USDC", "USDT", "HYPE", "NEAR", "HBAR", "BTC", "QNT"] {
            assert!(is_crypto_ticker(ticker), "{ticker}");
        }
        assert_eq!(
            parse("= 250 usdc to hype"),
            Some(Query {
                amount: 250.,
                from: "USDC".into(),
                to: "HYPE".into(),
            })
        );
        assert!(is_crypto_query("= 2 hbar to usd"));
        assert!(!is_crypto_query("= 10 usd to eur"));

        let mut crypto_usd = HashMap::new();
        crypto_usd.insert("BTC".into(), 100_000.0);
        crypto_usd.insert("ETH".into(), 4_000.0);
        crypto_usd.insert("USDC".into(), 1.0);
        let fiat = cache().data.rates;
        assert_eq!(
            convert_crypto_amount(2.0, "BTC", "USD", &crypto_usd, None),
            Some(200_000.0)
        );
        assert_eq!(
            convert_crypto_amount(1.0, "BTC", "ETH", &crypto_usd, None),
            Some(25.0)
        );
        assert!(
            (convert_crypto_amount(1.2, "BTC", "EUR", &crypto_usd, Some(&fiat)).unwrap()
                - 100_000.0)
                .abs()
                < 1e-6
        );
        assert!(
            (convert_crypto_amount(120_000.0, "USD", "BTC", &crypto_usd, None).unwrap() - 1.2)
                .abs()
                < 1e-9
        );

        let path =
            std::env::temp_dir().join(format!("xcast-crypto-test-{}.json", uuid::Uuid::new_v4()));
        let mut state = Currency::new(path);
        assert!(!state.begin_crypto("= 1 BTC to USD", false));
        assert!(!state.begin("= 1 BTC to USD"));
        let (entry, msg) = state.result_with_online("= 1 BTC to USD", false);
        assert!(entry.is_none());
        assert!(msg.unwrap().contains("Enable Online Calculator"));
        assert!(state.begin_crypto("= 1 BTC to USD", true));
        state.finish_crypto(Ok(CryptoRates {
            fetched_at: now(),
            usd_prices: crypto_usd,
        }));
        let (entry, msg) = state.result_with_online("= 1 BTC to USD", true);
        assert!(msg.is_none());
        assert_eq!(entry.unwrap().title, "100000 USD");
    }
}
