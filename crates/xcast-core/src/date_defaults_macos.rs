//! Date formatting with the user's macOS locale preferences.

use std::ffi::{c_char, c_void, CStr, CString};
use std::ptr;

use anyhow::{anyhow, bail, Result};
use chrono::{DateTime, Utc};
use chrono_tz::Tz;

use super::DateKind;

type CFRef = *const c_void;
const UTF8: u32 = 0x0800_0100;
const UNIX_TO_CF_EPOCH: f64 = 978_307_200.0;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(value: CFRef);
    fn CFLocaleCopyCurrent() -> CFRef;
    fn CFDateFormatterCreate(allocator: CFRef, locale: CFRef, date: isize, time: isize) -> CFRef;
    fn CFDateFormatterSetFormat(formatter: CFRef, format: CFRef);
    fn CFDateFormatterSetProperty(formatter: CFRef, key: CFRef, value: CFRef);
    fn CFDateFormatterCreateStringWithAbsoluteTime(
        allocator: CFRef,
        formatter: CFRef,
        time: f64,
    ) -> CFRef;
    static kCFDateFormatterTimeZone: CFRef;
    fn CFTimeZoneCreateWithName(allocator: CFRef, name: CFRef, try_abbreviation: u8) -> CFRef;
    fn CFStringCreateWithCString(allocator: CFRef, value: *const c_char, encoding: u32) -> CFRef;
    fn CFStringGetLength(value: CFRef) -> isize;
    fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
    fn CFStringGetCString(value: CFRef, buffer: *mut c_char, size: isize, encoding: u32) -> u8;
}

struct OwnedCF(CFRef);

impl OwnedCF {
    fn new(value: CFRef, what: &str) -> Result<Self> {
        if value.is_null() {
            bail!("CoreFoundation could not create {what}");
        }
        Ok(Self(value))
    }
}

impl Drop for OwnedCF {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) }
    }
}

fn cf_string(value: &str) -> Result<OwnedCF> {
    let value = CString::new(value)?;
    OwnedCF::new(
        unsafe { CFStringCreateWithCString(ptr::null(), value.as_ptr(), UTF8) },
        "string",
    )
}

fn timezone(name: &str) -> Result<OwnedCF> {
    let name = cf_string(name)?;
    OwnedCF::new(
        unsafe { CFTimeZoneCreateWithName(ptr::null(), name.0, 0) },
        "timezone",
    )
}

pub(super) fn render(kind: DateKind, instant: DateTime<Utc>, zone: Option<Tz>) -> Result<String> {
    let locale = OwnedCF::new(unsafe { CFLocaleCopyCurrent() }, "current locale")?;
    let (date, time) = match kind {
        DateKind::Date => (2, 0),
        DateKind::Time => (0, 1),
        DateKind::Day => (0, 0),
        DateKind::DateTime => (2, 1),
    };
    let formatter = OwnedCF::new(
        unsafe { CFDateFormatterCreate(ptr::null(), locale.0, date, time) },
        "date formatter",
    )?;
    if let Some(zone) = zone {
        let zone = timezone(zone.name())?;
        unsafe { CFDateFormatterSetProperty(formatter.0, kCFDateFormatterTimeZone, zone.0) };
    }
    if matches!(kind, DateKind::Day) {
        let pattern = cf_string("EEEE")?;
        unsafe { CFDateFormatterSetFormat(formatter.0, pattern.0) };
    }
    let seconds = instant.timestamp() as f64 + f64::from(instant.timestamp_subsec_nanos()) / 1e9;
    let output = OwnedCF::new(
        unsafe {
            CFDateFormatterCreateStringWithAbsoluteTime(
                ptr::null(),
                formatter.0,
                seconds - UNIX_TO_CF_EPOCH,
            )
        },
        "formatted date",
    )?;
    let size = unsafe { CFStringGetMaximumSizeForEncoding(CFStringGetLength(output.0), UTF8) }
        .checked_add(1)
        .filter(|size| *size > 0)
        .ok_or_else(|| anyhow!("Invalid formatted date length"))?;
    let mut bytes = vec![0u8; usize::try_from(size)?];
    if unsafe { CFStringGetCString(output.0, bytes.as_mut_ptr().cast(), size, UTF8) } == 0 {
        bail!("Could not encode formatted date as UTF-8");
    }
    Ok(CStr::from_bytes_until_nul(&bytes)?.to_str()?.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unknown_time_zone() {
        assert!(timezone("Not/A_Real_Time_Zone").is_err());
    }

    #[test]
    fn captured_timezone_changes_the_day() {
        let instant = DateTime::parse_from_rfc3339("2022-06-15T01:44:00Z")
            .unwrap()
            .to_utc();
        let utc = render(DateKind::Day, instant, Some(chrono_tz::UTC)).unwrap();
        let la = render(
            DateKind::Day,
            instant,
            Some(chrono_tz::America::Los_Angeles),
        )
        .unwrap();
        assert_ne!(utc, la);
    }
}
