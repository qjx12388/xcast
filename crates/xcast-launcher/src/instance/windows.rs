//! Windows single-instance routing is implemented in a later task.
use anyhow::Result;
use std::{path::Path, sync::mpsc::SyncSender};

pub(crate) struct PlatformPrimary;

pub(crate) enum PlatformClaim {
    Primary(PlatformPrimary),
    Forwarded,
}

pub(crate) fn claim(_data_dir: &Path, _events: SyncSender<()>) -> Result<PlatformClaim> {
    anyhow::bail!("Single-instance activation is not implemented on Windows yet")
}
