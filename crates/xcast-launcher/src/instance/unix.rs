//! Unix local single-instance lock and bounded socket activation.
use super::{remaining, ACTIVATE_REPLY, ACTIVATE_REQUEST, ACTIVATION_DEADLINE, LOCAL_IO_TIMEOUT};
use anyhow::{ensure, Context, Result};
use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    os::unix::{fs::PermissionsExt, io::AsRawFd, net::{UnixListener, UnixStream}},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender, TrySendError},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[allow(dead_code)] // Fields are read by the non-Linux Unix platform claim.
pub(crate) enum PlatformClaim {
    Primary(LocalPrimary),
    Forwarded,
}

#[allow(dead_code)] // Used as the platform primary on non-Linux Unix.
pub(crate) type PlatformPrimary = LocalPrimary;

pub(crate) enum LocalClaim {
    Primary(LocalPrimary),
    Secondary,
}

pub(crate) struct LocalPrimary {
    _lock: File,
    socket_path: PathBuf,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for LocalPrimary {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        let _ = fs::remove_file(&self.socket_path);
        // instance.lock stays on disk; the kernel flock is the authority.
    }
}

/// Claims this data directory, or reports that another process holds it.
pub(crate) fn claim_local(data_dir: &Path, events: SyncSender<()>) -> Result<LocalClaim> {
    fs::create_dir_all(data_dir).context("Create the data directory")?;
    let lock = File::create(data_dir.join("instance.lock")).context("Open the instance lock")?;
    let result = unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if result != 0 {
        let error = std::io::Error::last_os_error();
        if error.kind() == ErrorKind::WouldBlock {
            return Ok(LocalClaim::Secondary);
        }
        return Err(error).context("Lock the instance lock");
    }
    let socket_path = data_dir.join("instance.sock");
    // Only the lock holder may remove a stale socket left by a dead primary.
    let _ = fs::remove_file(&socket_path);
    let listener = UnixListener::bind(&socket_path).context("Bind the instance socket")?;
    fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600))
        .context("Restrict the instance socket")?;
    listener
        .set_nonblocking(true)
        .context("Configure the instance socket")?;
    let stop = Arc::new(AtomicBool::new(false));
    let worker = thread::spawn({
        let stop = Arc::clone(&stop);
        move || accept_loop(listener, events, stop)
    });
    Ok(LocalClaim::Primary(LocalPrimary {
        _lock: lock,
        socket_path,
        stop,
        worker: Some(worker),
    }))
}

#[allow(dead_code)] // Consumed by the desktop entry point in a later task.
pub(crate) fn activate(data_dir: &Path) -> Result<()> {
    activate_with_deadline(data_dir, Instant::now() + ACTIVATION_DEADLINE)
}

fn connect_with_deadline(
    socket_path: PathBuf,
    deadline: Instant,
    connector: impl FnOnce(PathBuf) -> std::io::Result<UnixStream> + Send + 'static,
) -> Result<UnixStream> {
    let (result, receiver) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let _ = result.send(connector(socket_path));
    });
    receiver
        .recv_timeout(remaining(deadline)?)
        .context("Connect to the primary instance timed out")?
        .context("Connect to the primary instance")
}

/// Forwards one activation request to the primary within the shared deadline.
pub(crate) fn activate_with_deadline(data_dir: &Path, deadline: Instant) -> Result<()> {
    let mut stream = connect_with_deadline(
        data_dir.join("instance.sock"),
        deadline,
        UnixStream::connect,
    )?;
    stream
        .set_read_timeout(Some(remaining(deadline)?))
        .context("Configure the activation request")?;
    stream
        .set_write_timeout(Some(remaining(deadline)?))
        .context("Configure the activation request")?;
    stream
        .write_all(ACTIVATE_REQUEST)
        .context("Send the activation request")?;
    let mut reply = [0u8; 16];
    let read = stream
        .read(&mut reply)
        .context("Read the activation reply")?;
    ensure!(&reply[..read] == ACTIVATE_REPLY, "Activation was refused");
    Ok(())
}

/// Non-Linux Unix platform claim: forward to the primary, retrying the whole
/// claim once against the same three-second deadline when activation fails.
#[allow(dead_code)] // On Linux the platform claim lives in linux.rs.
pub(crate) fn claim(data_dir: &Path, events: SyncSender<()>) -> Result<PlatformClaim> {
    let deadline = Instant::now() + ACTIVATION_DEADLINE;
    let mut retried = false;
    loop {
        match claim_local(data_dir, events.clone())? {
            LocalClaim::Primary(primary) => return Ok(PlatformClaim::Primary(primary)),
            LocalClaim::Secondary => match activate_with_deadline(data_dir, deadline) {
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

fn accept_loop(listener: UnixListener, events: SyncSender<()>, stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((mut stream, _)) => {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                handle_client(&mut stream, &events);
            }
            Err(_) => thread::sleep(Duration::from_millis(10)),
        }
    }
}

fn handle_client(stream: &mut UnixStream, events: &SyncSender<()>) {
    // BSD/macOS accept() inherits O_NONBLOCK from the non-blocking listener.
    if stream.set_nonblocking(false).is_err() {
        return;
    }
    let _ = stream.set_read_timeout(Some(LOCAL_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(LOCAL_IO_TIMEOUT));
    let mut request = [0u8; 65];
    let Ok(read) = stream.read(&mut request) else {
        return;
    };
    let reply = if &request[..read] == ACTIVATE_REQUEST {
        match events.try_send(()) {
            // A full queue coalesces this activation with a queued event.
            Ok(()) | Err(TrySendError::Full(())) => ACTIVATE_REPLY,
            Err(TrySendError::Disconnected(())) => b"error\n",
        }
    } else {
        b"error\n"
    };
    let _ = stream.write_all(reply);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::sync_channel;

    fn primary(dir: &Path) -> (LocalPrimary, std::sync::mpsc::Receiver<()>) {
        let (events, receiver) = sync_channel(16);
        match claim_local(dir, events).unwrap() {
            LocalClaim::Primary(primary) => (primary, receiver),
            LocalClaim::Secondary => panic!("first claim was secondary"),
        }
    }

    fn request(dir: &Path, payload: &[u8]) -> Vec<u8> {
        let mut stream = UnixStream::connect(dir.join("instance.sock")).unwrap();
        stream.write_all(payload).unwrap();
        let mut reply = [0u8; 16];
        let read = stream.read(&mut reply).unwrap();
        reply[..read].to_vec()
    }

    #[test]
    fn secondary_claim_forwards_activation() {
        let dir = tempfile::tempdir().unwrap();
        let (_primary, receiver) = primary(dir.path());
        let (events, _unused) = sync_channel(16);
        assert!(matches!(
            claim_local(dir.path(), events).unwrap(),
            LocalClaim::Secondary
        ));
        activate(dir.path()).unwrap();
        assert!(receiver.try_recv().is_ok());
    }

    #[test]
    fn rejects_unknown_request_without_activation() {
        let dir = tempfile::tempdir().unwrap();
        let (_primary, receiver) = primary(dir.path());
        assert_eq!(request(dir.path(), b"not-activate\n"), b"error\n");
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn rejects_oversized_request() {
        let dir = tempfile::tempdir().unwrap();
        let (_primary, receiver) = primary(dir.path());
        let mut payload = ACTIVATE_REQUEST.to_vec();
        payload.resize(65, b'a');
        assert_eq!(request(dir.path(), &payload), b"error\n");
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn full_queue_still_acknowledges() {
        let dir = tempfile::tempdir().unwrap();
        let (_primary, _receiver) = primary(dir.path());
        activate(dir.path()).unwrap();
        activate(dir.path()).unwrap();
    }

    #[test]
    fn slow_client_after_accept_still_activates() {
        let dir = tempfile::tempdir().unwrap();
        let (_primary, receiver) = primary(dir.path());
        let mut stream = UnixStream::connect(dir.path().join("instance.sock")).unwrap();
        // Give accept_loop (>10ms poll) time to accept and block in handle_client::read.
        thread::sleep(Duration::from_millis(40));
        stream.set_read_timeout(Some(LOCAL_IO_TIMEOUT)).unwrap();
        stream.set_write_timeout(Some(LOCAL_IO_TIMEOUT)).unwrap();
        stream.write_all(ACTIVATE_REQUEST).unwrap();
        let mut reply = [0u8; 16];
        let read = stream.read(&mut reply).unwrap();
        assert_eq!(&reply[..read], ACTIVATE_REPLY);
        assert!(receiver.try_recv().is_ok());
    }

    #[test]
    fn activation_times_out_within_deadline() {
        let dir = tempfile::tempdir().unwrap();
        // A listener that never replies: reads stall until the deadline.
        let _listener = UnixListener::bind(dir.path().join("instance.sock")).unwrap();
        let started = Instant::now();
        let result = activate_with_deadline(
            dir.path(),
            Instant::now() + Duration::from_millis(25),
        );
        assert!(result.is_err());
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn connect_times_out_within_deadline() {
        let dir = tempfile::tempdir().unwrap();
        let started = Instant::now();
        let result = connect_with_deadline(
            dir.path().join("instance.sock"),
            started + Duration::from_millis(50),
            |_path| {
                thread::sleep(Duration::from_millis(500));
                Err(std::io::Error::new(ErrorKind::TimedOut, "late connection"))
            },
        );
        assert!(result.is_err());
        let elapsed = started.elapsed();
        assert!(elapsed >= Duration::from_millis(40), "elapsed: {elapsed:?}");
        assert!(elapsed < Duration::from_millis(250), "elapsed: {elapsed:?}");
    }

    #[test]
    fn activation_refused_when_reply_is_not_ok() {
        let dir = tempfile::tempdir().unwrap();
        let listener = UnixListener::bind(dir.path().join("instance.sock")).unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 65];
            let _ = stream.read(&mut request);
            stream.write_all(b"error\n").unwrap();
        });
        let result = activate(dir.path());
        server.join().unwrap();
        assert!(result.is_err());
    }

    #[test]
    fn concurrent_claim_has_one_primary() {
        let dir = tempfile::tempdir().unwrap();
        let barrier = Arc::new(std::sync::Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let barrier = Arc::clone(&barrier);
                let dir = dir.path().to_path_buf();
                thread::spawn(move || {
                    let (events, _receiver) = sync_channel(16);
                    barrier.wait();
                    claim_local(&dir, events).unwrap()
                })
            })
            .collect();
        let mut primaries = 0;
        let mut secondaries = 0;
        let mut held = Vec::new();
        for handle in handles {
            match handle.join().unwrap() {
                LocalClaim::Primary(primary) => {
                    primaries += 1;
                    held.push(primary);
                }
                LocalClaim::Secondary => secondaries += 1,
            }
        }
        assert_eq!((primaries, secondaries), (1, 7));
    }
}
