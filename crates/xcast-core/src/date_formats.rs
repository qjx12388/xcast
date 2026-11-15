use crate::date_offsets::Offset;
use anyhow::{bail, Context, Result};
use chrono::{DateTime, Datelike, NaiveDate, NaiveTime, TimeZone, Timelike, Utc};
use chrono_tz::Tz;
use icu_calendar::{Date, Gregorian};
use icu_datetime::{
    fieldsets::{enums::CompositeFieldSet, E, T, YMD},
    input::ZonedDateTime,
    pattern::{DateTimePattern, FixedCalendarDateTimeNames},
    DateTimeFormatter, DateTimeFormatterPreferences, NoCalendarFormatter,
};
use icu_decimal::{input::Decimal, options::GroupingStrategy, DecimalFormatter};
use icu_locale::Locale;
use icu_time::{zone::IanaParser, Time};
use writeable::{TryWriteable, Writeable};

#[cfg(target_os = "macos")]
#[path = "date_defaults_macos.rs"]
mod date_defaults_macos;

fn normalize_locale(locale: Option<&str>) -> String {
    match locale {
        None | Some("C") | Some("POSIX") => "en-US".to_owned(),
        Some(locale) => locale.replace('_', "-"),
    }
}

#[cfg(unix)]
fn zone_override(value: &str) -> Option<Tz> {
    value.strip_prefix(':').unwrap_or(value).parse().ok()
}

/// A single captured instant and its local zone and locale, reusable for every placeholder.
#[derive(Clone, Debug)]
pub struct SnippetClock {
    instant: DateTime<Utc>,
    zone: Option<Tz>,
    locale: Locale,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    system_preferences: bool,
    date: String,
    time: String,
}
impl SnippetClock {
    pub fn capture() -> Result<Self> {
        let instant = Utc::now();
        #[cfg(unix)]
        let zone = match std::env::var("TZ") {
            Ok(value) => zone_override(&value),
            Err(std::env::VarError::NotPresent) => iana_time_zone::get_timezone()
                .ok()
                .and_then(|s| s.parse().ok()),
            Err(std::env::VarError::NotUnicode(_)) => None,
        };
        #[cfg(not(unix))]
        let zone = iana_time_zone::get_timezone()
            .ok()
            .and_then(|s| s.parse().ok());
        let locale = normalize_locale(sys_locale::get_locale().as_deref());
        // Local clock retains POSIX/TZif settings that cannot be represented as an IANA zone.
        Self::from_capture(
            instant,
            instant.with_timezone(&chrono::Local).naive_local(),
            zone,
            &locale,
        )
    }
    fn from_capture(
        instant: DateTime<Utc>,
        local: chrono::NaiveDateTime,
        zone: Option<Tz>,
        locale: &str,
    ) -> Result<Self> {
        let locale: Locale = locale
            .parse()
            .map_err(|_| anyhow::anyhow!("Invalid clock locale"))?;
        Ok(Self {
            instant,
            zone,
            locale,
            system_preferences: true,
            date: local.format("%Y-%m-%d").to_string(),
            time: local.format("%H:%M:%S").to_string(),
        })
    }

    pub fn from_rfc3339(instant: &str, time_zone: &str, locale: &str) -> Result<Self> {
        let instant = DateTime::parse_from_rfc3339(instant)
            .context("Invalid clock instant")?
            .with_timezone(&Utc);
        let zone: Tz = time_zone
            .parse()
            .map_err(|_| anyhow::anyhow!("Invalid clock time zone"))?;
        let locale: Locale = locale
            .parse()
            .map_err(|_| anyhow::anyhow!("Invalid clock locale"))?;
        let local = instant.with_timezone(&zone);
        Ok(Self {
            instant,
            zone: Some(zone),
            locale,
            system_preferences: false,
            date: local.format("%Y-%m-%d").to_string(),
            time: local.format("%H:%M:%S").to_string(),
        })
    }
    /// Creates a deterministic clock with UTC and en-US when only legacy local strings exist.
    pub fn from_local_strings(date: &str, time: &str) -> Result<Self> {
        let date = NaiveDate::parse_from_str(date, "%Y-%m-%d").context("Invalid clock date")?;
        let time = NaiveTime::parse_from_str(time, "%H:%M:%S").context("Invalid clock time")?;
        Self::from_rfc3339(&date.and_time(time).and_utc().to_rfc3339(), "UTC", "en-US")
    }
    pub fn date(&self) -> &str {
        &self.date
    }
    pub fn time(&self) -> &str {
        &self.time
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum DateKind {
    Date,
    Time,
    Day,
    DateTime,
}

pub(crate) fn parse_date_locale(value: &str) -> Result<Locale> {
    if value.contains('_') || value.len() > 1024 {
        bail!("Invalid date locale");
    }
    let locale: Locale = value
        .parse()
        .map_err(|_| anyhow::anyhow!("Invalid date locale"))?;
    if !crate::quarter_names::has_locale(&locale) {
        bail!("Unsupported date locale");
    }
    DateTimeFormatterPreferences::from_locale_strict(&locale)
        .map_err(|e| anyhow::anyhow!("Unsupported date locale preferences: {e:?}"))?;
    Ok(locale)
}

pub(crate) fn render_localized(
    clock: &SnippetClock,
    kind: DateKind,
    offset: Option<&Offset>,
    locale: Option<&Locale>,
) -> Result<String> {
    let local = if let Some(zone) = clock.zone {
        clock.instant.with_timezone(&zone).naive_local()
    } else {
        let date = NaiveDate::parse_from_str(&clock.date, "%Y-%m-%d")?;
        let time = NaiveTime::parse_from_str(&clock.time, "%H:%M:%S")?;
        date.and_time(time)
    };
    let local = match offset {
        Some(offset) => offset.apply_datetime(local)?,
        None => local,
    };
    if let (Some(zone), Some(_)) = (clock.zone, offset) {
        zone.from_local_datetime(&local)
            .single()
            .context("Date offset lands in an ambiguous or nonexistent local time")?;
    }
    #[cfg(target_os = "macos")]
    if locale.is_none() && clock.system_preferences {
        let (instant, zone) = match clock.zone {
            Some(zone) if offset.is_some() => (
                zone.from_local_datetime(&local)
                    .single()
                    .context("Date offset lands in an ambiguous or nonexistent local time")?
                    .with_timezone(&Utc),
                zone,
            ),
            Some(zone) => (clock.instant, zone),
            // Preserve captured POSIX/TZif wall time even when Foundation cannot resolve its zone.
            None => (local.and_utc(), chrono_tz::UTC),
        };
        return date_defaults_macos::render(kind, instant, Some(zone));
    }
    let date = Date::try_new_iso(local.year(), local.month() as u8, local.day() as u8)
        .map_err(|e| anyhow::anyhow!("Invalid date: {e:?}"))?;
    let time = Time::try_new(
        local.hour() as u8,
        local.minute() as u8,
        local.second() as u8,
        local.nanosecond(),
    )
    .map_err(|e| anyhow::anyhow!("Invalid time: {e:?}"))?;
    let prefs = DateTimeFormatterPreferences::from_locale_strict(locale.unwrap_or(&clock.locale))
        .map_err(|e| anyhow::anyhow!("Unsupported date locale preferences: {e:?}"))?;
    let output = match kind {
        DateKind::Date => DateTimeFormatter::try_new(prefs, YMD::medium())
            .map_err(|e| anyhow::anyhow!("Unsupported date locale: {e:?}"))?
            .format(&date)
            .write_to_string()
            .into_owned(),
        DateKind::Day => DateTimeFormatter::try_new(prefs, E::long())
            .map_err(|e| anyhow::anyhow!("Unsupported date locale: {e:?}"))?
            .format(&date)
            .write_to_string()
            .into_owned(),
        DateKind::Time => NoCalendarFormatter::try_new(prefs, T::hm())
            .map_err(|e| anyhow::anyhow!("Unsupported date locale: {e:?}"))?
            .format(&time)
            .write_to_string()
            .into_owned(),
        DateKind::DateTime => DateTimeFormatter::try_new(prefs, YMD::medium().with_time_hm())
            .map_err(|e| anyhow::anyhow!("Unsupported date locale: {e:?}"))?
            .format(&icu_datetime::input::DateTime { date, time })
            .write_to_string()
            .into_owned(),
    };
    if output.len() > 1024 * 1024 {
        bail!("Date output exceeds limit");
    }
    Ok(output)
}

#[derive(Clone, Debug)]
enum Part {
    Literal(String),
    Field(char, usize),
}
#[derive(Clone, Debug)]
pub(crate) struct DateFormat(Vec<Part>);
impl DateFormat {
    pub(crate) fn parse(pattern: &str) -> Result<Self> {
        if pattern.len() > 1024 {
            bail!("Date format exceeds limit");
        }
        let mut parts = Vec::new();
        let mut chars = pattern.chars().peekable();
        let mut literal = String::new();
        let mut quoted = false;
        while let Some(c) = chars.next() {
            if c == '\'' {
                if chars.peek() == Some(&'\'') {
                    chars.next();
                    literal.push('\'');
                } else {
                    quoted = !quoted;
                }
            } else if !quoted && c.is_ascii_alphabetic() {
                if !literal.is_empty() {
                    parts.push(Part::Literal(std::mem::take(&mut literal)));
                }
                let mut n = 1;
                while chars.peek() == Some(&c) {
                    chars.next();
                    n += 1;
                }
                // shortcut: unsupported ICU4X fields need a complete CLDR-backed engine before enabling.
                let valid = match c {
                    'y' | 'u' => n <= 6,
                    'G' | 'M' | 'L' => n <= 5,
                    'E' => n <= 6,
                    'd' | 'H' | 'h' | 'K' | 'm' | 's' => n <= 2,
                    'D' => n <= 3,
                    'F' => n == 1,
                    'a' => n <= 5,
                    'S' => n <= 9,
                    'Q' | 'q' => n <= 4,
                    'z' => n <= 4,
                    'Z' | 'X' | 'x' => n <= 5,
                    'v' | 'O' => n == 1 || n == 4,
                    'V' => n == 1 || n == 3 || n == 4,
                    _ => false,
                };
                if !valid {
                    bail!("Unsupported date format field: {}", c.to_string().repeat(n));
                }
                parts.push(Part::Field(c, n));
            } else {
                literal.push(c);
            }
        }
        if quoted {
            bail!("Unterminated date format quote");
        }
        if !literal.is_empty() {
            parts.push(Part::Literal(literal));
        }
        Ok(Self(parts))
    }
    pub(crate) fn render(&self, clock: &SnippetClock, offset: Option<&Offset>) -> Result<String> {
        // Without an IANA zone, custom formats cannot reliably resolve names or offset transitions.
        let zone = clock
            .zone
            .context("Custom date formats require an IANA time zone")?;
        let local = clock.instant.with_timezone(&zone);
        let naive = match offset {
            Some(o) => o.apply_datetime(local.naive_local())?,
            None => local.naive_local(),
        };
        let resolved = if offset.is_some() {
            zone.from_local_datetime(&naive)
                .single()
                .context("Date offset lands in an ambiguous or nonexistent local time")?
        } else {
            local
        };
        let input = format!("{}[{}]", resolved.to_rfc3339(), zone);
        let zoned = ZonedDateTime::try_strict_from_str(&input, Gregorian, IanaParser::new())
            .map_err(|e| anyhow::anyhow!("Invalid zoned clock: {e:?}"))?;
        let mut result = String::new();
        for part in &self.0 {
            match part {
                Part::Literal(s) => result.push_str(s),
                Part::Field(c @ ('Q' | 'q'), n) if *n >= 3 => {
                    use chrono::Datelike;
                    result.push_str(crate::quarter_names::quarter_name(
                        &clock.locale,
                        naive.month0() / 3 + 1,
                        *c == 'q',
                        *n == 4,
                    )?);
                }
                Part::Field('S' | 'Q' | 'q', n) => {
                    use chrono::Datelike;
                    let value = match part {
                        Part::Field('S', _) => naive.nanosecond() / 10_u32.pow(9 - *n as u32),
                        _ => naive.month0() / 3 + 1,
                    };
                    let mut decimal = Decimal::from(value);
                    decimal.pad_start(*n as i16);
                    let formatter = DecimalFormatter::try_new(
                        clock.locale.clone().into(),
                        GroupingStrategy::Never.into(),
                    )
                    .map_err(|e| anyhow::anyhow!("Unsupported date locale: {e:?}"))?;
                    formatter
                        .format(&decimal)
                        .write_to(&mut result)
                        .map_err(|e| anyhow::anyhow!("Date output error: {e:?}"))?;
                }
                Part::Field(c, n) => {
                    let pattern: DateTimePattern = c
                        .to_string()
                        .repeat(*n)
                        .parse()
                        .map_err(|e| anyhow::anyhow!("Invalid date format: {e:?}"))?;
                    let mut names =
                        FixedCalendarDateTimeNames::<Gregorian, CompositeFieldSet>::try_new(
                            clock.locale.clone().into(),
                        )
                        .map_err(|e| anyhow::anyhow!("Unsupported date locale: {e:?}"))?;
                    let formatter = names
                        .include_for_pattern(&pattern)
                        .map_err(|e| anyhow::anyhow!("Unsupported date format field: {e:?}"))?;
                    formatter
                        .format(&zoned)
                        .try_write_to(&mut result)
                        .map_err(|e| anyhow::anyhow!("Date output error: {e:?}"))?
                        .map_err(|e| anyhow::anyhow!("Date format error: {e:?}"))?;
                }
            }
            if result.len() > 1024 * 1024 {
                bail!("Date format output exceeds limit");
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn clock(instant: &str) -> SnippetClock {
        SnippetClock::from_rfc3339(instant, "America/Los_Angeles", "en-US").unwrap()
    }
    fn format(pattern: &str, clock: &SnippetClock) -> String {
        DateFormat::parse(pattern)
            .unwrap()
            .render(clock, None)
            .unwrap()
    }
    #[test]
    fn localized_defaults_and_locale_validation() {
        let c = clock("2024-03-05T17:06:07-08:00");
        let render = |kind, locale: &str| {
            render_localized(&c, kind, None, Some(&parse_date_locale(locale).unwrap())).unwrap()
        };
        assert_eq!(render(DateKind::Date, "fr-FR"), "5 mars 2024");
        assert_eq!(render(DateKind::Day, "en-US"), "Tuesday");
        assert_eq!(render(DateKind::Time, "en-US-u-hc-h23"), "17:06");
        assert!(render(DateKind::Time, "en-US-u-hc-h12").contains("5:06"));
        assert!(render(DateKind::DateTime, "en-US").contains("Mar 5, 2024"));
        assert!(render(DateKind::Date, "th-TH-u-ca-buddhist").contains("2567"));
        for bad in [
            "",
            "en_US",
            "zz",
            "zz-US",
            "en-u-ca-nonsense",
            "en-u-hc-h24",
        ] {
            assert!(parse_date_locale(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn localized_offsets_validate_zone_and_work_without_one() {
        let offset = Offset::parse("+1h").unwrap();
        for instant in ["2024-03-10T01:30:00-08:00", "2024-11-03T00:30:00-07:00"] {
            assert!(
                render_localized(&clock(instant), DateKind::Time, Some(&offset), None).is_err()
            );
        }
        let instant = DateTime::parse_from_rfc3339("2024-01-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let local = NaiveDate::from_ymd_opt(2023, 12, 31)
            .unwrap()
            .and_hms_opt(23, 30, 0)
            .unwrap();
        let c = SnippetClock::from_capture(instant, local, None, "en-US").unwrap();
        assert_eq!(
            render_localized(&c, DateKind::Date, Some(&offset), Some(&c.locale)).unwrap(),
            "Jan 1, 2024"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn native_defaults_preserve_unresolved_wall_time() {
        let instant = DateTime::parse_from_rfc3339("2024-01-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let local = NaiveDate::from_ymd_opt(2023, 12, 31)
            .unwrap()
            .and_hms_opt(23, 30, 0)
            .unwrap();
        let c = SnippetClock::from_capture(instant, local, None, "en-US").unwrap();
        let offset = Offset::parse("+1h").unwrap();
        for kind in [
            DateKind::Date,
            DateKind::Time,
            DateKind::Day,
            DateKind::DateTime,
        ] {
            assert_eq!(
                render_localized(&c, kind, Some(&offset), None).unwrap(),
                date_defaults_macos::render(
                    kind,
                    local.and_utc() + chrono::Duration::hours(1),
                    Some(chrono_tz::UTC)
                )
                .unwrap()
            );
        }
    }

    #[test]
    fn system_locale_and_zone_normalization() {
        assert_eq!(normalize_locale(None), "en-US");
        assert_eq!(normalize_locale(Some("C")), "en-US");
        assert_eq!(normalize_locale(Some("POSIX")), "en-US");
        assert_eq!(normalize_locale(Some("fr_FR")), "fr-FR");
        #[cfg(unix)]
        {
            assert_eq!(
                zone_override(":America/Los_Angeles"),
                Some(chrono_tz::America::Los_Angeles)
            );
            assert!(zone_override("PST8PDT,M3.2.0,M11.1.0").is_none());
            assert!(zone_override("").is_none());
        }
    }
    #[test]
    fn unresolved_zone_keeps_plain_time_and_rejects_custom_format() {
        let instant = DateTime::parse_from_rfc3339("2024-01-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let local = NaiveDate::from_ymd_opt(2023, 12, 31)
            .unwrap()
            .and_hms_opt(19, 0, 0)
            .unwrap();
        let clock = SnippetClock::from_capture(instant, local, None, "en-US").unwrap();
        assert_eq!(clock.date(), "2023-12-31");
        assert_eq!(clock.time(), "19:00:00");
        assert_eq!(
            Offset::parse("+1h")
                .unwrap()
                .apply(clock.date(), clock.time(), false)
                .unwrap(),
            "20:00:00"
        );
        assert!(DateFormat::parse("yyyy")
            .unwrap()
            .render(&clock, None)
            .unwrap_err()
            .to_string()
            .contains("IANA"));
    }
    #[cfg(unix)]
    #[test]
    fn posix_time_zones_work_in_fresh_processes() {
        const FLAG: &str = "XCAST_CLOCK_TZ_TEST";
        if let Ok(zone) = std::env::var(FLAG) {
            let clock = SnippetClock::capture().unwrap();
            assert!(!clock.date().is_empty());
            if zone == "PST8PDT,M3.2.0,M11.1.0" {
                let instant = DateTime::parse_from_rfc3339("2024-01-15T12:00:00Z")
                    .unwrap()
                    .with_timezone(&Utc);
                assert_eq!(
                    instant
                        .with_timezone(&chrono::Local)
                        .format("%H:%M")
                        .to_string(),
                    "04:00"
                );
            }
            return;
        }
        for zone in ["UTC0", "", ":/etc/localtime", "PST8PDT,M3.2.0,M11.1.0"] {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "date_formats::tests::posix_time_zones_work_in_fresh_processes",
                ])
                .env("TZ", zone)
                .env(FLAG, zone)
                .env("LC_ALL", "C.UTF-8")
                .status()
                .unwrap();
            assert!(status.success(), "TZ={zone:?}");
        }
    }
    #[test]
    fn documented_formats_and_repeated_widths() {
        let c = clock("2024-03-05T17:06:07.123-08:00");
        for (p, expected) in [
            ("yyyy-MM-dd", "2024-03-05"),
            ("EEEE, MMM d, yyyy", "Tuesday, Mar 5, 2024"),
            ("MM/dd/yyyy", "03/05/2024"),
            ("MM-dd-yyyy HH:mm", "03-05-2024 17:06"),
            ("MMM d, h:mm a", "Mar 5, 5:06 PM"),
            ("MMMM yyyy", "March 2024"),
            ("E, d MMM yyyy HH:mm:ss Z", "Tue, 5 Mar 2024 17:06:07 -0800"),
            ("yyyy-MM-dd'T'HH:mm:ssZ", "2024-03-05T17:06:07-0800"),
            ("dd.MM.yy", "05.03.24"),
            ("HH:mm:ss.SSS", "17:06:07.123"),
            ("MMM MMMM EEE EEEE", "Mar March Tue Tuesday"),
            ("Q QQ F SSS", "1 01 1 123"),
            ("'été' '' yyyy", "été ' 2024"),
        ] {
            assert_eq!(format(p, &c), expected, "{p}");
        }
    }
    #[test]
    fn localized_digits_and_long_field_widths() {
        let c = SnippetClock::from_rfc3339(
            "2024-03-05T17:06:07.123-08:00",
            "America/Los_Angeles",
            "ar-u-nu-arab",
        )
        .unwrap();
        assert_eq!(format("Q QQ SSS", &c), "١ ٠١ ١٢٣");
        let c = clock("2024-03-05T17:06:07.123-08:00");
        assert_eq!(
            format("EEEEEE ZZZZZ XXXXX xxxxx", &c),
            "Tu -08:00 -08:00 -08:00"
        );
    }
    #[test]
    fn textual_quarters_follow_local_month_and_calendar_offset() {
        for (instant, quarter, ordinal) in [
            ("2024-03-31T23:30:00-07:00", 1, "1st"),
            ("2024-04-01T00:30:00-07:00", 2, "2nd"),
            ("2024-07-01T00:30:00-07:00", 3, "3rd"),
            ("2024-10-01T00:30:00-07:00", 4, "4th"),
        ] {
            let c = clock(instant);
            assert_eq!(
                format("Q QQ QQQ QQQQ qqq qqqq", &c),
                format!("{quarter} {quarter:02} Q{quarter} {ordinal} quarter Q{quarter} {ordinal} quarter")
            );
        }
        let c = clock("2024-12-31T23:30:00-08:00");
        assert_eq!(
            DateFormat::parse("QQQ QQQQ yyyy-MM-dd")
                .unwrap()
                .render(&c, Some(&Offset::parse("+1d").unwrap()))
                .unwrap(),
            "Q1 1st quarter 2025-01-01"
        );
        assert_eq!(
            format("'QQQQ' QQQQ MMMM EEEE", &c),
            "QQQQ 4th quarter December Tuesday"
        );
    }
    #[test]
    fn zones_offsets_and_validation() {
        let winter = clock("2024-03-05T17:06:07-08:00");
        let summer = clock("2024-07-05T17:06:07-07:00");
        assert_eq!(format("z Z", &winter), "PST -0800");
        assert_eq!(format("z Z", &summer), "PDT -0700");
        let o = Offset::parse("+4M").unwrap();
        assert_eq!(
            DateFormat::parse("z Z")
                .unwrap()
                .render(&winter, Some(&o))
                .unwrap(),
            "PDT -0700"
        );
        let before_gap = clock("2024-03-10T01:30:00-08:00");
        assert!(DateFormat::parse("HH:mm")
            .unwrap()
            .render(&before_gap, Some(&Offset::parse("+1h").unwrap()))
            .is_err());
        let before_fold = clock("2024-11-03T00:30:00-07:00");
        assert!(DateFormat::parse("HH:mm")
            .unwrap()
            .render(&before_fold, Some(&Offset::parse("+1h").unwrap()))
            .is_err());
        for bad in ["QQQQQ", "qqqqq", "w", "e", "'unclosed", &"a".repeat(1025)] {
            assert!(DateFormat::parse(bad).is_err(), "{bad}");
        }
        assert!(SnippetClock::from_rfc3339("bad", "UTC", "en-US").is_err());
        assert!(
            SnippetClock::from_rfc3339("2024-01-01T00:00:00Z", "No/Such_Zone", "en-US").is_err()
        );
        assert!(
            SnippetClock::from_rfc3339("2024-01-01T00:00:00Z", "UTC", "invalid_locale!").is_err()
        );
        assert_eq!(
            format(
                "yyyy-MM-dd HH:mm:ss",
                &SnippetClock::from_local_strings("2024-01-02", "03:04:05").unwrap()
            ),
            "2024-01-02 03:04:05"
        );
    }
}
