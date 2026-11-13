//! Linux single-instance routing.
//!
//! D-Bus (`org.freedesktop.Application`) is preferred for activation when a
//! session bus is reachable; the Task 1 flock and Unix socket stay authoritative
//! and remain the fallback on bus-less systems.
use super::{profile_id, remaining, unix, unix::LocalClaim, ACTIVATION_DEADLINE};
use anyhow::{Context, Result};
use std::{
    collections::HashMap,
    path::Path,
    sync::mpsc::{self, SyncSender},
    thread,
    time::Instant,
};
use zbus::zvariant::OwnedValue;

const OBJECT_PATH: &str = "/cc/corrin/xcast";
const INTERFACE: &str = "org.freedesktop.Application";

pub(crate) struct PlatformPrimary {
    _local: unix::LocalPrimary,
    _dbus: Option<zbus::blocking::Connection>,
}

pub(crate) enum PlatformClaim {
    Primary(PlatformPrimary),
    Forwarded,
}

pub(crate) fn bus_name(data_dir: &Path) -> String {
    format!("cc.corrin.xcast.profile{}", profile_id(data_dir))
}

struct Activation {
    events: SyncSender<()>,
}

#[zbus::interface(name = "org.freedesktop.Application")]
impl Activation {
    fn activate(&self, _platform_data: HashMap<String, OwnedValue>) {
        let _ = self.events.try_send(());
    }
}

/// Claims this data directory: primary holds the lock and optionally serves
/// D-Bus; a secondary forwards activation over D-Bus first, then the Unix
/// socket, retrying the whole claim once against one shared deadline.
pub(crate) fn claim(data_dir: &Path, events: SyncSender<()>) -> Result<PlatformClaim> {
    let deadline = Instant::now() + ACTIVATION_DEADLINE;
    let mut retried = false;
    loop {
        match unix::claim_local(data_dir, events.clone())? {
            LocalClaim::Primary(local) => {
                let dbus = match serve_dbus(data_dir, events.clone()) {
                    Ok(connection) => Some(connection),
                    Err(error) => {
                        eprintln!(
                            "xcast: D-Bus activation unavailable ({error:#}); \
                             continuing with the local lock and socket only"
                        );
                        None
                    }
                };
                return Ok(PlatformClaim::Primary(PlatformPrimary {
                    _local: local,
                    _dbus: dbus,
                }));
            }
            LocalClaim::Secondary => match forward_to_primary(data_dir, deadline) {
                Ok(()) => return Ok(PlatformClaim::Forwarded),
                Err(error) if !retried => {
                    let _ = error;
                    retried = true;
                }
                Err(error) => return Err(error),
            },
        }
    }
}

fn serve_dbus(data_dir: &Path, events: SyncSender<()>) -> Result<zbus::blocking::Connection> {
    let connection = zbus::blocking::connection::Builder::session()?
        .serve_at(OBJECT_PATH, Activation { events })?
        .build()?;
    // Errors unless this connection becomes the primary owner.
    connection
        .request_name(bus_name(data_dir))
        .context("Request the activation bus name")?;
    Ok(connection)
}

fn forward_to_primary(data_dir: &Path, deadline: Instant) -> Result<()> {
    forward_activation(
        || activate_via_dbus(data_dir, deadline),
        || unix::activate_with_deadline(data_dir, deadline),
    )
}

fn forward_activation(
    dbus: impl FnOnce() -> Result<()>,
    unix: impl FnOnce() -> Result<()>,
) -> Result<()> {
    match dbus() {
        Ok(()) => Ok(()),
        Err(dbus_error) => unix().map_err(|unix_error| {
            anyhow::anyhow!(
                "D-Bus activation failed: {dbus_error}; Unix activation failed: {unix_error}"
            )
        }),
    }
}

/// Runs the blocking D-Bus call on a worker thread so a stuck bus connection
/// still respects the shared activation deadline.
fn activate_via_dbus(data_dir: &Path, deadline: Instant) -> Result<()> {
    let (result, receiver) = mpsc::sync_channel::<Result<(), String>>(1);
    let name = bus_name(data_dir);
    thread::spawn(move || {
        let _ = result.send(dbus_activate(&name).map_err(|error| format!("{error:#}")));
    });
    receiver
        .recv_timeout(remaining(deadline)?)
        .context("D-Bus activation timed out")?
        .map_err(anyhow::Error::msg)
}

fn dbus_activate(name: &str) -> Result<()> {
    let connection =
        zbus::blocking::Connection::session().context("Connect to the session bus")?;
    let proxy = zbus::blocking::Proxy::new(&connection, name, OBJECT_PATH, INTERFACE)
        .context("Create the activation proxy")?;
    let _: () = proxy
        .call("Activate", &(HashMap::<String, OwnedValue>::new(),))
        .context("Call Activate on the primary instance")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dbus_name_is_profile_specific() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        assert!(bus_name(first.path()).starts_with("cc.corrin.xcast.profile"));
        assert_ne!(bus_name(first.path()), bus_name(second.path()));
    }

    #[test]
    fn dbus_failure_uses_unix_fallback() {
        let unix_calls = std::cell::Cell::new(0);
        let result = forward_activation(
            || Err(anyhow::anyhow!("no session bus")),
            || {
                unix_calls.set(unix_calls.get() + 1);
                Ok(())
            },
        );
        assert!(result.is_ok());
        assert_eq!(unix_calls.get(), 1);
    }

    #[test]
    fn both_failures_report_both_routes() {
        let result = forward_activation(
            || Err(anyhow::anyhow!("no session bus")),
            || Err(anyhow::anyhow!("no socket")),
        );
        let message = format!("{:#}", result.unwrap_err());
        assert!(message.contains("no session bus"));
        assert!(message.contains("no socket"));
    }

    #[test]
    fn dbus_success_skips_unix_fallback() {
        let unix_calls = std::cell::Cell::new(0);
        let result = forward_activation(
            || Ok(()),
            || {
                unix_calls.set(unix_calls.get() + 1);
                Ok(())
            },
        );
        assert!(result.is_ok());
        assert_eq!(unix_calls.get(), 0);
    }
}
