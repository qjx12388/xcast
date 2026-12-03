use anyhow::{bail, Context, Result};
use std::{
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

pub const MAX_SECONDS: u64 = 7 * 24 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DurationSpec {
    Indefinite,
    Seconds(u64),
}

pub fn parse_duration(input: &str) -> Result<DurationSpec> {
    let trimmed = input.trim().to_ascii_lowercase();
    if trimmed.is_empty() || matches!(trimmed.as_str(), "indefinite" | "forever" | "0") {
        return Ok(DurationSpec::Indefinite);
    }
    if trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
        let minutes: u64 = trimmed.parse().context("Duration is too large")?;
        if minutes == 0 {
            return Ok(DurationSpec::Indefinite);
        }
        let seconds = minutes
            .checked_mul(60)
            .filter(|seconds| *seconds <= MAX_SECONDS)
            .context("Duration exceeds maximum of 7 days")?;
        return Ok(DurationSpec::Seconds(seconds));
    }

    let bytes = trimmed.as_bytes();
    let mut index = 0usize;
    let mut total_seconds = 0u64;
    while index < bytes.len() {
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index >= bytes.len() {
            break;
        }
        let num_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == num_start {
            bail!("Invalid duration: use e.g. 30m, 1h, 1h30m, 90s, or indefinite");
        }
        let amount: u64 = trimmed[num_start..index]
            .parse()
            .context("Duration is too large")?;
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        let unit_start = index;
        while index < bytes.len() && bytes[index].is_ascii_alphabetic() {
            index += 1;
        }
        let unit = &trimmed[unit_start..index];
        let multiplier = match unit {
            "h" | "hr" | "hrs" | "hour" | "hours" => 3600u64,
            "m" | "min" | "mins" | "minute" | "minutes" => 60u64,
            "s" | "sec" | "secs" | "second" | "seconds" => 1u64,
            _ => bail!("Invalid duration unit: use h, m, or s (e.g. 1h30m)"),
        };
        let term = amount
            .checked_mul(multiplier)
            .context("Duration exceeds maximum of 7 days")?;
        total_seconds = total_seconds
            .checked_add(term)
            .context("Duration exceeds maximum of 7 days")?;
    }
    if total_seconds == 0 {
        bail!("Duration must be greater than zero, or use indefinite");
    }
    if total_seconds > MAX_SECONDS {
        bail!("Duration exceeds maximum of 7 days");
    }
    Ok(DurationSpec::Seconds(total_seconds))
}

pub fn format_remaining(remaining: Duration) -> String {
    let total = remaining.as_secs();
    if total == 0 {
        return "0s".into();
    }
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 && minutes > 0 {
        format!("{hours}h {minutes}m")
    } else if hours > 0 {
        format!("{hours}h")
    } else if minutes > 0 && seconds > 0 {
        format!("{minutes}m {seconds}s")
    } else if minutes > 0 {
        format!("{minutes}m")
    } else {
        format!("{seconds}s")
    }
}

#[derive(Default)]
pub struct KeepAwake {
    child: Option<Child>,
    started: Option<Instant>,
    duration: Option<Duration>,
}

impl KeepAwake {
    pub fn is_active(&mut self) -> bool {
        self.poll();
        self.child.is_some()
    }

    pub fn start(&mut self, spec: DurationSpec) -> Result<String> {
        let mut command = Command::new("/usr/bin/caffeinate");
        command.arg("-di");
        let duration = match spec {
            DurationSpec::Indefinite => None,
            DurationSpec::Seconds(seconds) => {
                command.args(["-t", &seconds.to_string()]);
                Some(Duration::from_secs(seconds))
            }
        };
        self.start_with_command(&mut command, duration)?;
        Ok(match duration {
            Some(total) => format!("Keep Awake active ({})", format_remaining(total)),
            None => "Keep Awake active (Indefinite)".into(),
        })
    }

    fn start_with_command(
        &mut self,
        command: &mut Command,
        duration: Option<Duration>,
    ) -> Result<()> {
        self.stop();
        let child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("Failed to start Keep Awake")?;
        self.child = Some(child);
        self.started = Some(Instant::now());
        self.duration = duration;
        Ok(())
    }

    pub fn stop(&mut self) -> bool {
        self.poll();
        let Some(mut child) = self.child.take() else {
            self.started = None;
            self.duration = None;
            return false;
        };
        self.started = None;
        self.duration = None;
        if matches!(child.try_wait(), Ok(None)) {
            let _ = child.kill();
        }
        let _ = child.wait();
        true
    }

    /// Returns `true` only when a running session transitions to ended/exited.
    pub fn poll(&mut self) -> bool {
        let Some(child) = self.child.as_mut() else {
            return false;
        };
        match child.try_wait() {
            Ok(None) => false,
            Ok(Some(_)) | Err(_) => {
                self.child = None;
                self.started = None;
                self.duration = None;
                true
            }
        }
    }

    pub fn status_summary(&mut self) -> Option<String> {
        if !self.is_active() {
            return None;
        }
        Some(match (self.started, self.duration) {
            (Some(started), Some(total)) => {
                let remaining = total.saturating_sub(started.elapsed());
                format!("Active · {} left", format_remaining(remaining))
            }
            _ => "Active · Indefinite".into(),
        })
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_duration_handles_units_compounds_and_rejects_invalid() {
        assert_eq!(parse_duration("").unwrap(), DurationSpec::Indefinite);
        assert_eq!(parse_duration("Indefinite").unwrap(), DurationSpec::Indefinite);
        assert_eq!(parse_duration("0").unwrap(), DurationSpec::Indefinite);
        assert_eq!(parse_duration("30").unwrap(), DurationSpec::Seconds(1800));
        assert_eq!(parse_duration("45m").unwrap(), DurationSpec::Seconds(2700));
        assert_eq!(parse_duration("90s").unwrap(), DurationSpec::Seconds(90));
        assert_eq!(parse_duration("1h30m").unwrap(), DurationSpec::Seconds(5400));
        assert_eq!(
            parse_duration("2 hours 15 mins 5 sec").unwrap(),
            DurationSpec::Seconds(8105)
        );
        assert!(parse_duration("0m").is_err());
        assert!(parse_duration("0s").is_err());
        assert!(parse_duration("-10m").is_err());
        assert!(parse_duration("10d").is_err());
        assert!(parse_duration("200h").is_err());
        assert!(parse_duration("abc").is_err());
    }

    #[test]
    fn format_remaining_displays_hours_minutes_and_seconds() {
        assert_eq!(format_remaining(Duration::from_secs(0)), "0s");
        assert_eq!(format_remaining(Duration::from_secs(45)), "45s");
        assert_eq!(format_remaining(Duration::from_secs(120)), "2m");
        assert_eq!(format_remaining(Duration::from_secs(90)), "1m 30s");
        assert_eq!(format_remaining(Duration::from_secs(3600)), "1h");
        assert_eq!(format_remaining(Duration::from_secs(5340)), "1h 29m");
    }

    #[test]
    fn keep_awake_lifecycle_starts_polls_stops_and_reaps_on_drop() {
        let mut manager = KeepAwake::default();
        assert!(!manager.is_active());
        assert_eq!(manager.status_summary(), None);

        let mut sleep_cmd = Command::new("/bin/sleep");
        sleep_cmd.arg("60");
        manager
            .start_with_command(&mut sleep_cmd, Some(Duration::from_secs(60)))
            .unwrap();
        assert!(manager.is_active());
        assert!(manager.status_summary().unwrap().starts_with("Active · "));
        assert!(manager.stop());
        assert!(!manager.is_active());
        assert!(!manager.stop());

        let mut quick_cmd = Command::new("/bin/sh");
        quick_cmd.args(["-c", "exit 0"]);
        manager.start_with_command(&mut quick_cmd, None).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !manager.poll() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!manager.is_active());

        let mut drop_cmd = Command::new("/bin/sleep");
        drop_cmd.arg("60");
        manager.start_with_command(&mut drop_cmd, None).unwrap();
        drop(manager);
    }
}
