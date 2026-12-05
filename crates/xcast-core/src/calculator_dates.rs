use chrono::{DateTime, Datelike, Days, Duration, Months, NaiveDate, NaiveTime, TimeZone, Timelike, Utc, Weekday};
use chrono_tz::Tz;

pub(crate) fn calculate(expression: &str) -> Option<String> {
    let tz_name = iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".to_owned());
    let local_tz = resolve_tz(&tz_name).unwrap_or(Tz::UTC);
    let now_local = Utc::now().with_timezone(&local_tz);
    calculate_at(expression, now_local, local_tz)
}

pub(crate) fn calculate_at(
    expression: &str,
    now_local: DateTime<Tz>,
    local_tz: Tz,
) -> Option<String> {
    let trimmed = expression.trim();
    if trimmed.is_empty() || trimmed.len() > 256 {
        return None;
    }
    let normalized = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = normalized.to_ascii_lowercase();
    let today = now_local.date_naive();

    if let Some(res) = eval_unix_timestamp(&lower, now_local) {
        return Some(res);
    }
    if let Some(res) = eval_time_in_place(&lower, now_local) {
        return Some(res);
    }
    if let Some(res) = eval_time_conversion(&lower, today, local_tz) {
        return Some(res);
    }
    if let Some(res) = eval_calendar_property(&lower, today) {
        return Some(res);
    }
    if let Some(res) = eval_date_difference(&lower, today) {
        return Some(res);
    }
    if let Some(res) = eval_relative_datetime(&lower, now_local, today) {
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

fn eval_time_conversion(lower: &str, today: NaiveDate, local_tz: Tz) -> Option<String> {
    let (lhs_raw, rhs_raw) = lower
        .rsplit_once(" to ")
        .or_else(|| lower.rsplit_once(" in "))?;
    let dst_tz = resolve_tz(rhs_raw)?;
    let lhs = lhs_raw.trim();

    let mut tokens: Vec<&str> = lhs.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }

    let date = if let Some(d) = parse_iso_date(tokens[0]) {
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

fn eval_calendar_property(lower: &str, today: NaiveDate) -> Option<String> {
    if let Some(rest) = lower
        .strip_prefix("day of week ")
        .or_else(|| lower.strip_prefix("weekday of "))
        .or_else(|| lower.strip_prefix("what day is "))
        .or_else(|| lower.strip_prefix("what day of the week is "))
    {
        let target = rest.trim().trim_end_matches('?').trim();
        let date = parse_date_expr(target, today)?;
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
        let date = parse_date_expr(target, today)?;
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
        let date = parse_date_expr(target, today)?;
        return Some(format!("Day {} ({})", date.ordinal(), format_date(date)));
    }

    if lower == "quarter" || lower == "current quarter" {
        return Some(format!("Q{} {}", (today.month0() / 3) + 1, today.year()));
    }
    if let Some(rest) = lower.strip_prefix("quarter ") {
        let target = rest.trim().strip_prefix("of ").unwrap_or(rest).trim();
        let target = target.strip_prefix("for ").unwrap_or(target).trim();
        let target = target.trim_end_matches('?').trim();
        let date = parse_date_expr(target, today)?;
        return Some(format!("Q{} {}", (date.month0() / 3) + 1, date.year()));
    }

    if let Some(date) = parse_date_anchor(lower, today) {
        return Some(format_date(date));
    }

    None
}

fn eval_date_difference(lower: &str, today: NaiveDate) -> Option<String> {
    if let Some((left, right)) = lower.split_once(" - ") {
        let d1 = parse_date_expr(left.trim(), today)?;
        let d2 = parse_date_expr(right.trim(), today)?;
        return Some(format_day_count((d1 - d2).num_days()));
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
            let target = parse_date_expr(target_raw.trim(), today)?;
            return format_diff_unit(today, target, is_weeks, is_workdays);
        }
        if let Some(past_raw) = rest.strip_prefix("since ") {
            let past = parse_date_expr(past_raw.trim(), today)?;
            return format_diff_unit(past, today, is_weeks, is_workdays);
        }
        if let Some(between_raw) = rest.strip_prefix("between ") {
            let (a_raw, b_raw) = between_raw.split_once(" and ")?;
            let d1 = parse_date_expr(a_raw.trim(), today)?;
            let d2 = parse_date_expr(b_raw.trim(), today)?;
            return format_diff_unit(d1, d2, is_weeks, is_workdays);
        }
    }
    None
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
                    Some(parse_date_expr(rhs.trim(), today)?)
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
            (Some(parse_date_expr(lhs_trim, today)?), false)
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

fn parse_date_expr(raw: &str, today: NaiveDate) -> Option<NaiveDate> {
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
    let trimmed = raw
        .trim()
        .strip_prefix("the ")
        .unwrap_or(raw.trim())
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let city_or_abbr = match lower.as_str() {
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
}
