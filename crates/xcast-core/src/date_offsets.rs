use anyhow::{bail, Context, Result};
use chrono::{Months, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta};

#[derive(Clone, Debug)]
pub(crate) struct Offset(Vec<(i32, u8)>);

impl Offset {
    pub(crate) fn parse(input: &str) -> Result<Self> {
        let mut terms = Vec::new();
        for term in input.split_whitespace() {
            if terms.len() == 32 {
                bail!("At most 32 date/time offsets are supported");
            }
            let bytes = term.as_bytes();
            if bytes.len() < 3 || !matches!(bytes[0], b'+' | b'-') {
                bail!("Invalid date/time offset");
            }
            let unit = *bytes.last().unwrap();
            if !matches!(unit, b'm' | b'h' | b'd' | b'M' | b'y')
                || !bytes[1..bytes.len() - 1].iter().all(u8::is_ascii_digit)
            {
                bail!("Invalid date/time offset");
            }
            let magnitude: i32 = term[1..term.len() - 1]
                .parse()
                .context("Invalid date/time offset magnitude")?;
            if magnitude > 1_000_000 {
                bail!("Date/time offset magnitude exceeds limit");
            }
            terms.push((
                if bytes[0] == b'-' {
                    -magnitude
                } else {
                    magnitude
                },
                unit,
            ));
        }
        if terms.is_empty() {
            bail!("Date/time offset cannot be empty");
        }
        Ok(Self(terms))
    }

    pub(crate) fn apply(&self, date: &str, time: &str, date_output: bool) -> Result<String> {
        let date = NaiveDate::parse_from_str(date, "%Y-%m-%d").context("Invalid clock date")?;
        let time = NaiveTime::parse_from_str(time, "%H:%M:%S").context("Invalid clock time")?;
        let value = self.apply_datetime(NaiveDateTime::new(date, time))?;
        Ok(if date_output {
            value.format("%Y-%m-%d").to_string()
        } else {
            value.format("%H:%M:%S").to_string()
        })
    }

    pub(crate) fn apply_datetime(&self, mut value: NaiveDateTime) -> Result<NaiveDateTime> {
        for &(amount, unit) in &self.0 {
            value = match unit {
                b'M' | b'y' => {
                    let months = if unit == b'y' {
                        amount.checked_mul(12).context("Date offset overflow")?
                    } else {
                        amount
                    };
                    let date = if months < 0 {
                        value
                            .date()
                            .checked_sub_months(Months::new(months.unsigned_abs()))
                    } else {
                        value.date().checked_add_months(Months::new(months as u32))
                    }
                    .context("Date offset overflow")?;
                    date.and_time(value.time())
                }
                _ => {
                    let delta = match unit {
                        b'm' => TimeDelta::try_minutes(amount.into()),
                        b'h' => TimeDelta::try_hours(amount.into()),
                        b'd' => TimeDelta::try_days(amount.into()),
                        _ => unreachable!(),
                    }
                    .context("Date/time offset overflow")?;
                    value
                        .checked_add_signed(delta)
                        .context("Date/time offset overflow")?
                }
            };
        }
        Ok(value)
    }
}
