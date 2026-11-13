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
    sync::{
        mpsc::{self, SyncSender},
        Arc,
    },
    thread,
    time::Instant,
};
use zbus::zvariant::OwnedValue;

const OBJECT_PATH: &str = "/cc/corrin/xcast";
const INTERFACE: &str = "org.freedesktop.Application";

pub(crate) struct PlatformPrimary<Dbus = zbus::blocking::Connection> {
    _local: unix::LocalPrimary,
    _dbus: Option<Dbus>,
}

pub(crate) enum PlatformClaim<Dbus = zbus::blocking::Connection> {
    Primary(PlatformPrimary<Dbus>),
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
    claim_with(data_dir, events, serve_dbus)
}

fn claim_with<Dbus: Send + 'static>(
    data_dir: &Path,
    events: SyncSender<()>,
    serve: impl Fn(&Path, SyncSender<()>) -> Result<Dbus> + Send + Sync + 'static,
) -> Result<PlatformClaim<Dbus>> {
    let serve = Arc::new(serve);
    let deadline = Instant::now() + ACTIVATION_DEADLINE;
    let mut retried = false;
    loop {
        match unix::claim_local(data_dir, events.clone())? {
            LocalClaim::Primary(local) => {
                let dbus = bounded_setup(deadline, {
                    let serve = Arc::clone(&serve);
                    let data_dir = data_dir.to_path_buf();
                    let events = events.clone();
                    move || serve(&data_dir, events)
                });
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

/// Runs blocking D-Bus setup on one worker thread so a stuck bus daemon
/// cannot stall local GUI startup past the shared activation deadline; any
/// failure or timeout leaves the flock+socket primary fully operational.
/// On timeout the worker may linger detached until the daemon answers; the
/// connection it eventually builds is dropped when the send fails.
fn bounded_setup<Dbus: Send + 'static>(
    deadline: Instant,
    setup: impl FnOnce() -> Result<Dbus> + Send + 'static,
) -> Option<Dbus> {
    let (result, receiver) = mpsc::sync_channel::<Result<Dbus, String>>(1);
    thread::spawn(move || {
        let _ = result.send(setup().map_err(|error| format!("{error:#}")));
    });
    let wait = match remaining(deadline) {
        Ok(wait) => wait,
        Err(_) => {
            eprintln!(
                "xcast: D-Bus setup exceeded the activation deadline; \
                 continuing with the local lock and socket only"
            );
            return None;
        }
    };
    match receiver.recv_timeout(wait) {
        Ok(Ok(connection)) => Some(connection),
        Ok(Err(error)) => {
            eprintln!(
                "xcast: D-Bus activation unavailable ({error}); \
                 continuing with the local lock and socket only"
            );
            None
        }
        Err(_) => {
            eprintln!(
                "xcast: D-Bus setup exceeded the activation deadline; \
                 continuing with the local lock and socket only"
            );
            None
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
    use std::time::Duration;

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

    #[test]
    fn dbus_setup_timeout_keeps_local_primary() {
        let dir = tempfile::tempdir().unwrap();
        let (events, _receiver) = mpsc::sync_channel(16);
        let started = Instant::now();
        let claim = claim_with(dir.path(), events, |_data_dir, _events| -> Result<&'static str> {
            // A stuck daemon never answers; the deadline must still free startup.
            thread::sleep(Duration::from_secs(30));
            Ok("connected")
        })
        .unwrap();
        assert!(started.elapsed() < ACTIVATION_DEADLINE);
        let primary = match claim {
            PlatformClaim::Primary(primary) => {
                assert!(primary._dbus.is_none());
                primary
            }
            PlatformClaim::Forwarded => panic!("first claim was forwarded"),
        };
        // The local flock+socket primary still owns the profile while alive.
        let (events, _receiver) = mpsc::sync_channel(16);
        assert!(matches!(
            unix::claim_local(dir.path(), events).unwrap(),
            LocalClaim::Secondary
        ));
        drop(primary);
    }

    #[test]
    fn dbus_setup_success_keeps_connection() {
        let dir = tempfile::tempdir().unwrap();
        let (events, _receiver) = mpsc::sync_channel(16);
        let claim =
            claim_with(dir.path(), events, |_data_dir, _events| -> Result<&'static str> {
                Ok("connected")
            })
            .unwrap();
        match claim {
            PlatformClaim::Primary(primary) => assert_eq!(primary._dbus, Some("connected")),
            PlatformClaim::Forwarded => panic!("first claim was forwarded"),
        }
    }
}
