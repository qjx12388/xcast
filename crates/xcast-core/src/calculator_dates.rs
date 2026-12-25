use chrono::{DateTime, Datelike, Days, Duration, Months, NaiveDate, NaiveTime, TimeZone, Timelike, Utc, Weekday};
use chrono_tz::Tz;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration as StdDuration, Instant};

const LOCAL_TZ_CACHE_TTL: StdDuration = StdDuration::from_secs(30);

fn fetch_system_local_tz() -> Tz {
    iana_time_zone::get_timezone()
        .ok()
        .and_then(|name| resolve_tz(&name))
        .unwrap_or(Tz::UTC)
}

fn cached_local_tz() -> Tz {
    static LOCAL_TZ: OnceLock<Mutex<(Instant, Tz)>> = OnceLock::new();
    let lock = LOCAL_TZ.get_or_init(|| Mutex::new((Instant::now(), fetch_system_local_tz())));
    match lock.lock() {
        Ok(mut guard) => {
            if guard.0.elapsed() >= LOCAL_TZ_CACHE_TTL {
                *guard = (Instant::now(), fetch_system_local_tz());
            }
            guard.1
        }
        Err(_) => fetch_system_local_tz(),
    }
}

fn matches_date_lead_word(word: &str) -> bool {
    if word.len() > 10 || !word.is_ascii() {
        return false;
    }
    let mut buf = [0u8; 10];
    for (dst, &src) in buf.iter_mut().zip(word.as_bytes()) {
        *dst = src.to_ascii_lowercase();
    }
    matches!(
        &buf[..word.len()],
        b"unix"
            | b"from"
            | b"current"
            | b"now"
            | b"time"
            | b"today"
            | b"tomorrow"
            | b"yesterday"
            | b"noon"
            | b"midnight"
            | b"day"
            | b"days"
            | b"weekday"
            | b"what"
            | b"week"
            | b"weeks"
            | b"iso"
            | b"is"
            | b"quarter"
            | b"start"
            | b"beginning"
            | b"first"
            | b"end"
            | b"last"
            | b"previous"
            | b"next"
            | b"in"
            | b"hour"
            | b"hours"
            | b"minute"
            | b"minutes"
            | b"min"
            | b"mins"
            | b"second"
            | b"seconds"
            | b"sec"
            | b"secs"
            | b"countdown"
            | b"business"
            | b"workday"
            | b"workdays"
    )
}

fn normalize_cjk_date_units(raw: &str) -> String {
    let mut s = raw.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    for (dup, single) in [
        ("年年", "年"),
        ("月月", "月"),
        ("日日", "日"),
        ("天天", "天"),
        ("周周", "周"),
        ("个个", "个"),
    ] {
        for _ in 0..4 {
            if !s.contains(dup) {
                break;
            }
            s = s.replace(dup, single);
        }
    }
    s
}

fn eval_chinese_relative_date(
    raw: &str,
    now_local: DateTime<Tz>,
    today: NaiveDate,
) -> Option<String> {
    if !raw.contains(['年', '月', '日', '天', '周']) {
        return None;
    }
    let compact = normalize_cjk_date_units(raw);
    if let Some((y_str, rest)) = compact.split_once('年') {
        if let Some((m_str, rest)) = rest.split_once('月') {
            if let Some(d_str) = rest.strip_suffix('日').or_else(|| rest.strip_suffix('号')) {
                if !y_str.is_empty()
                    && !m_str.is_empty()
                    && !d_str.is_empty()
                    && y_str.bytes().all(|b| b.is_ascii_digit())
                    && m_str.bytes().all(|b| b.is_ascii_digit())
                    && d_str.bytes().all(|b| b.is_ascii_digit())
                {
                    let year: i32 = y_str.parse().ok()?;
                    let month: u32 = m_str.parse().ok()?;
                    let day: u32 = d_str.parse().ok()?;
                    let date = NaiveDate::from_ymd_opt(year, month, day)?;
                    return Some(format_date(date));
                }
            }
        }
    }
    let (body, sign) = if let Some(b) = compact
        .strip_suffix("以后")
        .or_else(|| compact.strip_suffix("之后"))
        .or_else(|| compact.strip_suffix('后'))
    {
        (b, 1i64)
    } else {
        let b = compact
            .strip_suffix("以前")
            .or_else(|| compact.strip_suffix("之前"))
            .or_else(|| compact.strip_suffix('前'))?;
        (b, -1i64)
    };
    let digit_len = body.bytes().take_while(u8::is_ascii_digit).count();
    if digit_len == 0 || digit_len == body.len() {
        return None;
    }
    let amount: i64 = body[..digit_len].parse().ok()?;
    let unit_str = body[digit_len..].strip_prefix('个').unwrap_or(&body[digit_len..]);
    let unit = match unit_str {
        "年" => DateUnit::Year,
        "月" => DateUnit::Month,
        "周" | "星期" => DateUnit::Week,
        "天" | "日" => DateUnit::Day,
        _ => return None,
    };
    apply_unit_delta(None, now_local, today, amount * sign, unit)
}

pub(crate) fn could_be_date_expression(trimmed: &str) -> bool {
    if trimmed.is_empty() || trimmed.len() > 256 {
        return false;
    }
    if trimmed.contains(['年', '月', '日', '天', '周']) {
        return true;
    }
    let Some(first_ws) = trimmed.find(char::is_whitespace) else {
        return trimmed.eq_ignore_ascii_case("epoch") || trimmed.eq_ignore_ascii_case("quarter");
    };
    if trimmed
        .bytes()
        .any(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-'))
    {
        return true;
    }
    matches_date_lead_word(&trimmed[..first_ws])
}

pub(crate) fn calculate(expression: &str) -> Option<String> {
    let trimmed = expression.trim();
    if !could_be_date_expression(trimmed) {
        return None;
    }
    let local_tz = cached_local_tz();
    let now_local = Utc::now().with_timezone(&local_tz);
    calculate_at(trimmed, now_local, local_tz)
}

pub(crate) fn calculate_at(
    expression: &str,
    now_local: DateTime<Tz>,
    local_tz: Tz,
) -> Option<String> {
    calculate_at_with_locale(expression, now_local, local_tz, false)
}

pub(crate) fn calculate_at_with_locale(
    expression: &str,
    now_local: DateTime<Tz>,
    local_tz: Tz,
    day_first: bool,
) -> Option<String> {
    let trimmed = expression.trim();
    if !could_be_date_expression(trimmed) {
        return None;
    }
    let normalized = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = normalized.to_ascii_lowercase();
    let today = now_local.date_naive();

    if let Some(res) = eval_chinese_relative_date(&normalized, now_local, today) {
        return Some(res);
    }
    if let Some(res) = eval_unix_timestamp(&lower, now_local) {
        return Some(res);
    }
    if let Some(res) = eval_time_in_place(&lower, now_local) {
        return Some(res);
    }
    if let Some(res) = eval_time_conversion(&lower, today, local_tz, day_first) {
        return Some(res);
    }
    if let Some(res) = eval_calendar_property(&lower, today, day_first) {
        return Some(res);
    }
    if let Some(res) = eval_date_difference(&lower, now_local, local_tz, today, day_first) {
        return Some(res);
    }
    if let Some(res) = eval_relative_datetime(&lower, now_local, today, day_first) {
        return Some(res);
    }
    None
}

fn format_date(date: NaiveDate) -> String {
    format!(
        "{}, {} {}, {}",
        date.format("%a"),
        date.format("%b"),
        date.day(),
        date.year()
    )
}

fn format_datetime(dt: DateTime<Tz>) -> String {
    format!(
        "{:02}:{:02} {} ({})",
        dt.hour(),
        dt.minute(),
        dt.format("%Z"),
        format_date(dt.date_naive())
    )
}

fn eval_unix_timestamp(lower: &str, now_local: DateTime<Tz>) -> Option<String> {
    if matches!(
        lower,
        "unix timestamp" | "current unix timestamp" | "now to unix" | "epoch" | "unix time"
    ) {
        return Some(now_local.timestamp().to_string());
    }
    let raw = lower
        .strip_prefix("from unix ")
        .or_else(|| lower.strip_prefix("unix "))
        .or_else(|| lower.strip_suffix(" to date"))
        .or_else(|| lower.strip_suffix(" as date"))?
        .trim();
    if raw.is_empty()
        || !raw
            .strip_prefix('-')
            .unwrap_or(raw)
            .chars()
            .all(|c| c.is_ascii_digit())
    {
        return None;
    }
    // Require explicit magnitude >= 100000 for bare `<num> to date` so tiny numbers aren't hijacked,
    // while `unix <n>` / `from unix <n>` accept any valid integer including 0.
    let value: i64 = raw.parse().ok()?;
    let explicit_unix = lower.starts_with("unix ") || lower.starts_with("from unix ");
    if !explicit_unix && value.abs() < 100_000 {
        return None;
    }
    let dt = if value.abs() >= 1_000_000_000_000 {
        DateTime::<Utc>::from_timestamp_millis(value)?
    } else {
        DateTime::<Utc>::from_timestamp(value, 0)?
    };
    Some(dt.format("%Y-%m-%d %H:%M:%S UTC").to_string())
}

fn eval_time_in_place(lower: &str, now_local: DateTime<Tz>) -> Option<String> {
    for prefix in ["current time in ", "time in ", "now in ", "now to "] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let tz = resolve_tz(rest)?;
            return Some(format_datetime(now_local.with_timezone(&tz)));
        }
    }
    None
}

fn eval_time_conversion(
    lower: &str,
    today: NaiveDate,
    local_tz: Tz,
    day_first: bool,
) -> Option<String> {
    let (lhs_raw, rhs_raw) = lower
        .rsplit_once(" to ")
        .or_else(|| lower.rsplit_once(" in "))?;
    let dst_tz = resolve_tz(rhs_raw)?;
    let lhs = lhs_raw.trim();

    let mut tokens: Vec<&str> = lhs.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }

    let date = if let Some(d) =
        parse_iso_date(tokens[0]).or_else(|| parse_numeric_date(tokens[0], day_first))
    {
        tokens.remove(0);
        d
    } else if tokens.first().is_some_and(|t| *t == "today") {
        tokens.remove(0);
        today
    } else if tokens.first().is_some_and(|t| *t == "tomorrow") {
        tokens.remove(0);
        today.checked_add_days(Days::new(1))?
    } else if tokens.first().is_some_and(|t| *t == "yesterday") {
        tokens.remove(0);
        today.checked_sub_days(Days::new(1))?
    } else {
        today
    };

    if tokens.is_empty() {
        return None;
    }

    // Parse leading time: either single token (`3pm`, `14:30`, `noon`) or two tokens (`3 pm`, `3:30 pm`).
    let (time, rest_idx) = if let Some(t) = parse_time_token(tokens[0], false) {
        (t, 1)
    } else if tokens.len() >= 2 && matches!(tokens[1], "am" | "pm") {
        let combined = format!("{}{}", tokens[0], tokens[1]);
        let t = parse_time_token(&combined, false)?;
        (t, 2)
    } else {
        return None;
    };

    let mut rest = &tokens[rest_idx..];
    if rest.first().is_some_and(|t| *t == "from") {
        rest = &rest[1..];
        if rest.is_empty() {
            return None;
        }
    }
    let src_tz = if rest.is_empty() {
        // Require meridiem or colon when source timezone is omitted so `5 in tokyo` never triggers.
        if !tokens[0].contains(':')
            && !tokens[0].ends_with("am")
            && !tokens[0].ends_with("pm")
            && !matches!(tokens[0], "noon" | "midnight")
            && !(tokens.len() >= 2 && matches!(tokens[1], "am" | "pm"))
        {
            return None;
        }
        local_tz
    } else {
        resolve_tz(&rest.join(" "))?
    };

    let naive = date.and_time(time);
    let src_dt = src_tz.from_local_datetime(&naive).earliest()?;
    Some(format_datetime(src_dt.with_timezone(&dst_tz)))
}

fn eval_calendar_property(lower: &str, today: NaiveDate, day_first: bool) -> Option<String> {
    if let Some(rest) = lower
        .strip_prefix("day of week ")
        .or_else(|| lower.strip_prefix("weekday of "))
        .or_else(|| lower.strip_prefix("what day is "))
        .or_else(|| lower.strip_prefix("what day of the week is "))
    {
        let target = rest.trim().trim_end_matches('?').trim();
        let date = parse_date_expr_with_locale(target, today, day_first)?;
        return Some(format!(
            "{} ({})",
            weekday_full(date.weekday()),
            format_date(date)
        ));
    }

    if lower == "week number" || lower == "iso week" || lower == "current week number" {
        let iso = today.iso_week();
        return Some(format!("Week {} ({})", iso.week(), iso.year()));
    }
    if let Some(rest) = lower
        .strip_prefix("week number ")
        .or_else(|| lower.strip_prefix("iso week "))
    {
        let target = rest.trim().strip_prefix("of ").unwrap_or(rest).trim();
        let target = target.strip_prefix("for ").unwrap_or(target).trim();
        let date = parse_date_expr_with_locale(target, today, day_first)?;
        let iso = date.iso_week();
        return Some(format!("Week {} ({})", iso.week(), iso.year()));
    }

    if let Some(rest) = lower.strip_prefix("days in ") {
        let mut parts = rest.split_whitespace();
        let month = parse_month_name(parts.next()?)?;
        let year = match parts.next() {
            Some(y) => {
                let y = y.parse::<i32>().ok()?;
                if parts.next().is_some() {
                    return None;
                }
                y
            }
            None => today.year(),
        };
        let days = days_in_month(year, month)?;
        return Some(format!("{days} days"));
    }

    if let Some(rest) = lower
        .strip_prefix("is ")
        .and_then(|s| s.strip_suffix(" a leap year").or_else(|| s.strip_suffix(" leap year")))
    {
        let year: i32 = rest.trim().trim_end_matches('?').trim().parse().ok()?;
        let leap = is_leap_year(year);
        return Some(if leap {
            format!("Yes ({year} has 366 days)")
        } else {
            format!("No ({year} has 365 days)")
        });
    }

    if lower == "day of year"
        || lower == "day of the year"
        || lower == "current day of year"
        || lower == "current day of the year"
    {
        return Some(format!("Day {} ({})", today.ordinal(), format_date(today)));
    }
    if let Some(rest) = lower
        .strip_prefix("day of year ")
        .or_else(|| lower.strip_prefix("day of the year "))
    {
        let target = rest.trim().strip_prefix("of ").unwrap_or(rest).trim();
        let target = target.strip_prefix("for ").unwrap_or(target).trim();
        let target = target.trim_end_matches('?').trim();
        let date = parse_date_expr_with_locale(target, today, day_first)?;
        return Some(format!("Day {} ({})", date.ordinal(), format_date(date)));
    }

    if lower == "quarter" || lower == "current quarter" {
        return Some(format!("Q{} {}", (today.month0() / 3) + 1, today.year()));
    }
    if let Some(rest) = lower.strip_prefix("quarter ") {
        let target = rest.trim().strip_prefix("of ").unwrap_or(rest).trim();
        let target = target.strip_prefix("for ").unwrap_or(target).trim();
        let target = target.trim_end_matches('?').trim();
        let date = parse_date_expr_with_locale(target, today, day_first)?;
        return Some(format!("Q{} {}", (date.month0() / 3) + 1, date.year()));
    }

    if let Some(date) = parse_date_anchor(lower, today) {
        return Some(format_date(date));
    }

    None
}

#[derive(Clone, Copy)]
enum CountdownKind {
    Hours,
    Minutes,
    Seconds,
    Human,
}

fn eval_date_difference(
    lower: &str,
    now_local: DateTime<Tz>,
    local_tz: Tz,
    today: NaiveDate,
    day_first: bool,
) -> Option<String> {
    if let Some((left, right)) = lower.split_once(" - ") {
        if let (Some(d1), Some(d2)) = (
            parse_date_expr_with_locale(left.trim(), today, day_first),
            parse_date_expr_with_locale(right.trim(), today, day_first),
        ) {
            return Some(format_day_count((d1 - d2).num_days()));
        }
    }

    // Exact DST-aware elapsed countdowns (`hours/minutes/seconds/time/countdown until|since|between`).
    for (prefix, kind) in [
        ("hours ", CountdownKind::Hours),
        ("hour ", CountdownKind::Hours),
        ("minutes ", CountdownKind::Minutes),
        ("minute ", CountdownKind::Minutes),
        ("mins ", CountdownKind::Minutes),
        ("min ", CountdownKind::Minutes),
        ("seconds ", CountdownKind::Seconds),
        ("second ", CountdownKind::Seconds),
        ("secs ", CountdownKind::Seconds),
        ("sec ", CountdownKind::Seconds),
        ("time ", CountdownKind::Human),
        ("countdown ", CountdownKind::Human),
    ] {
        let Some(rest) = lower.strip_prefix(prefix) else {
            continue;
        };
        if let Some(target_raw) = rest
            .strip_prefix("until ")
            .or_else(|| rest.strip_prefix("till "))
            .or_else(|| rest.strip_prefix("to "))
        {
            let target = parse_datetime_expr(target_raw.trim(), now_local, local_tz, day_first)?;
            let secs = target.signed_duration_since(now_local).num_seconds();
            return Some(format_elapsed_countdown(secs, kind));
        }
        if let Some(past_raw) = rest.strip_prefix("since ") {
            let past = parse_datetime_expr(past_raw.trim(), now_local, local_tz, day_first)?;
            let secs = now_local.signed_duration_since(past).num_seconds();
            return Some(format_elapsed_countdown(secs, kind));
        }
        if let Some(between_raw) = rest.strip_prefix("between ") {
            let (a_raw, b_raw) = between_raw.split_once(" and ")?;
            let dt1 = parse_datetime_expr(a_raw.trim(), now_local, local_tz, day_first)?;
            let dt2 = parse_datetime_expr(b_raw.trim(), now_local, local_tz, day_first)?;
            let secs = dt2.signed_duration_since(dt1).num_seconds();
            return Some(format_elapsed_countdown(secs, kind));
        }
    }

    for (unit_prefix, is_weeks, is_workdays) in [
        ("business days ", false, true),
        ("business day ", false, true),
        ("workdays ", false, true),
        ("workday ", false, true),
        ("weeks ", true, false),
        ("week ", true, false),
        ("days ", false, false),
        ("day ", false, false),
    ] {
        let Some(rest) = lower.strip_prefix(unit_prefix) else {
            continue;
        };
        if let Some(target_raw) = rest
            .strip_prefix("until ")
            .or_else(|| rest.strip_prefix("till "))
            .or_else(|| rest.strip_prefix("to "))
        {
            let target = parse_date_expr_with_locale(target_raw.trim(), today, day_first)?;
            return format_diff_unit(today, target, is_weeks, is_workdays);
        }
        if let Some(past_raw) = rest.strip_prefix("since ") {
            let past = parse_date_expr_with_locale(past_raw.trim(), today, day_first)?;
            return format_diff_unit(past, today, is_weeks, is_workdays);
        }
        if let Some(between_raw) = rest.strip_prefix("between ") {
            let (a_raw, b_raw) = between_raw.split_once(" and ")?;
            let d1 = parse_date_expr_with_locale(a_raw.trim(), today, day_first)?;
            let d2 = parse_date_expr_with_locale(b_raw.trim(), today, day_first)?;
            return format_diff_unit(d1, d2, is_weeks, is_workdays);
        }
    }
    None
}

fn format_trimmed_decimal(val: f64) -> String {
    let s = format!("{val:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn format_elapsed_countdown(total_secs: i64, kind: CountdownKind) -> String {
    match kind {
        CountdownKind::Seconds => {
            if total_secs.abs() == 1 {
                format!("{total_secs} second")
            } else {
                format!("{total_secs} seconds")
            }
        }
        CountdownKind::Minutes => {
            if total_secs % 60 == 0 {
                let mins = total_secs / 60;
                if mins.abs() == 1 {
                    format!("{mins} minute")
                } else {
                    format!("{mins} minutes")
                }
            } else {
                let mins = (total_secs as f64) / 60.0;
                format!("{} minutes", format_trimmed_decimal(mins))
            }
        }
        CountdownKind::Hours => {
            if total_secs % 3600 == 0 {
                let hrs = total_secs / 3600;
                if hrs.abs() == 1 {
                    format!("{hrs} hour")
                } else {
                    format!("{hrs} hours")
                }
            } else {
                let hrs = (total_secs as f64) / 3600.0;
                format!("{} hours", format_trimmed_decimal(hrs))
            }
        }
        CountdownKind::Human => {
            if total_secs == 0 {
                return "0 seconds".to_owned();
            }
            let sign = if total_secs < 0 { "-" } else { "" };
            let abs = total_secs.unsigned_abs();
            let days = abs / 86_400;
            let hours = (abs % 86_400) / 3600;
            let mins = (abs % 3600) / 60;
            let secs = abs % 60;
            let mut parts = Vec::new();
            if days > 0 {
                parts.push(if days == 1 { "1 day".into() } else { format!("{days} days") });
            }
            if hours > 0 {
                parts.push(if hours == 1 { "1 hour".into() } else { format!("{hours} hours") });
            }
            if mins > 0 {
                parts.push(if mins == 1 { "1 minute".into() } else { format!("{mins} minutes") });
            }
            if secs > 0 {
                parts.push(if secs == 1 { "1 second".into() } else { format!("{secs} seconds") });
            }
            format!("{sign}{}", parts.join(" "))
        }
    }
}

fn parse_datetime_expr(
    raw: &str,
    now_local: DateTime<Tz>,
    local_tz: Tz,
    day_first: bool,
) -> Option<DateTime<Tz>> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if s == "now" {
        return Some(now_local);
    }
    let today = now_local.date_naive();

    // Pure date expression -> local midnight at start of that date.
    if let Some(date) = parse_date_expr_with_locale(s, today, day_first) {
        let naive = date.and_hms_opt(0, 0, 0)?;
        return local_tz.from_local_datetime(&naive).earliest();
    }

    let tokens: Vec<&str> = s.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }

    // Check `<date_prefix> <time> [tz]` for 1-, 2-, or 3-token dates.
    for split_at in (1..=3.min(tokens.len().saturating_sub(1))).rev() {
        let date_str = tokens[..split_at].join(" ");
        let Some(date) = parse_date_expr_with_locale(&date_str, today, day_first) else {
            continue;
        };
        let tail = &tokens[split_at..];
        let (time, used) = if let Some(t) = parse_time_token(tail[0], false) {
            (t, 1)
        } else if tail.len() >= 2 && matches!(tail[1], "am" | "pm") {
            let combined = format!("{}{}", tail[0], tail[1]);
            let Some(t) = parse_time_token(&combined, false) else {
                continue;
            };
            (t, 2)
        } else {
            continue;
        };
        let tz = if tail.len() == used {
            local_tz
        } else {
            resolve_tz(&tail[used..].join(" "))?
        };
        let naive = date.and_time(time);
        return tz.from_local_datetime(&naive).earliest();
    }

    // Standalone time `[today|next midnight] <time> [tz]`, e.g., `5pm`, `midnight`, `14:30 UTC`.
    let (time, used) = if let Some(t) = parse_time_token(tokens[0], false) {
        (t, 1)
    } else if tokens.len() >= 2 && matches!(tokens[1], "am" | "pm") {
        let combined = format!("{}{}", tokens[0], tokens[1]);
        (parse_time_token(&combined, false)?, 2)
    } else {
        return None;
    };
    let tz = if tokens.len() == used {
        local_tz
    } else {
        resolve_tz(&tokens[used..].join(" "))?
    };
    let tz_now = now_local.with_timezone(&tz);
    let mut date = tz_now.date_naive();
    if tokens[0] == "midnight" && tz_now.time() > NaiveTime::from_hms_opt(0, 0, 0)? {
        date = date.checked_add_days(Days::new(1))?;
    }
    let naive = date.and_time(time);
    tz.from_local_datetime(&naive).earliest()
}

fn format_diff_unit(
    start: NaiveDate,
    end: NaiveDate,
    is_weeks: bool,
    is_workdays: bool,
) -> Option<String> {
    if is_workdays {
        let count = count_workdays(start, end)?;
        return Some(if count.abs() == 1 {
            format!("{count} workday")
        } else {
            format!("{count} workdays")
        });
    }
    let days = (end - start).num_days();
    if is_weeks {
        let whole = days / 7;
        let rem = days.abs() % 7;
        if rem == 0 {
            return Some(if whole.abs() == 1 {
                format!("{whole} week")
            } else {
                format!("{whole} weeks")
            });
        }
        let exact = (days as f64) / 7.0;
        return Some(format!("{:.2} weeks ({days} days)", exact));
    }
    Some(format_day_count(days))
}

fn format_day_count(days: i64) -> String {
    if days.abs() == 1 {
        format!("{days} day")
    } else {
        format!("{days} days")
    }
}

fn eval_relative_datetime(
    lower: &str,
    now_local: DateTime<Tz>,
    today: NaiveDate,
    day_first: bool,
) -> Option<String> {
    // Pattern: `next <weekday>` or `(last|previous) <weekday>`
    if let Some(rest) = lower.strip_prefix("next ") {
        if let Some(wd) = parse_weekday(rest.trim()) {
            let diff = ((wd.num_days_from_monday() as i64 - today.weekday().num_days_from_monday() as i64)
                + 7)
                % 7;
            let step = if diff == 0 { 7 } else { diff };
            return Some(format_date(today.checked_add_days(Days::new(step as u64))?));
        }
    }
    if let Some(rest) = lower
        .strip_prefix("last ")
        .or_else(|| lower.strip_prefix("previous "))
    {
        if let Some(wd) = parse_weekday(rest.trim()) {
            let diff = ((today.weekday().num_days_from_monday() as i64 - wd.num_days_from_monday() as i64)
                + 7)
                % 7;
            let step = if diff == 0 { 7 } else { diff };
            return Some(format_date(today.checked_sub_days(Days::new(step as u64))?));
        }
    }

    // Pattern: `in <compound time>` like `in 2 hours 30 minutes` or `in 5 days`
    if let Some(rest) = lower.strip_prefix("in ") {
        if let Some(res) = eval_in_duration(rest.trim(), now_local, today) {
            return Some(res);
        }
    }

    // Pattern: `<N> <unit> (ago|from now|from <base>|after <base>|before <base>)`
    for marker in [" ago", " from now"] {
        if let Some(before) = lower.strip_suffix(marker) {
            let sign = if marker == " ago" { -1 } else { 1 };
            let (amount, unit) = parse_amount_and_unit(before.trim())?;
            return apply_unit_delta(None, now_local, today, amount * sign, unit);
        }
    }
    for (prep, sign) in [(" from ", 1i64), (" after ", 1i64), (" before ", -1i64)] {
        if let Some((lhs, rhs)) = lower.split_once(prep) {
            if let Ok((amount, unit)) = parse_amount_and_unit(lhs.trim()).ok_or(()) {
                let base_is_now = rhs.trim() == "now";
                let base_date = if base_is_now {
                    None
                } else {
                    Some(parse_date_expr_with_locale(rhs.trim(), today, day_first)?)
                };
                return apply_unit_delta(base_date, now_local, today, amount * sign, unit);
            }
        }
    }

    // Pattern: `<base> (+|-) <N> <unit>`
    if let Some((lhs, rhs)) = lower.split_once(" + ").or_else(|| lower.split_once(" - ")) {
        let sign = if lower.contains(" + ") { 1i64 } else { -1i64 };
        let lhs_trim = lhs.trim();
        let (base_date, is_now) = if lhs_trim == "now" {
            (None, true)
        } else {
            (Some(parse_date_expr_with_locale(lhs_trim, today, day_first)?), false)
        };
        let (amount, unit) = parse_amount_and_unit(rhs.trim())?;
        return apply_unit_delta(
            if is_now { None } else { base_date },
            now_local,
            today,
            amount * sign,
            unit,
        );
    }

    None
}

#[derive(Clone, Copy)]
enum DateUnit {
    Second,
    Minute,
    Hour,
    Day,
    Week,
    Month,
    Year,
    Workday,
}

fn parse_unit(raw: &str) -> Option<DateUnit> {
    match raw.trim() {
        "s" | "sec" | "secs" | "second" | "seconds" => Some(DateUnit::Second),
        "m" | "min" | "mins" | "minute" | "minutes" => Some(DateUnit::Minute),
        "h" | "hr" | "hrs" | "hour" | "hours" => Some(DateUnit::Hour),
        "d" | "day" | "days" => Some(DateUnit::Day),
        "w" | "wk" | "wks" | "week" | "weeks" => Some(DateUnit::Week),
        "mo" | "mos" | "month" | "months" => Some(DateUnit::Month),
        "y" | "yr" | "yrs" | "year" | "years" => Some(DateUnit::Year),
        "workday" | "workdays" | "business day" | "business days" | "bd" => Some(DateUnit::Workday),
        _ => None,
    }
}

fn parse_amount_and_unit(raw: &str) -> Option<(i64, DateUnit)> {
    let mut parts = raw.split_whitespace();
    let n: i64 = parts.next()?.parse().ok()?;
    let unit_str = parts.collect::<Vec<_>>().join(" ");
    let unit = parse_unit(&unit_str)?;
    Some((n, unit))
}

fn eval_in_duration(rest: &str, now_local: DateTime<Tz>, today: NaiveDate) -> Option<String> {
    if let Some((amount, unit)) = parse_amount_and_unit(rest) {
        return apply_unit_delta(None, now_local, today, amount, unit);
    }
    // Support multi-term time durations like `in 2 hours 30 minutes`.
    let tokens: Vec<&str> = rest.split_whitespace().collect();
    if tokens.len() >= 4 && tokens.len().is_multiple_of(2) {
        let mut total_secs: i64 = 0;
        let mut i = 0;
        while i < tokens.len() {
            let n: i64 = tokens[i].parse().ok()?;
            let unit = parse_unit(tokens[i + 1])?;
            let secs = match unit {
                DateUnit::Second => n,
                DateUnit::Minute => n.checked_mul(60)?,
                DateUnit::Hour => n.checked_mul(3600)?,
                DateUnit::Day => n.checked_mul(86_400)?,
                DateUnit::Week => n.checked_mul(604_800)?,
                _ => return None,
            };
            total_secs = total_secs.checked_add(secs)?;
            i += 2;
        }
        return Some(format_datetime(now_local + Duration::seconds(total_secs)));
    }
    None
}

fn apply_unit_delta(
    explicit_date: Option<NaiveDate>,
    now_local: DateTime<Tz>,
    today: NaiveDate,
    amount: i64,
    unit: DateUnit,
) -> Option<String> {
    if amount.abs() > 100_000 && matches!(unit, DateUnit::Workday | DateUnit::Month | DateUnit::Year) {
        return None;
    }
    match unit {
        DateUnit::Second | DateUnit::Minute | DateUnit::Hour => {
            if explicit_date.is_some() {
                return None;
            }
            let secs = match unit {
                DateUnit::Second => amount,
                DateUnit::Minute => amount.checked_mul(60)?,
                DateUnit::Hour => amount.checked_mul(3600)?,
                _ => unreachable!(),
            };
            Some(format_datetime(now_local + Duration::seconds(secs)))
        }
        DateUnit::Day => {
            let base = explicit_date.unwrap_or(today);
            let out = if amount >= 0 {
                base.checked_add_days(Days::new(amount as u64))?
            } else {
                base.checked_sub_days(Days::new((-amount) as u64))?
            };
            Some(format_date(out))
        }
        DateUnit::Week => {
            let base = explicit_date.unwrap_or(today);
            let days = amount.checked_mul(7)?;
            let out = if days >= 0 {
                base.checked_add_days(Days::new(days as u64))?
            } else {
                base.checked_sub_days(Days::new((-days) as u64))?
            };
            Some(format_date(out))
        }
        DateUnit::Month => {
            let base = explicit_date.unwrap_or(today);
            let out = if amount >= 0 {
                base.checked_add_months(Months::new(amount as u32))?
            } else {
                base.checked_sub_months(Months::new((-amount) as u32))?
            };
            Some(format_date(out))
        }
        DateUnit::Year => {
            let base = explicit_date.unwrap_or(today);
            let months = amount.checked_mul(12)?;
            let out = if months >= 0 {
                base.checked_add_months(Months::new(months as u32))?
            } else {
                base.checked_sub_months(Months::new((-months) as u32))?
            };
            Some(format_date(out))
        }
        DateUnit::Workday => {
            let base = explicit_date.unwrap_or(today);
            Some(format_date(add_workdays(base, amount)?))
        }
    }
}

fn is_workday(date: NaiveDate) -> bool {
    !matches!(date.weekday(), Weekday::Sat | Weekday::Sun)
}

fn add_workdays(mut date: NaiveDate, delta: i64) -> Option<NaiveDate> {
    if delta == 0 {
        return Some(date);
    }
    let step: i64 = if delta > 0 { 1 } else { -1 };
    let mut remaining = delta.abs();
    if remaining > 100_000 {
        return None;
    }
    let full_weeks = remaining / 5;
    if full_weeks > 0 {
        let cal_days = (full_weeks * 7) as u64;
        date = if step > 0 {
            date.checked_add_days(Days::new(cal_days))?
        } else {
            date.checked_sub_days(Days::new(cal_days))?
        };
        remaining %= 5;
    }
    while remaining > 0 {
        date = if step > 0 {
            date.checked_add_days(Days::new(1))?
        } else {
            date.checked_sub_days(Days::new(1))?
        };
        if is_workday(date) {
            remaining -= 1;
        }
    }
    Some(date)
}

fn count_workdays(start: NaiveDate, end: NaiveDate) -> Option<i64> {
    let total_days = (end - start).num_days();
    if total_days == 0 {
        return Some(0);
    }
    let sign = if total_days > 0 { 1 } else { -1 };
    let (lo, hi) = if total_days > 0 {
        (start, end)
    } else {
        (end, start)
    };
    let span = (hi - lo).num_days();
    let full_weeks = span / 7;
    let mut workdays = full_weeks * 5;
    let rem = span % 7;
    let mut cursor = lo.checked_add_days(Days::new((full_weeks * 7) as u64))?;
    for _ in 0..rem {
        cursor = cursor.checked_add_days(Days::new(1))?;
        if is_workday(cursor) {
            workdays += 1;
        }
    }
    Some(workdays * sign)
}

fn parse_iso_date(raw: &str) -> Option<NaiveDate> {
    let parts: Vec<&str> = raw.split('-').collect();
    if parts.len() != 3 || parts[0].len() != 4 || parts[1].len() != 2 || parts[2].len() != 2 {
        return None;
    }
    let year: i32 = parts[0].parse().ok()?;
    let month: u32 = parts[1].parse().ok()?;
    let day: u32 = parts[2].parse().ok()?;
    NaiveDate::from_ymd_opt(year, month, day)
}

/// Parses numeric `dd/mm/yyyy`, `mm/dd/yyyy`, `dd.mm.yyyy`, or `dd-mm-yyyy` dates.
/// Unambiguous dates where one component exceeds 12 always resolve automatically;
/// ambiguous slash/dash dates honor `day_first`, while dot dates default day-first.
pub(crate) fn parse_numeric_date(raw: &str, day_first: bool) -> Option<NaiveDate> {
    let s = raw.trim();
    let sep = ['/', '.', '-']
        .into_iter()
        .find(|&ch| s.matches(ch).count() == 2)?;
    let parts: Vec<&str> = s.split(sep).collect();
    if parts.len() != 3 {
        return None;
    }
    if !(1..=2).contains(&parts[0].len())
        || !(1..=2).contains(&parts[1].len())
        || parts[2].len() != 4
        || !parts
            .iter()
            .all(|p| p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let first: u32 = parts[0].parse().ok()?;
    let second: u32 = parts[1].parse().ok()?;
    let year: i32 = parts[2].parse().ok()?;
    if first == 0 || second == 0 {
        return None;
    }
    let (month, day) = if first > 12 && second <= 12 {
        (second, first)
    } else if second > 12 && first <= 12 {
        (first, second)
    } else if first <= 12 && second <= 12 {
        if day_first || sep == '.' {
            (second, first)
        } else {
            (first, second)
        }
    } else {
        return None;
    };
    NaiveDate::from_ymd_opt(year, month, day)
}

fn parse_date_expr_with_locale(raw: &str, today: NaiveDate, day_first: bool) -> Option<NaiveDate> {
    let s = raw.trim();
    match s {
        "today" | "now" => return Some(today),
        "tomorrow" => return today.checked_add_days(Days::new(1)),
        "yesterday" => return today.checked_sub_days(Days::new(1)),
        "christmas" => {
            let this_year = NaiveDate::from_ymd_opt(today.year(), 12, 25)?;
            return if today <= this_year {
                Some(this_year)
            } else {
                NaiveDate::from_ymd_opt(today.year() + 1, 12, 25)
            };
        }
        "new year" | "new years" | "new year's" => {
            return NaiveDate::from_ymd_opt(today.year() + 1, 1, 1);
        }
        _ => {}
    }
    if let Some(d) = parse_date_anchor(s, today) {
        return Some(d);
    }
    if let Some(d) = parse_iso_date(s) {
        return Some(d);
    }
    if let Some(d) = parse_numeric_date(s, day_first) {
        return Some(d);
    }
    // `<Month> <D>[, <YYYY>]` or `<D> <Month> [<YYYY>]`
    let cleaned = s.replace(',', " ");
    let parts: Vec<&str> = cleaned.split_whitespace().collect();
    if parts.len() == 2 || parts.len() == 3 {
        if let Some(month) = parse_month_name(parts[0]) {
            let day: u32 = parts[1].parse().ok()?;
            let year = match parts.get(2) {
                Some(y) if y.len() == 4 => y.parse().ok()?,
                Some(_) => return None,
                None => today.year(),
            };
            return NaiveDate::from_ymd_opt(year, month, day);
        }
        if let Some(month) = parse_month_name(parts[1]) {
            let day: u32 = parts[0].parse().ok()?;
            let year = match parts.get(2) {
                Some(y) if y.len() == 4 => y.parse().ok()?,
                Some(_) => return None,
                None => today.year(),
            };
            return NaiveDate::from_ymd_opt(year, month, day);
        }
    }
    None
}

fn parse_date_anchor(raw: &str, today: NaiveDate) -> Option<NaiveDate> {
    let (lhs, rhs) = raw.trim().split_once(" of ")?;
    let is_end = match lhs.trim() {
        "start" | "beginning" | "first day" => false,
        "end" | "last day" => true,
        _ => return None,
    };
    let scope = rhs.trim().strip_prefix("the ").unwrap_or(rhs.trim()).trim();
    let (offset, unit) = if let Some(u) = scope.strip_prefix("next ") {
        (1, u.trim())
    } else if let Some(u) = scope
        .strip_prefix("last ")
        .or_else(|| scope.strip_prefix("previous "))
    {
        (-1, u.trim())
    } else if let Some(u) = scope
        .strip_prefix("this ")
        .or_else(|| scope.strip_prefix("current "))
    {
        (0, u.trim())
    } else {
        (0, scope)
    };

    match unit {
        "month" => {
            let month_idx = today.year() * 12 + (today.month0() as i32) + offset;
            let year = month_idx.div_euclid(12);
            let month = (month_idx.rem_euclid(12) + 1) as u32;
            let day = if is_end { days_in_month(year, month)? } else { 1 };
            NaiveDate::from_ymd_opt(year, month, day)
        }
        "quarter" => {
            let q_idx = today.year() * 4 + ((today.month0() / 3) as i32) + offset;
            let year = q_idx.div_euclid(4);
            let q = q_idx.rem_euclid(4) as u32;
            let start_month = q * 3 + 1;
            let (month, day) = if is_end {
                let end_month = start_month + 2;
                (end_month, days_in_month(year, end_month)?)
            } else {
                (start_month, 1)
            };
            NaiveDate::from_ymd_opt(year, month, day)
        }
        "year" => {
            let year = today.year() + offset;
            if is_end {
                NaiveDate::from_ymd_opt(year, 12, 31)
            } else {
                NaiveDate::from_ymd_opt(year, 1, 1)
            }
        }
        _ => None,
    }
}

fn parse_time_token(token: &str, require_separator: bool) -> Option<NaiveTime> {
    match token {
        "noon" => return NaiveTime::from_hms_opt(12, 0, 0),
        "midnight" => return NaiveTime::from_hms_opt(0, 0, 0),
        _ => {}
    }
    let (core, am_pm) = if let Some(s) = token.strip_suffix("am") {
        (s, Some(false))
    } else if let Some(s) = token.strip_suffix("pm") {
        (s, Some(true))
    } else {
        if require_separator && !token.contains(':') {
            return None;
        }
        (token, None)
    };

    let (hour_raw, minute_raw) = if let Some((h, m)) = core.split_once(':') {
        (h, m)
    } else if am_pm.is_some() {
        (core, "0")
    } else {
        return None;
    };

    if hour_raw.is_empty()
        || !hour_raw.chars().all(|c| c.is_ascii_digit())
        || minute_raw.is_empty()
        || !minute_raw.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let mut hour: u32 = hour_raw.parse().ok()?;
    let minute: u32 = minute_raw.parse().ok()?;
    if minute >= 60 {
        return None;
    }
    match am_pm {
        Some(is_pm) => {
            if hour == 0 || hour > 12 {
                return None;
            }
            if is_pm && hour != 12 {
                hour += 12;
            } else if !is_pm && hour == 12 {
                hour = 0;
            }
        }
        None => {
            if hour >= 24 {
                return None;
            }
        }
    }
    NaiveTime::from_hms_opt(hour, minute, 0)
}

fn parse_month_name(raw: &str) -> Option<u32> {
    match raw {
        "jan" | "january" => Some(1),
        "feb" | "february" => Some(2),
        "mar" | "march" => Some(3),
        "apr" | "april" => Some(4),
        "may" => Some(5),
        "jun" | "june" => Some(6),
        "jul" | "july" => Some(7),
        "aug" | "august" => Some(8),
        "sep" | "sept" | "september" => Some(9),
        "oct" | "october" => Some(10),
        "nov" | "november" => Some(11),
        "dec" | "december" => Some(12),
        _ => None,
    }
}

fn parse_weekday(raw: &str) -> Option<Weekday> {
    match raw {
        "mon" | "monday" => Some(Weekday::Mon),
        "tue" | "tues" | "tuesday" => Some(Weekday::Tue),
        "wed" | "wednesday" => Some(Weekday::Wed),
        "thu" | "thur" | "thurs" | "thursday" => Some(Weekday::Thu),
        "fri" | "friday" => Some(Weekday::Fri),
        "sat" | "saturday" => Some(Weekday::Sat),
        "sun" | "sunday" => Some(Weekday::Sun),
        _ => None,
    }
}

fn weekday_full(wd: Weekday) -> &'static str {
    match wd {
        Weekday::Mon => "Monday",
        Weekday::Tue => "Tuesday",
        Weekday::Wed => "Wednesday",
        Weekday::Thu => "Thursday",
        Weekday::Fri => "Friday",
        Weekday::Sat => "Saturday",
        Weekday::Sun => "Sunday",
    }
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

fn days_in_month(year: i32, month: u32) -> Option<u32> {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => Some(31),
        4 | 6 | 9 | 11 => Some(30),
        2 => Some(if is_leap_year(year) { 29 } else { 28 }),
        _ => None,
    }
}

pub(crate) fn resolve_tz(raw: &str) -> Option<Tz> {
    let mut trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed
        .as_bytes()
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"the "))
    {
        trimmed = trimmed[4..].trim_start();
    }
    if trimmed.is_empty() {
        return None;
    }
    let mut stack_buf = [0u8; 64];
    let owned_lower;
    let lower: &str = if trimmed.is_ascii()
        && trimmed.len() <= stack_buf.len()
        && !trimmed.as_bytes().windows(2).any(|w| w[0].is_ascii_whitespace() && w[1].is_ascii_whitespace())
        && !trimmed.bytes().any(|b| b.is_ascii_whitespace() && b != b' ')
    {
        for (dst, &src) in stack_buf.iter_mut().zip(trimmed.as_bytes()) {
            *dst = src.to_ascii_lowercase();
        }
        std::str::from_utf8(&stack_buf[..trimmed.len()]).ok()?
    } else {
        owned_lower = trimmed
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        owned_lower.as_str()
    };
    let city_or_abbr = match lower {
        "utc" | "z" => Some(Tz::UTC),
        "gmt" => Some(Tz::GMT),
        "et" | "est" | "edt" | "eastern" | "eastern time" => Some(Tz::America__New_York),
        "ct" | "cst" | "cdt" | "central" | "central time" => Some(Tz::America__Chicago),
        "mt" | "mst" | "mdt" | "mountain" | "mountain time" => Some(Tz::America__Denver),
        "pt" | "pst" | "pdt" | "pacific" | "pacific time" => Some(Tz::America__Los_Angeles),
        "akst" | "akdt" | "alaska" | "anchorage" => Some(Tz::America__Anchorage),
        "hst" | "hawaii" | "honolulu" => Some(Tz::Pacific__Honolulu),
        "bst" | "uk" | "london" => Some(Tz::Europe__London),
        "cet" | "cest" | "paris" | "brussels" => Some(Tz::Europe__Paris),
        "eet" | "eest" | "athens" => Some(Tz::Europe__Athens),
        "ist" | "india" | "mumbai" | "delhi" | "new delhi" | "bengaluru" | "bangalore" => {
            Some(Tz::Asia__Kolkata)
        }
        "sgt" | "singapore" => Some(Tz::Asia__Singapore),
        "hkt" | "hong kong" => Some(Tz::Asia__Hong_Kong),
        "bjt" | "beijing" | "shanghai" | "shenzhen" | "china" => Some(Tz::Asia__Shanghai),
        "taipei" => Some(Tz::Asia__Taipei),
        "jst" | "tokyo" | "osaka" | "japan" => Some(Tz::Asia__Tokyo),
        "kst" | "seoul" | "korea" => Some(Tz::Asia__Seoul),
        "aest" | "aedt" | "sydney" | "melbourne" => Some(Tz::Australia__Sydney),
        "brisbane" => Some(Tz::Australia__Brisbane),
        "perth" => Some(Tz::Australia__Perth),
        "nzst" | "nzdt" | "auckland" | "new zealand" => Some(Tz::Pacific__Auckland),
        "new york" | "nyc" | "boston" | "miami" | "atlanta" | "philadelphia" | "washington" => {
            Some(Tz::America__New_York)
        }
        "chicago" | "austin" | "dallas" | "houston" | "mexico city" => Some(Tz::America__Chicago),
        "denver" | "phoenix" | "salt lake city" => Some(Tz::America__Denver),
        "san francisco" | "sf" | "los angeles" | "la" | "seattle" | "vancouver" | "portland" => {
            Some(Tz::America__Los_Angeles)
        }
        "toronto" => Some(Tz::America__Toronto),
        "sao paulo" | "são paulo" => Some(Tz::America__Sao_Paulo),
        "buenos aires" => Some(Tz::America__Argentina__Buenos_Aires),
        "dublin" => Some(Tz::Europe__Dublin),
        "lisbon" => Some(Tz::Europe__Lisbon),
        "madrid" => Some(Tz::Europe__Madrid),
        "amsterdam" => Some(Tz::Europe__Amsterdam),
        "zurich" => Some(Tz::Europe__Zurich),
        "berlin" | "munich" => Some(Tz::Europe__Berlin),
        "vienna" => Some(Tz::Europe__Vienna),
        "rome" | "milan" => Some(Tz::Europe__Rome),
        "stockholm" => Some(Tz::Europe__Stockholm),
        "oslo" => Some(Tz::Europe__Oslo),
        "helsinki" => Some(Tz::Europe__Helsinki),
        "warsaw" => Some(Tz::Europe__Warsaw),
        "prague" => Some(Tz::Europe__Prague),
        "istanbul" => Some(Tz::Europe__Istanbul),
        "cairo" => Some(Tz::Africa__Cairo),
        "johannesburg" => Some(Tz::Africa__Johannesburg),
        "lagos" => Some(Tz::Africa__Lagos),
        "dubai" | "abu dhabi" => Some(Tz::Asia__Dubai),
        "riyadh" => Some(Tz::Asia__Riyadh),
        "tel aviv" | "jerusalem" => Some(Tz::Asia__Jerusalem),
        "bangkok" => Some(Tz::Asia__Bangkok),
        "jakarta" => Some(Tz::Asia__Jakarta),
        "kuala lumpur" => Some(Tz::Asia__Kuala_Lumpur),
        "manila" => Some(Tz::Asia__Manila),
        _ => None,
    };
    if city_or_abbr.is_some() {
        return city_or_abbr;
    }
    if !lower.contains('/') {
        return None;
    }
    let normalized = lower.replace(' ', "_");
    chrono_tz::TZ_VARIANTS
        .iter()
        .copied()
        .find(|tz| tz.name().eq_ignore_ascii_case(&normalized))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calculator_entry;

    fn sample_now() -> DateTime<Tz> {
        // Wednesday 2026-12-02 10:00 America/Los_Angeles (PST, -08:00)
        Tz::America__Los_Angeles
            .with_ymd_and_hms(2026, 12, 2, 10, 0, 0)
            .single()
            .unwrap()
    }

    #[test]
    fn relative_dates_month_clamping_leap_years_and_workdays() {
        let now = sample_now();
        let tz = Tz::America__Los_Angeles;
        assert_eq!(
            calculate_at("today + 5 days", now, tz).as_deref(),
            Some("Mon, Dec 7, 2026")
        );
        assert_eq!(
            calculate_at("2026-01-31 + 1 month", now, tz).as_deref(),
            Some("Sat, Feb 28, 2026")
        );
        assert_eq!(
            calculate_at("2028-01-31 + 1 month", now, tz).as_deref(),
            Some("Tue, Feb 29, 2028")
        );
        // Wed Dec 2 + 3 workdays -> Thu 3, Fri 4, (skip Sat/Sun), Mon Dec 7.
        assert_eq!(
            calculate_at("today + 3 workdays", now, tz).as_deref(),
            Some("Mon, Dec 7, 2026")
        );
        assert_eq!(
            calculate_at("5 business days before 2026-12-07", now, tz).as_deref(),
            Some("Mon, Nov 30, 2026")
        );
        assert_eq!(
            calculate_at("next friday", now, tz).as_deref(),
            Some("Fri, Dec 4, 2026")
        );
        assert_eq!(
            calculate_at("last wednesday", now, tz).as_deref(),
            Some("Wed, Nov 25, 2026")
        );
        assert_eq!(
            calculate_at("in 2 hours 30 minutes", now, tz).as_deref(),
            Some("12:30 PST (Wed, Dec 2, 2026)")
        );
    }

    #[test]
    fn date_differences_and_calendar_properties() {
        let now = sample_now();
        let tz = Tz::America__Los_Angeles;
        assert_eq!(
            calculate_at("days until 2026-12-31", now, tz).as_deref(),
            Some("29 days")
        );
        assert_eq!(
            calculate_at("workdays between 2026-12-02 and 2026-12-07", now, tz).as_deref(),
            Some("3 workdays")
        );
        assert_eq!(
            calculate_at("2026-12-31 - 2026-12-02", now, tz).as_deref(),
            Some("29 days")
        );
        assert_eq!(
            calculate_at("day of week 2026-12-25", now, tz).as_deref(),
            Some("Friday (Fri, Dec 25, 2026)")
        );
        assert_eq!(
            calculate_at("days in feb 2028", now, tz).as_deref(),
            Some("29 days")
        );
        assert_eq!(
            calculate_at("is 2026 a leap year", now, tz).as_deref(),
            Some("No (2026 has 365 days)")
        );
    }

    #[test]
    fn timezone_conversions_handle_cities_iana_and_dst() {
        let now = sample_now();
        let tz = Tz::America__Los_Angeles;
        assert_eq!(
            calculate_at("3pm EST in PST", now, tz).as_deref(),
            Some("12:00 PST (Wed, Dec 2, 2026)")
        );
        assert_eq!(
            calculate_at("9am New York to London", now, tz).as_deref(),
            Some("14:00 GMT (Wed, Dec 2, 2026)")
        );
        assert_eq!(
            calculate_at("time in Asia/Tokyo", now, tz).as_deref(),
            Some("03:00 JST (Thu, Dec 3, 2026)")
        );
        // DST transition boundaries in America/New_York (spring forward 2026-03-08)
        assert_eq!(
            calculate_at("2026-03-07 12:00 UTC to America/New_York", now, tz).as_deref(),
            Some("07:00 EST (Sat, Mar 7, 2026)")
        );
        assert_eq!(
            calculate_at("2026-03-08 12:00 UTC to America/New_York", now, tz).as_deref(),
            Some("08:00 EDT (Sun, Mar 8, 2026)")
        );
        assert_eq!(
            calculate_at("2026-03-08 02:30 America/New_York to UTC", now, tz),
            None
        );
    }

    #[test]
    fn unix_timestamps_and_search_integration_preserve_existing_calculator_boundaries() {
        let now = sample_now();
        let tz = Tz::America__Los_Angeles;
        assert_eq!(
            calculate_at("unix timestamp", now, tz).as_deref(),
            Some(now.timestamp().to_string().as_str())
        );
        assert_eq!(
            calculate_at("from unix 1700000000", now, tz).as_deref(),
            Some("2023-11-14 22:13:20 UTC")
        );
        assert_eq!(
            calculator_entry("today + 5 days").unwrap().subtitle,
            "Copy result · today + 5 days"
        );
        assert_eq!(
            calculator_entry("=days between 2026-12-01 and 2026-12-10")
                .unwrap()
                .target,
            "9 days"
        );

        // App names and ordinary unit/math queries must not be misclassified as dates.
        for ignored in [
            "Calendar",
            "Clock",
            "Monday",
            "1Password",
            "2026",
            "Tokyo",
        ] {
            assert!(calculator_entry(ignored).is_none(), "{ignored}");
        }
        assert!(calculate_at("3 pm to nm", now, tz).is_none());
        assert_ne!(
            calculator_entry("5 km to miles").unwrap().target,
            ""
        );
        assert_ne!(
            calculator_entry("2 h to min").unwrap().target,
            ""
        );
        assert!(calculate_at("5 days to hours", now, tz).is_none());
        assert!(calculate_at("2 hours + 30 minutes", now, tz).is_none());
    }

    #[test]
    fn extended_date_anchors_day_of_year_and_quarter() {
        let now = sample_now(); // Wed, Dec 2, 2026
        let tz = Tz::America__Los_Angeles;
        assert_eq!(
            calculate_at("start of month", now, tz).as_deref(),
            Some("Tue, Dec 1, 2026")
        );
        assert_eq!(
            calculate_at("end of month", now, tz).as_deref(),
            Some("Thu, Dec 31, 2026")
        );
        assert_eq!(
            calculate_at("start of next month", now, tz).as_deref(),
            Some("Fri, Jan 1, 2027")
        );
        assert_eq!(
            calculate_at("end of next month", now, tz).as_deref(),
            Some("Sun, Jan 31, 2027")
        );
        assert_eq!(
            calculate_at("start of quarter", now, tz).as_deref(),
            Some("Thu, Oct 1, 2026")
        );
        assert_eq!(
            calculate_at("end of quarter", now, tz).as_deref(),
            Some("Thu, Dec 31, 2026")
        );
        assert_eq!(
            calculate_at("start of year", now, tz).as_deref(),
            Some("Thu, Jan 1, 2026")
        );
        assert_eq!(
            calculate_at("end of year", now, tz).as_deref(),
            Some("Thu, Dec 31, 2026")
        );
        assert_eq!(
            calculate_at("days until end of month", now, tz).as_deref(),
            Some("29 days")
        );
        assert_eq!(
            calculate_at("days until start of next month", now, tz).as_deref(),
            Some("30 days")
        );
        assert_eq!(
            calculate_at("day of year", now, tz).as_deref(),
            Some("Day 336 (Wed, Dec 2, 2026)")
        );
        assert_eq!(
            calculate_at("day of year 2028-12-31", now, tz).as_deref(),
            Some("Day 366 (Sun, Dec 31, 2028)")
        );
        assert_eq!(
            calculate_at("quarter", now, tz).as_deref(),
            Some("Q4 2026")
        );
        assert_eq!(
            calculate_at("quarter of 2026-04-15", now, tz).as_deref(),
            Some("Q2 2026")
        );
    }

    #[test]
    fn numeric_locale_day_first_and_unambiguous_dates() {
        let now = sample_now(); // Wed, Dec 2, 2026
        let tz = Tz::America__Los_Angeles;

        // Unambiguous day > 12 resolves automatically regardless of `day_first`.
        assert_eq!(
            calculate_at("days until 25/12/2026", now, tz).as_deref(),
            Some("23 days")
        );
        assert_eq!(
            calculate_at("day of week 25/12/2026", now, tz).as_deref(),
            Some("Friday (Fri, Dec 25, 2026)")
        );
        assert_eq!(
            calculate_at("25/12/2026 - 01/12/2026", now, tz).as_deref(),
            Some("347 days") // US default parses 01/12/2026 as Jan 12, 2026
        );
        assert_eq!(
            calculate_at_with_locale("25/12/2026 - 01/12/2026", now, tz, true).as_deref(),
            Some("24 days") // day-first parses 01/12/2026 as Dec 1, 2026
        );
        // Ambiguous numeric date honors explicit `day_first` parameter.
        assert_eq!(
            calculate_at_with_locale("day of week 03/04/2026", now, tz, false).as_deref(),
            Some("Wednesday (Wed, Mar 4, 2026)")
        );
        assert_eq!(
            calculate_at_with_locale("day of week 03/04/2026", now, tz, true).as_deref(),
            Some("Friday (Fri, Apr 3, 2026)")
        );
        // European dot format `dd.mm.yyyy` resolves day-first.
        assert_eq!(
            calculate_at("day of week 03.04.2026", now, tz).as_deref(),
            Some("Friday (Fri, Apr 3, 2026)")
        );
        assert_eq!(
            calculate_at_with_locale("15/01/2026 + 10 days", now, tz, true).as_deref(),
            Some("Sun, Jan 25, 2026")
        );
        // Invalid calendar dates and non-4-digit year fractions rejected.
        assert_eq!(parse_numeric_date("31/02/2026", true), None);
        assert_eq!(parse_numeric_date("13/13/2026", true), None);
        assert_eq!(parse_numeric_date("10/2/5", true), None);
        // Arithmetic division must not be hijacked.
        assert_eq!(calculator_entry("10/2/5").unwrap().target, "1");
    }

    #[test]
    fn dst_crossing_countdowns_measure_real_elapsed_time() {
        let ny = Tz::America__New_York;

        // Spring forward in America/New_York: 2026-03-08 02:00 EST -> 03:00 EDT (23-hour day).
        let before_spring = ny.with_ymd_and_hms(2026, 3, 7, 12, 0, 0).single().unwrap();
        assert_eq!(
            calculate_at("hours until 2026-03-08 12:00", before_spring, ny).as_deref(),
            Some("23 hours")
        );
        assert_eq!(
            calculate_at("time until 2026-03-08 12:00", before_spring, ny).as_deref(),
            Some("23 hours")
        );
        assert_eq!(
            calculate_at("countdown to 2026-03-08 14:30", before_spring, ny).as_deref(),
            Some("1 day 1 hour 30 minutes")
        );
        assert_eq!(
            calculate_at("minutes until 2026-03-08 12:00", before_spring, ny).as_deref(),
            Some("1380 minutes")
        );
        // Midnight to midnight spanning spring-forward day is 23 hours, not 24 hours.
        let spring_day_start = ny.with_ymd_and_hms(2026, 3, 8, 0, 0, 0).single().unwrap();
        assert_eq!(
            calculate_at("hours until 2026-03-09", spring_day_start, ny).as_deref(),
            Some("23 hours")
        );
        // Non-existent wall-clock time during spring-forward gap returns None.
        assert_eq!(
            calculate_at("hours until 2026-03-08 02:30", before_spring, ny),
            None
        );

        // Fall back in America/New_York: 2026-11-01 02:00 EDT -> 01:00 EST (25-hour day).
        let before_fall = ny.with_ymd_and_hms(2026, 10, 31, 12, 0, 0).single().unwrap();
        assert_eq!(
            calculate_at("hours until 2026-11-01 12:00", before_fall, ny).as_deref(),
            Some("25 hours")
        );
        assert_eq!(
            calculate_at("time until 2026-11-01 12:00", before_fall, ny).as_deref(),
            Some("1 day 1 hour")
        );
        assert_eq!(
            calculate_at(
                "hours between 2026-10-31 12:00 and 2026-11-01 12:00",
                before_fall,
                ny
            )
            .as_deref(),
            Some("25 hours")
        );
        // Day-first locale date combined with DST countdown.
        assert_eq!(
            calculate_at_with_locale("hours until 08/03/2026 12:00", before_spring, ny, true)
                .as_deref(),
            Some("23 hours")
        );
    }

    #[test]
    fn fast_path_skips_ordinary_queries_and_handles_utf8_timezones_safely() {
        for non_date in [
            "",
            "a",
            "Safari",
            "Clipboard History",
            "System Settings",
            "Visual Studio Code",
            "Tokyo",
            "Calendar",
            "Monday",
        ] {
            assert!(!could_be_date_expression(non_date), "{non_date}");
            assert!(calculate(non_date).is_none(), "{non_date}");
        }
        for candidate in [
            "epoch",
            "EPOCH",
            "quarter",
            "next friday",
            "start of month",
            "noon to london",
            "today + 5 days",
            "christmas - today",
            "time in Asia/Tokyo",
            "days until christmas",
        ] {
            assert!(could_be_date_expression(candidate), "{candidate}");
        }
        // Multi-byte UTF-8 input near byte index 4 must never panic in resolve_tz.
        assert_eq!(resolve_tz("東京"), None);
        assert_eq!(resolve_tz("the   New  York"), Some(Tz::America__New_York));
        assert_eq!(resolve_tz("Asia/Tokyo"), Some(Tz::Asia__Tokyo));
        // Cached local timezone path evaluates valid queries deterministically.
        assert!(calculate("epoch").is_some());
        assert!(calculate("quarter").is_some());
    }

    #[test]
    fn chinese_relative_dates_and_duplicate_units_normalize_cleanly() {
        let now = sample_now();
        let tz = Tz::America__Los_Angeles;
        assert_eq!(
            calculate_at("3个月后", now, tz).as_deref(),
            Some("Tue, Mar 2, 2027")
        );
        assert_eq!(
            calculate_at("2年后", now, tz).as_deref(),
            Some("Sat, Dec 2, 2028")
        );
        assert_eq!(
            calculate_at("10天后", now, tz).as_deref(),
            Some("Sat, Dec 12, 2026")
        );
        assert_eq!(
            calculate_at("5天前", now, tz).as_deref(),
            Some("Fri, Nov 27, 2026")
        );
        assert_eq!(
            calculate_at("3月月后", now, tz),
            calculate_at("3个月后", now, tz)
        );
        assert_eq!(
            calculate_at("2年年后", now, tz),
            calculate_at("2年后", now, tz)
        );
        assert_eq!(
            calculate_at("10日日后", now, tz),
            calculate_at("10天后", now, tz)
        );
        assert_eq!(
            calculate_at("2026年年12月月02日日", now, tz).as_deref(),
            Some("Wed, Dec 2, 2026")
        );
    }
}
