//! Linux single-instance routing.
//!
//! Task 1 uses the Unix local lock and socket only; Task 2 wraps this with
//! D-Bus activation for desktops that support it.
use super::unix::{self, LocalPrimary};
use anyhow::Result;
use std::{path::Path, sync::mpsc::SyncSender};

pub(crate) struct PlatformPrimary {
    #[allow(dead_code)] // Task 2 adds the optional D-Bus connection here.
    local: LocalPrimary,
}

pub(crate) enum PlatformClaim {
    Primary(PlatformPrimary),
    Forwarded,
}

pub(crate) fn claim(data_dir: &Path, events: SyncSender<()>) -> Result<PlatformClaim> {
    Ok(match unix::claim(data_dir, events)? {
        unix::PlatformClaim::Primary(local) => PlatformClaim::Primary(PlatformPrimary { local }),
        unix::PlatformClaim::Forwarded => PlatformClaim::Forwarded,
    })
}
