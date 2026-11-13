//! Single-instance claiming and cross-process activation.
//!
//! Each data directory (`XCAST_DATA_DIR`) has at most one primary process;
//! secondary launches forward an activation request to that primary and exit
//! without opening a second window.
use anyhow::Result;
use std::{
    path::Path,
    sync::mpsc::{sync_channel, Receiver},
    time::{Duration, Instant},
};

#[cfg(unix)]
mod unix;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(all(unix, not(target_os = "linux")))]
use unix as platform;
#[cfg(target_os = "windows")]
use windows as platform;

const QUEUE_CAPACITY: usize = 16;
const LOCAL_IO_TIMEOUT: Duration = Duration::from_secs(2);
const ACTIVATION_DEADLINE: Duration = Duration::from_secs(3);
pub const ACTIVATE_REQUEST: &[u8] = b"activate\n";
pub const ACTIVATE_REPLY: &[u8] = b"ok\n";

pub(crate) fn remaining(deadline: Instant) -> Result<Duration> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    anyhow::ensure!(!remaining.is_zero(), "Activation request timed out");
    Ok(remaining.min(LOCAL_IO_TIMEOUT))
}

pub enum Claim {
    Primary(Primary),
    Forwarded,
}

pub struct Primary {
    _platform: platform::PlatformPrimary,
    events: Receiver<()>,
}

impl Primary {
    /// Drains the queued activation events; true when at least one was pending.
    pub fn activation_pending(&self) -> bool {
        let mut pending = false;
        while self.events.try_recv().is_ok() {
            pending = true;
        }
        pending
    }
}

pub fn claim(data_dir: &Path) -> Result<Claim> {
    let (events, receiver) = sync_channel(QUEUE_CAPACITY);
    Ok(match platform::claim(data_dir, events)? {
        platform::PlatformClaim::Primary(primary) => Claim::Primary(Primary {
            _platform: primary,
            events: receiver,
        }),
        platform::PlatformClaim::Forwarded => Claim::Forwarded,
    })
}

/// Stable FNV-1a (64-bit) profile identifier for one data directory.
#[allow(dead_code)] // Used by the Linux D-Bus bus name and Windows resource names; unused on other Unix targets.
pub(crate) fn profile_id(data_dir: &Path) -> String {
    let canonical = data_dir
        .canonicalize()
        .unwrap_or_else(|_| data_dir.to_path_buf());
    let mut hash = 0xcbf29ce484222325u64;
    for byte in canonical.as_os_str().to_string_lossy().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

#[cfg(all(test, unix))]
mod tests {
    use super::{claim, profile_id, Claim};

    #[test]
    fn primary_forwards_and_releases() {
        let dir = tempfile::tempdir().unwrap();
        let primary = match claim(dir.path()).unwrap() {
            Claim::Primary(primary) => primary,
            Claim::Forwarded => panic!("first process was forwarded"),
        };
        assert!(matches!(claim(dir.path()).unwrap(), Claim::Forwarded));
        assert!(primary.activation_pending());
        assert!(!primary.activation_pending());
        drop(primary);
        assert!(matches!(claim(dir.path()).unwrap(), Claim::Primary(_)));
    }

    #[test]
    fn profiles_are_independent() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let _first = claim(first.path()).unwrap();
        assert!(matches!(claim(second.path()).unwrap(), Claim::Primary(_)));
        assert_ne!(profile_id(first.path()), profile_id(second.path()));
    }

    #[test]
    fn profile_id_is_stable_for_one_profile() {
        let dir = tempfile::tempdir().unwrap();
        let id = profile_id(dir.path());
        assert_eq!(id, profile_id(dir.path()));
        assert!(id.len() == 16 && id.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn stale_socket_file_does_not_block_primary() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("instance.sock"), b"stale").unwrap();
        assert!(matches!(claim(dir.path()).unwrap(), Claim::Primary(_)));
    }
}
