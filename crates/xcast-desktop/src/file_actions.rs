//! Serialized preview ownership keeps filesystem and child-process waits off the UI thread.
use std::{path::PathBuf, sync::{mpsc, Arc, Mutex}};

use crate::extension::QuickLook;

#[derive(Clone, Copy)]
pub enum FileAction { Open, Reveal }

fn command(program: &std::path::Path, action: FileAction, path: &std::path::Path) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    if matches!(action, FileAction::Reveal) { command.arg("-R"); }
    command.arg(path);
    command
}

fn checked_command(mut command: std::process::Command) -> Result<(), String> {
    let output = command.output().map_err(|error| error.to_string())?;
    if output.status.success() { return Ok(()); }
    let message = String::from_utf8_lossy(&output.stderr);
    let message = message.trim();
    if message.is_empty() { Err(format!("command exited with {}", output.status)) }
    else { Err(message.to_owned()) }
}

pub fn perform(action: FileAction, path: &std::path::Path) -> Result<(), String> {
    checked_command(command(std::path::Path::new("/usr/bin/open"), action, path))
}

enum Request {
    Toggle(PathBuf, u64, mpsc::Sender<Result<(), String>>),
    Close,
}

pub struct Preview {
    tx: mpsc::SyncSender<Request>,
    generation: Arc<Mutex<u64>>,
}

impl Preview {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::sync_channel(1);
        let generation = Arc::new(Mutex::new(0));
        let guard = generation.clone();
        std::thread::spawn(move || run(rx, guard, QuickLook::default()));
        Self { tx, generation }
    }

    pub fn toggle(&self, path: PathBuf) -> Result<mpsc::Receiver<Result<(), String>>, String> {
        let mut generation = self.generation.lock().unwrap();
        let expected = generation.wrapping_add(1);
        let (tx, rx) = mpsc::channel();
        self.tx.try_send(Request::Toggle(path, expected, tx)).map_err(|error| match error {
            mpsc::TrySendError::Full(_) => "Quick Look is busy; try again".to_owned(),
            mpsc::TrySendError::Disconnected(_) => "Quick Look worker unavailable".to_owned(),
        })?;
        *generation = expected;
        Ok(rx)
    }

    pub fn close(&self) {
        let mut generation = self.generation.lock().unwrap();
        *generation = generation.wrapping_add(1);
        let _ = self.tx.try_send(Request::Close);
    }
}

trait Backend {
    fn toggle(&mut self, path: &std::path::Path, active: &dyn Fn() -> bool) -> Result<(), String>;
    fn close(&mut self);
    fn poll(&mut self) -> Option<Result<(), String>> { Some(Ok(())) }
}

impl Backend for QuickLook {
    fn toggle(&mut self, path: &std::path::Path, active: &dyn Fn() -> bool) -> Result<(), String> {
        QuickLook::toggle_guarded(self, path, active).map_err(|error| format!("{error:#}"))
    }
    fn close(&mut self) { let _ = QuickLook::close(self); }
    fn poll(&mut self) -> Option<Result<(), String>> {
        QuickLook::poll(self).map(|result| result.map_err(|error| format!("{error:#}")))
    }
}

fn run(rx: mpsc::Receiver<Request>, guard: Arc<Mutex<u64>>, mut preview: impl Backend) {
    let mut current: Option<(u64, mpsc::Sender<Result<(), String>>)> = None;
    loop {
        match rx.recv_timeout(std::time::Duration::from_millis(100)) {
            Ok(Request::Close) => { current = None; preview.close(); }
            Ok(Request::Toggle(path, expected, reply)) => {
                current = None;
                if *guard.lock().unwrap() != expected { preview.close(); continue; }
                let result = preview.toggle(&path, &|| *guard.lock().unwrap() == expected);
                if *guard.lock().unwrap() != expected { preview.close(); }
                else if result.is_ok() {
                    let _ = reply.send(Ok(()));
                    current = Some((expected, reply));
                } else { let _ = reply.send(result); }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if let Some((expected, reply)) = current.as_ref() {
            if *guard.lock().unwrap() != *expected {
                current = None;
                preview.close();
            } else if let Some(result) = preview.poll() {
                if let Err(error) = result { let _ = reply.send(Err(error)); }
                current = None;
            }
        }
    }
}

impl Drop for Preview {
    fn drop(&mut self) { self.close(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn file_commands_preserve_paths_and_report_nonzero_exit() {
        let path = std::path::Path::new("/tmp/a file");
        let open = command(std::path::Path::new("/usr/bin/open"), FileAction::Open, path);
        assert_eq!(open.get_args().collect::<Vec<_>>(), vec![path.as_os_str()]);
        let reveal = command(std::path::Path::new("/usr/bin/open"), FileAction::Reveal, path);
        assert_eq!(reveal.get_args().collect::<Vec<_>>(), vec![std::ffi::OsStr::new("-R"), path.as_os_str()]);
        let mut failure = std::process::Command::new("/bin/sh");
        failure.args(["-c", "printf 'access denied' >&2; exit 1"]);
        assert_eq!(checked_command(failure).unwrap_err(), "access denied");
    }

    #[test]
    fn reports_folder_and_missing_file_errors_without_blocking_caller() {
        let directory = tempfile::tempdir().unwrap();
        let preview = Preview::new();
        let result = preview.toggle(directory.path().to_owned()).unwrap();
        assert!(result.recv_timeout(Duration::from_secs(3)).unwrap().unwrap_err().contains("existing files only"));
        let result = preview.toggle(directory.path().join("missing")).unwrap();
        assert!(result.recv_timeout(Duration::from_secs(3)).unwrap().is_err());
        preview.close();
    }
    #[test]
    fn reports_monitor_failure_after_request_is_accepted() {
        struct Failing;
        impl Backend for Failing {
            fn toggle(&mut self, _: &std::path::Path, _: &dyn Fn() -> bool) -> Result<(), String> { Ok(()) }
            fn close(&mut self) {}
            fn poll(&mut self) -> Option<Result<(), String>> { Some(Err("monitor failed".into())) }
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let generation = Arc::new(Mutex::new(0));
        let worker_generation = generation.clone();
        let worker = std::thread::spawn(move || run(rx, worker_generation, Failing));
        let preview = Preview { tx, generation };
        let reply = preview.toggle(PathBuf::from("/fixture")).unwrap();
        assert!(reply.recv_timeout(Duration::from_secs(3)).unwrap().is_ok());
        assert_eq!(reply.recv_timeout(Duration::from_secs(3)).unwrap().unwrap_err(), "monitor failed");
        drop(preview);
        worker.join().unwrap();
    }

    #[test]
    fn rejected_request_does_not_cancel_accepted_queued_request() {
        struct Blocking { started: mpsc::Sender<PathBuf>, release: mpsc::Receiver<()> }
        impl Backend for Blocking {
            fn toggle(&mut self, path: &std::path::Path, active: &dyn Fn() -> bool) -> Result<(), String> {
                self.started.send(path.to_owned()).unwrap();
                if path == std::path::Path::new("/first") { self.release.recv().unwrap(); }
                if active() { Ok(()) } else { Err("cancelled".into()) }
            }
            fn close(&mut self) {}
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let (started, started_rx) = mpsc::channel();
        let (release, release_rx) = mpsc::channel();
        let generation = Arc::new(Mutex::new(0));
        let worker_generation = generation.clone();
        let worker = std::thread::spawn(move || run(rx, worker_generation, Blocking { started, release: release_rx }));
        let preview = Preview { tx, generation };
        let first = preview.toggle(PathBuf::from("/first")).unwrap();
        assert_eq!(started_rx.recv_timeout(Duration::from_secs(3)).unwrap(), PathBuf::from("/first"));
        let queued = preview.toggle(PathBuf::from("/queued")).unwrap();
        let accepted_generation = *preview.generation.lock().unwrap();
        assert!(preview.toggle(PathBuf::from("/overflow")).unwrap_err().contains("busy"));
        assert_eq!(*preview.generation.lock().unwrap(), accepted_generation);
        release.send(()).unwrap();
        assert!(first.recv_timeout(Duration::from_secs(3)).is_err());
        assert_eq!(started_rx.recv_timeout(Duration::from_secs(3)).unwrap(), PathBuf::from("/queued"));
        assert!(queued.recv_timeout(Duration::from_secs(3)).unwrap().is_ok());
        drop(preview);
        worker.join().unwrap();
    }

    #[test]
    fn invalidation_closes_a_preview_even_if_its_open_was_in_flight() {
        struct Blocking { started: mpsc::Sender<()>, release: mpsc::Receiver<()>, closed: mpsc::Sender<()> }
        impl Backend for Blocking {
            fn toggle(&mut self, _: &std::path::Path, active: &dyn Fn() -> bool) -> Result<(), String> {
                self.started.send(()).unwrap();
                self.release.recv().unwrap();
                assert!(!active(), "cancelled work must not spawn");
                Ok(())
            }
            fn close(&mut self) { let _ = self.closed.send(()); }
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let (started, started_rx) = mpsc::channel();
        let (release, release_rx) = mpsc::channel();
        let (closed, closed_rx) = mpsc::channel();
        let generation = Arc::new(Mutex::new(0));
        let worker_generation = generation.clone();
        let worker = std::thread::spawn(move || run(rx, worker_generation, Blocking { started, release: release_rx, closed }));
        let preview = Preview { tx, generation };
        let reply = preview.toggle(PathBuf::from("/fixture")).unwrap();
        started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let pending = preview.toggle(PathBuf::from("/pending")).unwrap();
        assert!(preview.toggle(PathBuf::from("/overflow")).unwrap_err().contains("busy"));
        preview.close();
        release.send(()).unwrap();
        closed_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(reply.recv_timeout(Duration::from_secs(3)).is_err());
        assert!(pending.recv_timeout(Duration::from_secs(3)).is_err());
        drop(preview);
        worker.join().unwrap();
    }

}
