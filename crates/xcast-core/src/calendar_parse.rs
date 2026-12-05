#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedCalendarEvent {
    pub title: String,
    pub start_iso: String,
    pub end_iso: String,
}

#[derive(Clone, Copy)]
struct LocalDate {
    year: i32,
    month: u8,
    day: u8,
}

impl LocalDate {
    fn ordinal_tuple(self) -> (i32, u8, u8) {
        (self.year, self.month, self.day)
    }
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

// Howard Hinnant's Euclidean civil/days conversions (valid across proleptic Gregorian dates).
fn days_from_civil(year: i32, month: u8, day: u8) -> i64 {
    let y = i64::from(year) - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> LocalDate {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    LocalDate {
        year: (y + if m <= 2 { 1 } else { 0 }) as i32,
        month: m as u8,
        day: d as u8,
    }
}

fn weekday_from_days(days: i64) -> u8 {
    // 1970-01-01 (day 0) was Thursday (4 with Sunday = 0).
    (days + 4).rem_euclid(7) as u8
}

fn clean_token(raw: &str) -> &str {
    raw.trim_matches(|c: char| matches!(c, ',' | ';'))
}

fn parse_iso_date(token: &str) -> Option<LocalDate> {
    let bytes = token.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year: i32 = token[0..4].parse().ok()?;
    let month: u8 = token[5..7].parse().ok()?;
    let day: u8 = token[8..10].parse().ok()?;
    if !(1970..=2100).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }
    if day == 0 || day > days_in_month(year, month) {
        return None;
    }
    Some(LocalDate { year, month, day })
}

fn parse_weekday(token: &str) -> Option<u8> {
    match token.to_ascii_lowercase().as_str() {
        "sun" | "sunday" => Some(0),
        "mon" | "monday" => Some(1),
        "tue" | "tues" | "tuesday" => Some(2),
        "wed" | "wednesday" => Some(3),
        "thu" | "thur" | "thurs" | "thursday" => Some(4),
        "fri" | "friday" => Some(5),
        "sat" | "saturday" => Some(6),
        _ => None,
    }
}

fn parse_month_name(token: &str) -> Option<u8> {
    match token.to_ascii_lowercase().as_str() {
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

fn parse_day_number(token: &str) -> Option<u8> {
    let lower = token.to_ascii_lowercase();
    let num_str = ["st", "nd", "rd", "th"]
        .iter()
        .find_map(|suffix| lower.strip_suffix(suffix))
        .unwrap_or(&lower);
    let day: u8 = num_str.parse().ok()?;
    (1..=31).contains(&day).then_some(day)
}

fn parse_duration_single(token: &str) -> Option<i64> {
    let lower = token.to_ascii_lowercase();
    if let Some((hours_part, mins_part)) = lower.split_once('h') {
        let mins_part = mins_part.strip_suffix('m').unwrap_or(mins_part);
        if mins_part.is_empty() {
            if let Ok(whole_h) = hours_part.parse::<i64>() {
                return (whole_h > 0 && whole_h <= 24).then_some((whole_h * 60).clamp(5, 1440));
            }
            if let Ok(float_h) = hours_part.parse::<f64>() {
                if float_h.is_finite() && float_h > 0.0 && float_h <= 24.0 {
                    return Some((float_h * 60.0).round() as i64).map(|m| m.clamp(5, 1440));
                }
            }
            return None;
        }
        let h: i64 = hours_part.parse().ok()?;
        let m: i64 = mins_part.parse().ok()?;
        if (0..=24).contains(&h) && (0..60).contains(&m) && (h > 0 || m > 0) {
            return Some((h * 60 + m).clamp(5, 1440));
        }
        return None;
    }
    if let Some(m_str) = lower.strip_suffix('m') {
        let m: i64 = m_str.parse().ok()?;
        return (m > 0 && m <= 1440).then_some(m.clamp(5, 1440));
    }
    None
}

fn parse_duration_pair(num_tok: &str, unit_tok: &str) -> Option<i64> {
    let unit = unit_tok.to_ascii_lowercase();
    match unit.as_str() {
        "m" | "min" | "mins" | "minute" | "minutes" => {
            let m: i64 = num_tok.parse().ok()?;
            (m > 0 && m <= 1440).then_some(m.clamp(5, 1440))
        }
        "h" | "hr" | "hrs" | "hour" | "hours" => {
            let f: f64 = num_tok.parse().ok()?;
            if f.is_finite() && f > 0.0 && f <= 24.0 {
                Some(((f * 60.0).round() as i64).clamp(5, 1440))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn parse_clock_part(token: &str, force_meridiem: Option<bool>) -> Option<(u8, u8)> {
    let lower = token.to_ascii_lowercase();
    if lower == "noon" && force_meridiem.is_none() {
        return Some((12, 0));
    }
    if lower == "midnight" && force_meridiem.is_none() {
        return Some((0, 0));
    }
    let (core, is_pm) = if let Some(rest) = lower.strip_suffix("pm") {
        (rest, Some(true))
    } else if let Some(rest) = lower.strip_suffix("am") {
        (rest, Some(false))
    } else {
        (lower.as_str(), force_meridiem)
    };
    if let Some((h_str, m_str)) = core.split_once(':') {
        let h: u8 = h_str.parse().ok()?;
        if m_str.len() != 2 {
            return None;
        }
        let m: u8 = m_str.parse().ok()?;
        if m >= 60 {
            return None;
        }
        let hour = match is_pm {
            Some(true) => {
                if !(1..=12).contains(&h) {
                    return None;
                }
                if h == 12 { 12 } else { h + 12 }
            }
            Some(false) => {
                if !(1..=12).contains(&h) {
                    return None;
                }
                if h == 12 { 0 } else { h }
            }
            None => {
                if h > 23 {
                    return None;
                }
                h
            }
        };
        return Some((hour, m));
    }
    if let Some(pm) = is_pm {
        let h: u8 = core.parse().ok()?;
        if !(1..=12).contains(&h) {
            return None;
        }
        let hour = if pm {
            if h == 12 { 12 } else { h + 12 }
        } else if h == 12 {
            0
        } else {
            h
        };
        return Some((hour, 0));
    }
    None
}

fn parse_time_range(token: &str) -> Option<((u8, u8), (u8, u8))> {
    let (left, right) = token.split_once('-')?;
    let right_lower = right.to_ascii_lowercase();
    let inferred_pm = if right_lower.ends_with("pm") {
        Some(true)
    } else if right_lower.ends_with("am") {
        Some(false)
    } else {
        None
    };
    let end = parse_clock_part(right, None)?;
    let start = parse_clock_part(left, None).or_else(|| {
        inferred_pm.and_then(|pm| {
            let candidate = parse_clock_part(left, Some(pm))?;
            let start_m = i16::from(candidate.0) * 60 + i16::from(candidate.1);
            let end_m = i16::from(end.0) * 60 + i16::from(end.1);
            if start_m < end_m {
                Some(candidate)
            } else {
                parse_clock_part(left, Some(!pm))
            }
        })
    })?;
    Some((start, end))
}

fn format_offset(tz_offset_secs: i32) -> String {
    if tz_offset_secs == 0 {
        return "Z".into();
    }
    let sign = if tz_offset_secs < 0 { '-' } else { '+' };
    let abs = i64::from(tz_offset_secs).abs();
    let hours = abs / 3600;
    let mins = (abs % 3600) / 60;
    format!("{sign}{hours:02}:{mins:02}")
}

fn format_iso(local_secs: i64, offset_suffix: &str) -> String {
    let days = local_secs.div_euclid(86_400);
    let secs_in_day = local_secs.rem_euclid(86_400);
    let date = civil_from_days(days);
    let hour = secs_in_day / 3600;
    let minute = (secs_in_day % 3600) / 60;
    let second = secs_in_day % 60;
    format!(
        "{:04}-{:02}-{:02}T{hour:02}:{minute:02}:{second:02}{offset_suffix}",
        date.year, date.month, date.day
    )
}

pub fn parse_natural_event(
    input: &str,
    now_unix: i64,
    tz_offset_secs: i32,
) -> Option<ParsedCalendarEvent> {
    if input.len() > 512 || input.chars().any(char::is_control) {
        return None;
    }
    let tokens: Vec<&str> = input.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }
    let mut consumed = vec![false; tokens.len()];

    let local_now = now_unix + i64::from(tz_offset_secs);
    let today_days = local_now.div_euclid(86_400);
    let today = civil_from_days(today_days);
    let today_wd = weekday_from_days(today_days);

    // 1. Time ranges and explicit times.
    let mut time_range: Option<((u8, u8), (u8, u8))> = None;
    let mut single_time: Option<(u8, u8)> = None;
    for idx in 0..tokens.len() {
        if consumed[idx] {
            continue;
        }
        let tok = clean_token(tokens[idx]);
        if time_range.is_none() {
            if let Some(range) = parse_time_range(tok) {
                time_range = Some(range);
                consumed[idx] = true;
                if idx > 0 && clean_token(tokens[idx - 1]).eq_ignore_ascii_case("at") {
                    consumed[idx - 1] = true;
                }
                continue;
            }
        }
        if single_time.is_none() && time_range.is_none() {
            // Two-token "12:30 pm" form.
            if idx + 1 < tokens.len()
                && !consumed[idx + 1]
                && (clean_token(tokens[idx + 1]).eq_ignore_ascii_case("am")
                    || clean_token(tokens[idx + 1]).eq_ignore_ascii_case("pm"))
            {
                let combined = format!("{tok}{}", clean_token(tokens[idx + 1]));
                if let Some(tm) = parse_clock_part(&combined, None) {
                    single_time = Some(tm);
                    consumed[idx] = true;
                    consumed[idx + 1] = true;
                    if idx > 0 && clean_token(tokens[idx - 1]).eq_ignore_ascii_case("at") {
                        consumed[idx - 1] = true;
                    }
                    continue;
                }
            }
            if let Some(tm) = parse_clock_part(tok, None) {
                single_time = Some(tm);
                consumed[idx] = true;
                if idx > 0 && clean_token(tokens[idx - 1]).eq_ignore_ascii_case("at") {
                    consumed[idx - 1] = true;
                }
            }
        }
    }

    // 2. Duration tokens (`for 30m`, `for 2 hours`, standalone `30m`/`2h`).
    let mut duration_mins: i64 = 60;
    for idx in 0..tokens.len() {
        if consumed[idx] {
            continue;
        }
        let tok = clean_token(tokens[idx]);
        if idx + 1 < tokens.len() && !consumed[idx + 1] {
            if let Some(mins) = parse_duration_pair(tok, clean_token(tokens[idx + 1])) {
                duration_mins = mins;
                consumed[idx] = true;
                consumed[idx + 1] = true;
                if idx > 0 && clean_token(tokens[idx - 1]).eq_ignore_ascii_case("for") {
                    consumed[idx - 1] = true;
                }
                break;
            }
        }
        let has_for = idx > 0 && clean_token(tokens[idx - 1]).eq_ignore_ascii_case("for");
        if (has_for || idx > 0) && tok.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            if let Some(mins) = parse_duration_single(tok) {
                duration_mins = mins;
                consumed[idx] = true;
                if has_for {
                    consumed[idx - 1] = true;
                }
                break;
            }
        }
    }

    // 3. Date tokens (`YYYY-MM-DD`, `today`, `tomorrow`, `next week`, `[next] <weekday>`, `<month> <day>`).
    let mut target_days: Option<i64> = None;
    for idx in 0..tokens.len() {
        if consumed[idx] {
            continue;
        }
        let tok = clean_token(tokens[idx]);
        let lower = tok.to_ascii_lowercase();
        if let Some(date) = parse_iso_date(tok) {
            target_days = Some(days_from_civil(date.year, date.month, date.day));
            consumed[idx] = true;
            if idx > 0 && clean_token(tokens[idx - 1]).eq_ignore_ascii_case("on") {
                consumed[idx - 1] = true;
            }
            break;
        }
        if lower == "today" {
            target_days = Some(today_days);
            consumed[idx] = true;
            break;
        }
        if lower == "tomorrow" || lower == "tmr" {
            target_days = Some(today_days + 1);
            consumed[idx] = true;
            break;
        }
        if lower == "next"
            && idx + 1 < tokens.len()
            && !consumed[idx + 1]
            && clean_token(tokens[idx + 1]).eq_ignore_ascii_case("week")
        {
            target_days = Some(today_days + 7);
            consumed[idx] = true;
            consumed[idx + 1] = true;
            break;
        }
        if let Some(wd) = parse_weekday(&lower) {
            let mut delta = (i64::from(wd) - i64::from(today_wd)).rem_euclid(7);
            if delta == 0 {
                delta = 7;
            }
            target_days = Some(today_days + delta);
            consumed[idx] = true;
            if idx > 0 {
                let prev = clean_token(tokens[idx - 1]).to_ascii_lowercase();
                if prev == "next" || prev == "on" {
                    consumed[idx - 1] = true;
                }
            }
            break;
        }
        if let Some(month) = parse_month_name(&lower) {
            if idx + 1 < tokens.len() && !consumed[idx + 1] {
                if let Some(day) = parse_day_number(clean_token(tokens[idx + 1])) {
                    let candidate_year = if (today.year, month, day) < today.ordinal_tuple() {
                        today.year + 1
                    } else {
                        today.year
                    };
                    if day <= days_in_month(candidate_year, month) {
                        target_days = Some(days_from_civil(candidate_year, month, day));
                        consumed[idx] = true;
                        consumed[idx + 1] = true;
                        if idx > 0 && clean_token(tokens[idx - 1]).eq_ignore_ascii_case("on") {
                            consumed[idx - 1] = true;
                        }
                        break;
                    }
                }
            }
        }
    }

    if target_days.is_none() && time_range.is_none() && single_time.is_none() {
        return None;
    }

    let (start_h, start_m, resolved_duration_mins) = if let Some((s, e)) = time_range {
        let s_mins = i64::from(s.0) * 60 + i64::from(s.1);
        let mut e_mins = i64::from(e.0) * 60 + i64::from(e.1);
        if e_mins <= s_mins {
            e_mins += 24 * 60;
        }
        (s.0, s.1, (e_mins - s_mins).clamp(5, 1440))
    } else if let Some((h, m)) = single_time {
        (h, m, duration_mins)
    } else {
        (9, 0, duration_mins)
    };

    let event_days = target_days.unwrap_or_else(|| {
        let candidate_local =
            today_days * 86_400 + i64::from(start_h) * 3600 + i64::from(start_m) * 60;
        if candidate_local > local_now {
            today_days
        } else {
            today_days + 1
        }
    });

    let mut remaining: Vec<&str> = tokens
        .iter()
        .enumerate()
        .filter(|(idx, _)| !consumed[*idx])
        .map(|(_, tok)| *tok)
        .collect();
    let is_connector = |tok: &str| {
        matches!(
            clean_token(tok).to_ascii_lowercase().as_str(),
            "at" | "on" | "for" | "from" | "to"
        )
    };
    while remaining.first().is_some_and(|t| is_connector(t)) {
        remaining.remove(0);
    }
    while remaining.last().is_some_and(|t| is_connector(t)) {
        remaining.pop();
    }
    let title = remaining.join(" ").trim().to_owned();
    if title.is_empty() {
        return None;
    }

    let offset = format_offset(tz_offset_secs);
    let start_local = event_days * 86_400 + i64::from(start_h) * 3600 + i64::from(start_m) * 60;
    let end_local = start_local + resolved_duration_mins * 60;
    Some(ParsedCalendarEvent {
        title,
        start_iso: format_iso(start_local, &offset),
        end_iso: format_iso(end_local, &offset),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unix_utc(y: i32, m: u8, d: u8, hh: u8, mm: u8) -> i64 {
        days_from_civil(y, m, d) * 86_400 + i64::from(hh) * 3600 + i64::from(mm) * 60
    }

    #[test]
    fn parses_relative_dates_times_durations_and_ranges() {
        // 2026-12-04 10:00:00-08:00 (Friday morning Pacific time)
        let now_pst = unix_utc(2026, 12, 4, 18, 0);
        let pst = -8 * 3600;

        let sync = parse_natural_event("Team Sync tomorrow 3pm for 45m", now_pst, pst).unwrap();
        assert_eq!(sync.title, "Team Sync");
        assert_eq!(sync.start_iso, "2026-12-05T15:00:00-08:00");
        assert_eq!(sync.end_iso, "2026-12-05T15:45:00-08:00");

        let lunch = parse_natural_event("Lunch Friday 12:30", now_pst, pst).unwrap();
        assert_eq!(lunch.title, "Lunch");
        // Today is Friday -> next Friday is 7 days ahead (2026-12-11).
        assert_eq!(lunch.start_iso, "2026-12-11T12:30:00-08:00");
        assert_eq!(lunch.end_iso, "2026-12-11T13:30:00-08:00");

        // 09:00 PST is before 10:00 PST today, so Standup at 10am rolls: Wait 10am == 10:00 (not > now), rolls to tomorrow!
        let standup = parse_natural_event("Standup at 10am", now_pst, pst).unwrap();
        assert_eq!(standup.title, "Standup");
        assert_eq!(standup.start_iso, "2026-12-05T10:00:00-08:00");
        assert_eq!(standup.end_iso, "2026-12-05T11:00:00-08:00");

        // Afternoon time still ahead today stays on today.
        let coffee = parse_natural_event("Coffee at 3pm", now_pst, pst).unwrap();
        assert_eq!(coffee.start_iso, "2026-12-04T15:00:00-08:00");
        assert_eq!(coffee.end_iso, "2026-12-04T16:00:00-08:00");

        let review = parse_natural_event(
            "2026-12-10 14:00-15:30 Architecture Review",
            now_pst,
            0,
        )
        .unwrap();
        assert_eq!(review.title, "Architecture Review");
        assert_eq!(review.start_iso, "2026-12-10T14:00:00Z");
        assert_eq!(review.end_iso, "2026-12-10T15:30:00Z");

        let demo = parse_natural_event("Demo Dec 20 2pm 2h", now_pst, pst).unwrap();
        assert_eq!(demo.title, "Demo");
        assert_eq!(demo.start_iso, "2026-12-20T14:00:00-08:00");
        assert_eq!(demo.end_iso, "2026-12-20T16:00:00-08:00");
    }

    #[test]
    fn handles_leap_year_day_default_and_rejects_invalid_inputs() {
        let leap_now = unix_utc(2028, 2, 28, 12, 0);
        let leap = parse_natural_event("Leap Day 2028-02-29", leap_now, 0).unwrap();
        assert_eq!(leap.title, "Leap Day");
        assert_eq!(leap.start_iso, "2028-02-29T09:00:00Z");
        assert_eq!(leap.end_iso, "2028-02-29T10:00:00Z");

        assert!(parse_natural_event("", leap_now, 0).is_none());
        assert!(parse_natural_event("   ", leap_now, 0).is_none());
        assert!(parse_natural_event("Just an event without date", leap_now, 0).is_none());
        assert!(parse_natural_event("tomorrow 3pm", leap_now, 0).is_none());
        assert!(parse_natural_event("Bad\nTitle tomorrow 3pm", leap_now, 0).is_none());
        assert!(parse_natural_event("2027-02-29 Invalid Leap", leap_now, 0).is_none());
    }
}
