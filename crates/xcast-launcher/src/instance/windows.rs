//! Windows single-instance routing.
//!
//! A `Local\` named mutex owns each profile; the primary serves a
//! current-user-only named pipe (`D:P(A;;GA;;;OW)` SDDL) and secondaries
//! forward activation through it within one shared three-second deadline.
use super::{
    profile_id, remaining, ACTIVATE_REPLY, ACTIVATE_REQUEST, ACTIVATION_DEADLINE, LOCAL_IO_TIMEOUT,
};
use anyhow::{ensure, Context, Result};
use std::{
    fs::OpenOptions,
    io::{Error as IoError, Read, Write},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{SyncSender, TrySendError},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, GetLastError, LocalFree, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND,
        ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE,
    },
    Security::{
        Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
    },
    Storage::FileSystem::{ReadFile, WriteFile, PIPE_ACCESS_DUPLEX},
    System::{
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PeekNamedPipe, WaitNamedPipeW,
            PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_WAIT,
        },
        Threading::CreateMutexW,
    },
};

const POLL_INTERVAL: Duration = Duration::from_millis(10);
const MAX_REQUEST: usize = 65;
const PIPE_BUFFER_SIZE: u32 = 64;
const ERROR_REPLY: &[u8] = b"error\n";
/// Protected DACL granting GENERIC_ALL to the owner (the launching user).
const PIPE_SDDL: &str = "D:P(A;;GA;;;OW)";

pub(crate) enum PlatformClaim {
    Primary(PlatformPrimary),
    Forwarded,
}

pub(crate) struct PlatformPrimary {
    _mutex: OwnedHandle,
    _pipe: OwnedHandle,
    pipe_name: String,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for PlatformPrimary {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the blocking ConnectNamedPipe so the accept thread observes
        // the stop flag instead of waiting for the next real client.
        let wake = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.pipe_name);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        drop(wake);
        // _pipe and _mutex close after this; releasing the last mutex handle
        // frees `Local\cc.corrin.xcast.<profile>` for the next claim.
    }
}

enum PrimaryClaim {
    Primary(PlatformPrimary),
    Secondary,
}

pub(crate) fn pipe_name(data_dir: &Path) -> String {
    format!("\\\\.\\pipe\\cc.corrin.xcast.{}", profile_id(data_dir))
}

fn mutex_name(data_dir: &Path) -> String {
    format!("Local\\cc.corrin.xcast.{}", profile_id(data_dir))
}

/// Claims this data directory, or forwards activation to the primary,
/// retrying the whole claim once against one shared three-second deadline.
pub(crate) fn claim(data_dir: &Path, events: SyncSender<()>) -> Result<PlatformClaim> {
    let deadline = Instant::now() + ACTIVATION_DEADLINE;
    let mut retried = false;
    loop {
        match claim_primary(data_dir, events.clone())? {
            PrimaryClaim::Primary(primary) => return Ok(PlatformClaim::Primary(primary)),
            PrimaryClaim::Secondary => match activate_with_deadline(data_dir, deadline) {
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

fn claim_primary(data_dir: &Path, events: SyncSender<()>) -> Result<PrimaryClaim> {
    let name = wide(&mutex_name(data_dir));
    // SAFETY: `name` is a valid null-terminated UTF-16 buffer that outlives
    // the call; no security attributes and no initial-owner flag are passed.
    let mutex = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
    ensure!(
        !mutex.is_null(),
        "Create the instance mutex: {}",
        IoError::last_os_error()
    );
    // SAFETY: valid immediately after the CreateMutexW call above.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        // SAFETY: `mutex` is a live handle this process no longer needs.
        unsafe { CloseHandle(mutex) };
        return Ok(PrimaryClaim::Secondary);
    }
    let pipe = match create_pipe(data_dir) {
        Ok(pipe) => pipe,
        Err(error) => {
            // SAFETY: `mutex` is a live handle abandoned with the claim.
            unsafe { CloseHandle(mutex) };
            return Err(error);
        }
    };
    let pipe_name = pipe_name(data_dir);
    let stop = Arc::new(AtomicBool::new(false));
    let worker = thread::spawn({
        // HANDLE is a raw pointer and not Send; pass it as usize and rebuild
        // it only inside the worker. PlatformPrimary keeps the OwnedHandle
        // and joins this worker before the handle is closed.
        let pipe = pipe.as_raw_handle() as usize;
        let stop = Arc::clone(&stop);
        move || accept_loop(pipe as HANDLE, events, stop)
    });
    Ok(PrimaryClaim::Primary(PlatformPrimary {
        _mutex: unsafe { OwnedHandle::from_raw_handle(mutex) },
        _pipe: pipe,
        pipe_name,
        stop,
        worker: Some(worker),
    }))
}

/// Creates the one-instance duplex byte pipe restricted to the current user.
fn create_pipe(data_dir: &Path) -> Result<OwnedHandle> {
    let name = wide(&pipe_name(data_dir));
    let sddl = wide(PIPE_SDDL);
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: `sddl` is a valid null-terminated UTF-16 buffer; on success
    // `descriptor` is LocalAlloc memory owned by this process.
    let converted = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        )
    };
    ensure!(
        converted != 0,
        "Build the pipe security descriptor: {}",
        IoError::last_os_error()
    );
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    // SAFETY: `name` and `attributes` point at valid data for the duration of
    // the call, which copies the descriptor into the new pipe object.
    let pipe = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            1,
            PIPE_BUFFER_SIZE,
            PIPE_BUFFER_SIZE,
            0,
            &attributes,
        )
    };
    // SAFETY: `descriptor` was LocalAlloc'ed by the conversion above and is
    // no longer referenced once CreateNamedPipeW returns.
    unsafe { LocalFree(descriptor) };
    ensure!(
        pipe != INVALID_HANDLE_VALUE,
        "Create the activation pipe: {}",
        IoError::last_os_error()
    );
    // SAFETY: `pipe` is a live handle owned exclusively by this process.
    Ok(unsafe { OwnedHandle::from_raw_handle(pipe) })
}

/// Forwards one activation request to the primary within the shared deadline.
fn activate_with_deadline(data_dir: &Path, deadline: Instant) -> Result<()> {
    let name = pipe_name(data_dir);
    let wide_name = wide(&name);
    let mut pipe = loop {
        let wait = remaining(deadline)?;
        let timeout = wait.as_millis().clamp(1, u32::MAX as u128) as u32;
        // SAFETY: `wide_name` is a valid null-terminated UTF-16 buffer.
        if unsafe { WaitNamedPipeW(wide_name.as_ptr(), timeout) } == 0 {
            // SAFETY: valid immediately after the WaitNamedPipeW call above.
            let error = unsafe { GetLastError() };
            ensure!(
                error == ERROR_FILE_NOT_FOUND,
                "Wait for the primary instance: {}",
                IoError::from_raw_os_error(error as i32)
            );
            // The mutex is held but the pipe is not up yet; the primary is
            // still starting, so poll until the shared deadline expires.
            thread::sleep(POLL_INTERVAL.min(wait));
            continue;
        }
        match OpenOptions::new().read(true).write(true).open(&name) {
            Ok(pipe) => break pipe,
            // Another secondary claimed the single instance between
            // WaitNamedPipeW and the open; wait for it to free up again.
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => continue,
            Err(error) => return Err(error).context("Connect to the primary instance"),
        }
    };
    pipe.write_all(ACTIVATE_REQUEST)
        .context("Send the activation request")?;
    let mut reply = [0u8; 16];
    let mut read = 0usize;
    while read < reply.len() {
        let wait = remaining(deadline)?;
        let mut available = 0u32;
        // SAFETY: the client pipe handle is live; out-parameters are valid
        // and no buffer is peeked.
        let peeked = unsafe {
            PeekNamedPipe(
                pipe.as_raw_handle(),
                null_mut(),
                0,
                null_mut(),
                &mut available,
                null_mut(),
            )
        };
        ensure!(
            peeked != 0,
            "Poll the activation reply: {}",
            IoError::last_os_error()
        );
        if available == 0 {
            thread::sleep(POLL_INTERVAL.min(wait));
            continue;
        }
        let chunk = pipe
            .read(&mut reply[read..])
            .context("Read the activation reply")?;
        ensure!(chunk > 0, "Primary closed the activation pipe");
        read += chunk;
        if reply[..read].ends_with(b"\n") {
            break;
        }
    }
    ensure!(&reply[..read] == ACTIVATE_REPLY, "Activation was refused");
    Ok(())
}

fn accept_loop(pipe: HANDLE, events: SyncSender<()>, stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::SeqCst) {
        // SAFETY: `pipe` is the live server handle owned by PlatformPrimary,
        // which joins this thread before closing it; blocking mode passes no
        // overlapped structure.
        let connected = unsafe { ConnectNamedPipe(pipe, null_mut()) };
        if connected == 0 {
            // SAFETY: valid immediately after the ConnectNamedPipe call above.
            let error = unsafe { GetLastError() };
            if error == ERROR_NO_DATA {
                // The client connected and closed before we accepted; reset
                // the instance and keep listening for the next one.
                // SAFETY: `pipe` is still live; disconnect before reuse.
                unsafe { DisconnectNamedPipe(pipe) };
                continue;
            }
            // The client connected between CreateNamedPipeW and this call.
            if error != ERROR_PIPE_CONNECTED {
                break;
            }
        }
        if stop.load(Ordering::SeqCst) {
            break;
        }
        handle_client(pipe, &events);
        // SAFETY: `pipe` is still live; disconnect before reuse.
        unsafe { DisconnectNamedPipe(pipe) };
    }
}

/// Reads at most `MAX_REQUEST` bytes, answers `ok\n` only for `activate\n`.
fn handle_client(pipe: HANDLE, events: &SyncSender<()>) {
    let deadline = Instant::now() + LOCAL_IO_TIMEOUT;
    let mut request = [0u8; MAX_REQUEST];
    let mut read = 0usize;
    while read < MAX_REQUEST {
        let Ok(wait) = remaining(deadline) else {
            return;
        };
        let mut available = 0u32;
        // SAFETY: `pipe` is the connected server handle; no buffer is peeked.
        let peeked =
            unsafe { PeekNamedPipe(pipe, null_mut(), 0, null_mut(), &mut available, null_mut()) };
        if peeked == 0 {
            return;
        }
        if available == 0 {
            thread::sleep(POLL_INTERVAL.min(wait));
            continue;
        }
        let mut chunk = 0u32;
        // SAFETY: `pipe` is live; the request slice has MAX_REQUEST - read
        // spare bytes and ReadFile reports how many it wrote into `chunk`.
        let read_ok = unsafe {
            ReadFile(
                pipe,
                request[read..].as_mut_ptr(),
                (MAX_REQUEST - read) as u32,
                &mut chunk,
                null_mut(),
            )
        };
        if read_ok == 0 || chunk == 0 {
            return;
        }
        read += chunk as usize;
        if request[..read].ends_with(b"\n") {
            break;
        }
    }
    let reply: &[u8] = if &request[..read] == ACTIVATE_REQUEST {
        match events.try_send(()) {
            // A full queue coalesces this activation with a queued event.
            Ok(()) | Err(TrySendError::Full(())) => ACTIVATE_REPLY,
            Err(TrySendError::Disconnected(())) => ERROR_REPLY,
        }
    } else {
        ERROR_REPLY
    };
    let mut written = 0u32;
    // SAFETY: `pipe` is live and the reply outlives the call; replies are at
    // most six bytes, within the 64-byte pipe buffer.
    unsafe {
        WriteFile(
            pipe,
            reply.as_ptr(),
            reply.len() as u32,
            &mut written,
            null_mut(),
        )
    };
    // Deliver the reply before DisconnectNamedPipe, which discards data the
    // client has not read yet (observed as client-side error 233). Wait,
    // bounded by the local I/O budget, for the peer to close after reading;
    // FlushFileBuffers would be unbounded when a client never reads, so poll
    // for the peer close instead and cut the client off at the deadline.
    while let Ok(wait) = remaining(deadline) {
        // SAFETY: `pipe` is live; a failed peek means the peer has closed.
        let peer_open =
            unsafe { PeekNamedPipe(pipe, null_mut(), 0, null_mut(), null_mut(), null_mut()) };
        if peer_open == 0 {
            break;
        }
        thread::sleep(POLL_INTERVAL.min(wait));
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::{claim, Claim};
    use std::sync::mpsc::sync_channel;

    fn claim_platform(dir: &Path) -> (PlatformPrimary, std::sync::mpsc::Receiver<()>) {
        let (events, receiver) = sync_channel(16);
        match super::claim(dir, events).unwrap() {
            PlatformClaim::Primary(primary) => (primary, receiver),
            PlatformClaim::Forwarded => panic!("first claim was forwarded"),
        }
    }

    fn assert_forwarded(result: Result<Claim>) {
        match result {
            Ok(Claim::Forwarded) => {}
            Ok(Claim::Primary(_)) => panic!("secondary claim became primary"),
            Err(error) => panic!("secondary activation failed: {error:#}"),
        }
    }

    #[test]
    fn windows_primary_forwards_and_releases() {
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
    fn windows_rejects_unknown_pipe_request() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().canonicalize().unwrap();
        let primary = match claim(&profile).unwrap() {
            Claim::Primary(primary) => primary,
            Claim::Forwarded => panic!("first process was forwarded"),
        };
        let mut pipe = OpenOptions::new()
            .read(true)
            .write(true)
            .open(pipe_name(&profile))
            .unwrap();
        pipe.write_all(b"not-activate\n").unwrap();
        let mut reply = [0; 6];
        pipe.read_exact(&mut reply)
            .context("Read the unknown-request reply")
            .unwrap();
        assert_eq!(&reply, b"error\n");
        assert!(!primary.activation_pending());
    }

    #[test]
    fn windows_rejects_oversized_pipe_request() {
        let dir = tempfile::tempdir().unwrap();
        let (_primary, receiver) = claim_platform(dir.path());
        let mut payload = ACTIVATE_REQUEST.to_vec();
        payload.resize(65, b'a');
        let mut pipe = OpenOptions::new()
            .read(true)
            .write(true)
            .open(pipe_name(dir.path()))
            .unwrap();
        pipe.write_all(&payload).unwrap();
        let mut reply = [0; 6];
        pipe.read_exact(&mut reply).unwrap();
        assert_eq!(&reply, b"error\n");
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn windows_profiles_are_independent() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let _first = claim(first.path()).unwrap();
        assert!(matches!(claim(second.path()).unwrap(), Claim::Primary(_)));
        assert_ne!(pipe_name(first.path()), pipe_name(second.path()));
        assert_ne!(mutex_name(first.path()), mutex_name(second.path()));
    }

    #[test]
    fn windows_resource_names_are_profile_scoped() {
        let dir = tempfile::tempdir().unwrap();
        let profile = profile_id(dir.path());
        assert_eq!(
            pipe_name(dir.path()),
            format!("\\\\.\\pipe\\cc.corrin.xcast.{profile}")
        );
        assert_eq!(
            mutex_name(dir.path()),
            format!("Local\\cc.corrin.xcast.{profile}")
        );
    }

    #[test]
    fn windows_vanished_client_does_not_block_activation() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().canonicalize().unwrap();
        let (_primary, receiver) = claim_platform(&profile);
        // A client that connects and closes without writing must not stop the
        // listener (ERROR_NO_DATA on accept, or a failed peek in handle_client).
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(pipe_name(&profile))
            .unwrap();
        // claim waits via WaitNamedPipeW, so no PIPE_BUSY race with the server
        // resetting the instance after the vanished client.
        assert_forwarded(claim(&profile));
        assert!(receiver.try_recv().is_ok());
    }

    #[test]
    fn windows_busy_instance_is_awaited_within_deadline() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().canonicalize().unwrap();
        let (_primary, receiver) = claim_platform(&profile);
        // Occupy the single pipe instance without writing; the server drops
        // it after LOCAL_IO_TIMEOUT while the secondary keeps waiting.
        let _busy = OpenOptions::new()
            .read(true)
            .write(true)
            .open(pipe_name(&profile))
            .unwrap();
        let path = profile;
        let started = Instant::now();
        let forwarded = thread::spawn(move || claim(&path).unwrap());
        assert_forwarded(forwarded.join().unwrap());
        assert!(started.elapsed() < ACTIVATION_DEADLINE + Duration::from_secs(1));
        assert!(receiver.try_recv().is_ok());
    }

    #[test]
    fn windows_concurrent_claim_has_one_primary() {
        let dir = tempfile::tempdir().unwrap();
        let barrier = Arc::new(std::sync::Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let barrier = Arc::clone(&barrier);
                let dir = dir.path().to_path_buf();
                thread::spawn(move || {
                    barrier.wait();
                    claim(&dir).unwrap()
                })
            })
            .collect();
        let mut primaries = 0;
        let mut forwarded = 0;
        let mut held = Vec::new();
        for handle in handles {
            match handle.join().unwrap() {
                Claim::Primary(primary) => {
                    primaries += 1;
                    held.push(primary);
                }
                Claim::Forwarded => forwarded += 1,
            }
        }
        assert_eq!((primaries, forwarded), (1, 7));
        for primary in held.drain(..) {
            assert!(primary.activation_pending());
        }
    }
}
