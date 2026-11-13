# Single-Instance Activation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make each Windows/Linux `xcast-launcher` data directory own one GUI process, with later launches activating the existing window without changing its state.

**Architecture:** A small library module returns either a primary guard or a forwarded result. Linux always holds `flock` and serves a Unix socket, preferring D-Bus activation when a session bus is available; Windows holds a named mutex and serves a current-user named pipe. The existing GPUI loop drains and coalesces activation events through the global-shortcut restore path.

**Tech Stack:** Rust 1.99.1, `anyhow`, `libc`, `windows-sys` 0.61, existing locked `zbus` 5.19 blocking API, GPUI 0.2.2, Python 3, Xvfb, xdotool, `dbus-run-session`.

## Global Constraints

- Preserve the current query, selection, and unsaved form state on every activation.
- `--list-apps` never claims the GUI instance.
- One primary per `XCAST_DATA_DIR`; distinct data directories remain independent.
- Activation failure exits the secondary nonzero and never opens another window.
- Use FNV-1a 64-bit resource names, a 16-entry activation queue, two-second local I/O timeouts, and a three-second secondary activation deadline.
- Activation messages contain no query, form, credential, or document data.
- Keep `Cargo.lock` compatibility and use `--locked`; do not run workspace-wide formatting.
- Wayland single-instance behavior is required, but foreground activation remains compositor-dependent.
- Do not claim real Windows desktop focus or Wayland activation acceptance from CI/Xvfb.
- Update `docs/compatibility.md` and the cross-platform documentation with actual behavior and verification limits.

---

## File Structure

- Create `crates/xcast-launcher/src/instance/mod.rs`: public `claim` API, event queue, resource-name hashing, platform dispatch.
- Create `crates/xcast-launcher/src/instance/unix.rs`: `flock`, Unix socket listener, bounded protocol, stale-socket recovery.
- Create `crates/xcast-launcher/src/instance/linux.rs`: optional D-Bus primary service and preferred secondary activation.
- Create `crates/xcast-launcher/src/instance/windows.rs`: named mutex, current-user named pipe, bounded activation protocol.
- Modify `crates/xcast-launcher/src/lib.rs`: expose the `instance` module to the binary.
- Modify `crates/xcast-launcher/src/main.rs`: claim before `Store::open`, retain the primary guard, drain activation beside global-hotkey events.
- Modify `crates/xcast-launcher/Cargo.toml` and `Cargo.lock`: direct platform dependencies only.
- Create `scripts/acceptance/single-instance-linux.py`: real second-process, focus, state-preservation, profile-isolation, and restart checks.
- Modify `.github/workflows/desktop.yml`: install D-Bus test tooling and run both Linux activation routes.
- Modify `docs/cross-platform.md`, `docs/compatibility.md`, and `docs/remaining-tasks.md`: replace the old limitation with implemented behavior and remaining native limits.
- Create `docs/evidence/2026-11-13-single-instance-activation/README.md`: exact verification commands, outputs, CI links, and unverified native scenarios.

### Task 1: Public instance API and Unix local activation

**Files:**
- Create: `crates/xcast-launcher/src/instance/mod.rs`
- Create: `crates/xcast-launcher/src/instance/unix.rs`
- Create: `crates/xcast-launcher/src/instance/linux.rs`
- Modify: `crates/xcast-launcher/src/lib.rs`
- Modify: `crates/xcast-launcher/Cargo.toml`
- Modify: `Cargo.lock`

**Interfaces:**
- Produces:
  - `pub fn claim(data_dir: &Path) -> anyhow::Result<Claim>`
  - `pub enum Claim { Primary(Primary), Forwarded }`
  - `impl Primary { pub fn activation_pending(&self) -> bool }`
  - Unix-internal `claim_local(data_dir, sender) -> Result<LocalClaim>`, `activate(data_dir) -> Result<()>`, and `activate_with_deadline(data_dir, deadline) -> Result<()>`
  - Non-Linux Unix `type PlatformPrimary = LocalPrimary`; Linux retains `LocalPrimary` plus its optional D-Bus connection.
- Later tasks consume `Claim` and `activation_pending`; Linux wraps the Unix local implementation with D-Bus.

- [ ] **Step 1: Add failing API and Unix lifecycle tests**

In `instance/mod.rs`, define the public signatures without a working implementation and add tests for stable profile naming and queue draining. In `unix.rs`, add tests equivalent to:

```rust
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
```

Also add a stale-socket test that writes a regular file at `instance.sock` before the first claim and expects that claim to become primary.

- [ ] **Step 2: Run the focused tests and confirm the missing-module failure**

Run:

```bash
cargo test --locked -p xcast-launcher instance:: -- --nocapture
```

Expected: FAIL because `instance` and its platform implementations do not exist.

- [ ] **Step 3: Define the public API and resource names**

Export `pub mod instance;` from `lib.rs`. Implement this public shape in `instance/mod.rs`:

```rust
use anyhow::Result;
use std::{
    path::Path,
    sync::mpsc::{sync_channel, Receiver},
    time::{Duration, Instant},
};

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
        platform::PlatformClaim::Primary(primary) => {
            Claim::Primary(Primary { _platform: primary, events: receiver })
        }
        platform::PlatformClaim::Forwarded => Claim::Forwarded,
    })
}

pub(crate) fn profile_id(data_dir: &Path) -> String {
    let canonical = data_dir.canonicalize().unwrap_or_else(|_| data_dir.to_path_buf());
    let mut hash = 0xcbf29ce484222325u64;
    for byte in canonical.as_os_str().to_string_lossy().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}
```

Use `#[cfg(unix)] mod unix;`, `#[cfg(target_os = "linux")] mod linux;`, and `#[cfg(target_os = "windows")] mod windows;`. Set `platform` to `linux` on Linux, `unix` on other Unix targets, and `windows` on Windows. Each selected platform module exposes the same internal shape:

```rust
pub(crate) enum PlatformClaim {
    Primary(PlatformPrimary),
    Forwarded,
}

pub(crate) fn claim(data_dir: &Path, events: SyncSender<()>) -> Result<PlatformClaim>;
```

Add `libc = "0.2"` only for Unix and keep the existing locked version.

- [ ] **Step 4: Implement Unix locking and bounded socket activation**

Implement these Unix-internal types and functions:

```rust
pub(crate) enum LocalClaim {
    Primary(LocalPrimary),
    Secondary,
}

pub(crate) struct LocalPrimary {
    _lock: std::fs::File,
    socket_path: PathBuf,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

pub(crate) fn claim_local(
    data_dir: &Path,
    events: SyncSender<()>,
) -> Result<LocalClaim>;

pub(crate) fn activate(data_dir: &Path) -> Result<()> {
    activate_with_deadline(data_dir, Instant::now() + ACTIVATION_DEADLINE)
}

pub(crate) fn activate_with_deadline(data_dir: &Path, deadline: Instant) -> Result<()>;
```

`claim_local` creates the data directory, opens `instance.lock`, and calls `libc::flock(fd, LOCK_EX | LOCK_NB)`. A successful claimant removes only `instance.sock`, binds a new `UnixListener`, sets `0600`, and starts one nonblocking accept loop. A `WouldBlock` lock result returns `LocalClaim::Secondary`; other lock errors are fatal.

The accept loop sleeps 10 ms when idle and handles one client at a time with two-second read/write deadlines. Read at most 65 bytes, accept exactly `b"activate\n"`, return `b"ok\n"` only after `try_send(())` or a full queue (which coalesces with an existing event), and return `b"error\n"` for every other request. Unknown input, disconnects, and timeouts must not stop the listener.

`activate` creates one three-second deadline and delegates to `activate_with_deadline`. The latter connects, writes `activate\n`, reads at most 16 bytes, and requires exactly `ok\n`; each connect/read/write wait uses `remaining(deadline)`, capped at two seconds. A unit test passes `Instant::now() + Duration::from_millis(25)` to verify the timeout without slowing the suite.

For non-Linux Unix, platform `claim` creates one three-second deadline before its first attempt and maps a local secondary to `Forwarded` only after `unix::activate_with_deadline` succeeds. Retry the complete claim once with the same deadline if activation fails. For this task, `linux.rs` may temporarily use the same local-only behavior so the crate remains buildable.

On `LocalPrimary::drop`, set the stop flag, wake the nonblocking accept loop, join the worker, and remove the socket path. Do not unlink `instance.lock`; the kernel lock is the authority.

- [ ] **Step 5: Add malformed-input, timeout, and concurrent-claim tests**

Add Unix tests that:

```rust
#[test]
fn rejects_unknown_request_without_activation() {
    // Start a LocalPrimary with a sync_channel(16), connect to instance.sock,
    // write b"not-activate\n", assert the reply is b"error\n", and assert
    // that the receiver remains empty.
}

#[test]
fn concurrent_claim_has_one_primary() {
    // Start eight threads behind one Barrier. Each calls claim_local with its
    // own sender. Assert exactly one LocalClaim::Primary and seven Secondaries.
}
```

Add an oversized 65-byte request case and a timeout test using the factored short deadline. Keep every test profile in its own `tempfile::tempdir()`; do not mutate global environment variables.

- [ ] **Step 6: Run Unix tests and package checks**

Run:

```bash
cargo test --locked -p xcast-launcher instance:: -- --nocapture
cargo test --locked -p xcast-core -p xcast-launcher
cargo clippy --locked -p xcast-launcher --all-targets -- -D warnings
```

Expected: all PASS on macOS; Linux still uses the temporary local-only route until Task 2.

- [ ] **Step 7: Commit the local activation foundation**

```bash
git add crates/xcast-launcher/src/instance crates/xcast-launcher/src/lib.rs crates/xcast-launcher/Cargo.toml Cargo.lock
git commit -m "feat: add local single-instance activation"
```

### Task 2: Linux D-Bus activation with local fallback

**Files:**
- Modify: `crates/xcast-launcher/src/instance/linux.rs`
- Modify: `crates/xcast-launcher/src/instance/unix.rs`
- Modify: `crates/xcast-launcher/src/instance/mod.rs`
- Modify: `crates/xcast-launcher/Cargo.toml`
- Modify: `Cargo.lock`

**Interfaces:**
- Consumes: Unix `claim_local`, `LocalClaim`, `LocalPrimary`, and `activate` from Task 1.
- Produces: platform `claim(data_dir, SyncSender<()>) -> Result<PlatformClaim>` with D-Bus preferred and Unix socket fallback; `pub(crate) fn bus_name(data_dir: &Path) -> String` for tests.

- [ ] **Step 1: Add failing D-Bus naming and fallback tests**

Add tests for exact resource names and route selection:

```rust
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
```

Use this injectable helper so fallback logic is testable without changing process-wide bus environment variables:

```rust
fn forward_activation(
    dbus: impl FnOnce() -> Result<()>,
    unix: impl FnOnce() -> Result<()>,
) -> Result<()> {
    match dbus() {
        Ok(()) => Ok(()),
        Err(dbus_error) => unix().map_err(|unix_error| {
            anyhow::anyhow!("D-Bus activation failed: {dbus_error}; Unix activation failed: {unix_error}")
        }),
    }
}
```

- [ ] **Step 2: Run the Linux tests to establish failure**

On Linux run:

```bash
cargo test --locked -p xcast-launcher instance::linux -- --nocapture
```

Expected: FAIL because `bus_name` and `forward_activation` are not implemented.

- [ ] **Step 3: Implement the D-Bus primary service**

Add Linux-only `zbus = "5.19"` using the already locked 5.19.0 package and its default `blocking-api` feature. Implement:

```rust
struct Activation {
    events: SyncSender<()>,
}

#[zbus::interface(name = "org.freedesktop.Application")]
impl Activation {
    fn activate(&self, _platform_data: HashMap<String, OwnedValue>) {
        let _ = self.events.try_send(());
    }
}
```

Build a blocking session connection with:

```rust
let connection = zbus::blocking::Connection::Builder::session()?
    .serve_at("/cc/corrin/xcast", Activation { events })?
    .build()?;
connection.request_name(bus_name(data_dir))?;
```

Retain both guards explicitly:

```rust
pub(crate) struct PlatformPrimary {
    _local: unix::LocalPrimary,
    _dbus: Option<zbus::blocking::Connection>,
}
```

D-Bus connection, service registration, and name acquisition run in one worker with a three-second overall setup deadline. Setup failure or timeout is logged and leaves the Task 1 lock/socket primary fully operational with `_dbus: None`; it never prevents local GUI startup. Add injected success and timeout tests that keep the local primary guard alive and verify a second local claim is secondary.

- [ ] **Step 4: Implement preferred D-Bus forwarding and retry**

`bus_name` returns `cc.corrin.xcast.profile<FNV-1a-hex>`. A secondary creates a session connection and blocking proxy for that destination, `/cc/corrin/xcast`, and `org.freedesktop.Application`, then calls `Activate` with `HashMap::<String, OwnedValue>::new()`.

Create `let deadline = Instant::now() + ACTIVATION_DEADLINE` before the first claim attempt. Run the blocking secondary D-Bus call on one worker thread and wait on its result channel using `remaining(deadline)`. Convert errors to owned messages before crossing the channel. If D-Bus fails, call Unix `activate_with_deadline(data_dir, deadline)` once; it receives only the time left, not a new three-second budget. If both fail, retry the whole primary/secondary claim once with the same deadline. After a second failure return an error containing both route failures. Never convert a forwarding error into `PlatformClaim::Primary` while the original lock remains held.

- [ ] **Step 5: Run Linux tests and strict checks**

On Linux run:

```bash
cargo test --locked -p xcast-launcher instance:: -- --nocapture
cargo test --locked -p xcast-core -p xcast-launcher
cargo clippy --locked -p xcast-launcher --all-targets -- -D warnings
```

Expected: PASS, including invalid-bus fallback and the existing Unix tests.

- [ ] **Step 6: Commit D-Bus support**

```bash
git add crates/xcast-launcher/src/instance crates/xcast-launcher/Cargo.toml Cargo.lock
git commit -m "feat: activate Linux launcher over D-Bus"
```

### Task 3: Windows named mutex and current-user pipe

**Files:**
- Create or modify: `crates/xcast-launcher/src/instance/windows.rs`
- Modify: `crates/xcast-launcher/Cargo.toml`
- Modify: `Cargo.lock`

**Interfaces:**
- Produces the same platform `claim(data_dir, SyncSender<()>) -> Result<PlatformClaim>` and retained `PlatformPrimary` consumed by `instance/mod.rs`.

- [ ] **Step 1: Add failing Windows lifecycle and protocol tests**

Add `#[cfg(all(test, target_os = "windows"))]` tests mirroring the Unix public behavior:

```rust
#[test]
fn windows_primary_forwards_and_releases() {
    let dir = tempfile::tempdir().unwrap();
    let primary = match claim(dir.path()).unwrap() {
        Claim::Primary(primary) => primary,
        Claim::Forwarded => panic!("first process was forwarded"),
    };
    assert!(matches!(claim(dir.path()).unwrap(), Claim::Forwarded));
    assert!(primary.activation_pending());
    drop(primary);
    assert!(matches!(claim(dir.path()).unwrap(), Claim::Primary(_)));
}

#[test]
fn windows_rejects_unknown_pipe_request() {
    let dir = tempfile::tempdir().unwrap();
    let primary = match claim(dir.path()).unwrap() {
        Claim::Primary(primary) => primary,
        Claim::Forwarded => panic!("first process was forwarded"),
    };
    let mut pipe = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(pipe_name(dir.path()))
        .unwrap();
    use std::io::{Read, Write};
    pipe.write_all(b"not-activate\n").unwrap();
    let mut reply = [0; 6];
    pipe.read_exact(&mut reply).unwrap();
    assert_eq!(&reply, b"error\n");
    assert!(!primary.activation_pending());
}
```

Add separate-profile and concurrent-claim tests. Use the exact same `activate\n`/`ok\n`/`error\n` protocol as Unix.

- [ ] **Step 2: Run Windows tests and confirm failure**

On a Windows development host or `windows-latest` CI run:

```powershell
cargo test --locked -p xcast-launcher instance:: -- --nocapture
```

Expected: FAIL because the Windows platform module is not implemented. Do not claim this command ran on macOS.

- [ ] **Step 3: Implement mutex ownership and pipe security**

Extend `windows-sys` 0.61 features with the exact APIs used for `CreateMutexW`, `CreateNamedPipeW`, pipe/file I/O, events, security conversion, and handle closing. Create `Local\cc.corrin.xcast.<profile>` with `CreateMutexW`; a null handle is fatal and `GetLastError() == ERROR_ALREADY_EXISTS` selects secondary behavior.

Implement `pub(crate) fn pipe_name(data_dir: &Path) -> String` as `\\.\pipe\cc.corrin.xcast.<profile>`, then create that pipe as a one-instance duplex byte pipe with 64-byte input/output buffers. Build a security descriptor from SDDL `D:P(A;;GA;;;OW)` using `ConvertStringSecurityDescriptorToSecurityDescriptorW`, pass it through `SECURITY_ATTRIBUTES`, and free it with `LocalFree` after pipe creation. Retain the mutex and stop flag in `PlatformPrimary`.

- [ ] **Step 4: Implement bounded pipe accept and forwarding**

The primary accept thread uses `ConnectNamedPipe`. After each client, call `DisconnectNamedPipe` before reusing the instance. On drop, set the stop flag and connect to the pipe locally to wake the accept thread; the accept loop checks the stop flag immediately after every connection, then joins and closes both handles.

For reads, poll `PeekNamedPipe` every 10 ms using `remaining(deadline)`, then read at most 65 bytes. Require exactly `activate\n`; send `ok\n` after enqueue/coalescing and `error\n` otherwise. Writes are limited to these small fixed replies and the pipe's 64-byte buffer.

Create one three-second deadline before the first claim attempt. The secondary passes `remaining(deadline)` to `WaitNamedPipeW`, opens the pipe read/write, sends `activate\n`, and polls for a reply with the same deadline, requiring `ok\n`. Retry the entire claim once after a failed secondary handoff using that original deadline; a final failure returns an error and cannot open a window.

- [ ] **Step 5: Run Windows tests and CI checks**

On Windows run:

```powershell
cargo test --locked -p xcast-launcher instance:: -- --nocapture
cargo test --locked -p xcast-core -p xcast-launcher
cargo clippy --locked -p xcast-launcher --all-targets -- -D warnings
cargo build --locked --release -p xcast-launcher
```

Expected: PASS. Record that package tests do not prove desktop foreground restoration.

- [ ] **Step 6: Commit Windows support**

```bash
git add crates/xcast-launcher/src/instance/windows.rs crates/xcast-launcher/Cargo.toml Cargo.lock
git commit -m "feat: add Windows single-instance activation"
```

### Task 4: GPUI startup and activation integration

**Files:**
- Modify: `crates/xcast-launcher/src/main.rs:725-805`
- Modify: `crates/xcast-launcher/src/instance/mod.rs`

**Interfaces:**
- Consumes: `xcast_launcher::instance::{claim, Claim}` and `Primary::activation_pending()`.
- Produces: one shared `activate_launcher` GUI helper used by global shortcut and forwarded activation.

- [ ] **Step 1: Add the startup handoff assertion to the acceptance test**

Create `scripts/acceptance/single-instance-linux.py` with a `start(profile)` helper that launches the real binary under an isolated `XCAST_DATA_DIR` and returns the process plus its single visible window ID. Add the first scenario:

```python
second = subprocess.run([str(BINARY)], env=env, capture_output=True, text=True, timeout=10)
assert second.returncode == 0, second.stderr
assert windows_for(primary.pid) == [primary_window]
assert_focused(primary_window)
```

Run it before wiring `main.rs` and expect the second process to remain alive as a second GUI until the 10-second timeout or produce two windows.

- [ ] **Step 2: Claim before opening storage and return on forwarding**

In `main.rs`, keep `--list-apps` ahead of the claim. Change the imports to include `anyhow::Context` and `std::path::Path`. Resolve the data directory once and add:

```rust
let data_dir = default_db_path().parent().map(Path::to_path_buf)
    .context("XCast data directory is missing")?;
let primary = match xcast_launcher::instance::claim(&data_dir)? {
    Claim::Primary(primary) => primary,
    Claim::Forwarded => return Ok(()),
};
let store = Store::open(&default_db_path())?;
```

Move `primary` into the existing `cx.spawn` loop so its locks, listeners, and D-Bus registration remain alive until the window loop exits.

- [ ] **Step 3: Share one activation path with the global shortcut**

Extract the existing lines into a helper with the concrete GPUI types already used by `Launcher`:

```rust
fn activate_launcher(this: &mut Launcher, window: &mut Window, cx: &mut Context<Launcher>) {
    window.activate_window();
    window.focus(&this.editor.as_ref().map_or_else(
        || this.input.focus_handle(cx),
        |editor| editor.title.focus_handle(cx),
    ));
}
```

Inside the 100 ms `handle.update`, use one coalesced boolean:

```rust
let mut activate = primary.activation_pending();
while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
    if event.state == HotKeyState::Pressed {
        activate = true;
    }
}
if activate {
    activate_launcher(this, window, cx);
}
```

Do not call `refresh`, reset the editor, clear input, or alter selection.

- [ ] **Step 4: Run the focused acceptance scenario**

Run:

```bash
cargo build --locked -p xcast-launcher
xvfb-run -a python3 scripts/acceptance/single-instance-linux.py target/debug/xcast-launcher
```

Expected: second exit `0`, one window for that profile, and restored focus. The initial test must have failed before the `main.rs` change.

- [ ] **Step 5: Commit GUI integration and the initial acceptance**

```bash
git add crates/xcast-launcher/src/main.rs crates/xcast-launcher/src/instance/mod.rs scripts/acceptance/single-instance-linux.py
git commit -m "feat: restore launcher on second launch"
```

### Task 5: Full Linux behavior matrix and CI

**Files:**
- Modify: `scripts/acceptance/single-instance-linux.py`
- Modify: `.github/workflows/desktop.yml`

**Interfaces:**
- Consumes: the real launcher GUI and both activation routes from Tasks 1–4.
- Produces: a repeatable acceptance command for D-Bus and no-bus modes.

- [ ] **Step 1: Add search-state preservation assertions**

Install a fixture Desktop Entry whose name ends in `StateProbe` and whose executable writes a marker. Start the primary, type `State`, move focus to a second isolated-profile XCast window, then run a second process for the first profile. After focus returns, type `Probe` and press Return. Assert the fixture marker appears, proving the original `State` query survived activation.

- [ ] **Step 2: Add unsaved-form preservation assertions**

Open Ctrl+N, enter title `Draft` and body `Body`, move focus away, and launch the same profile again. After activation, type `Suffix` into the still-focused body and save with Ctrl+Return. Query the isolated SQLite database and assert:

```python
assert query("SELECT title,target FROM entries") == [("Draft", "BodySuffix")]
assert query("SELECT count(*) FROM entries") == [(1,)]
```

This fails if activation opens a new form, clears the body, or changes focus to the title.

- [ ] **Step 3: Add profile-isolation and restart assertions**

Keep the second isolated-profile process alive throughout the checks above and assert each PID owns exactly one visible XCast window. Terminate both primaries, wait for process exit, and restart the first profile. Assert startup succeeds and its single window appears, proving lock/listener cleanup.

- [ ] **Step 4: Assert the D-Bus route is genuinely active**

Accept `--require-dbus`. In that mode compute the same FNV-1a 64-bit profile ID in Python and use `gdbus call --session` to query `org.freedesktop.DBus.NameHasOwner` for `cc.corrin.xcast.profile<hex>`; assert the returned boolean is true before second-launch checks.

In fallback mode set `DBUS_SESSION_BUS_ADDRESS` to `unix:path=<temporary-root>/missing-bus`, ensuring no listener exists. Run all state and lifecycle checks in both modes.

- [ ] **Step 5: Run both real acceptance routes locally**

Install `dbus`/`dbus-x11` when the host lacks `dbus-run-session`, then run:

```bash
cargo build --locked --release -p xcast-launcher
xvfb-run -a python3 scripts/acceptance/single-instance-linux.py target/release/xcast-launcher
dbus-run-session -- xvfb-run -a python3 scripts/acceptance/single-instance-linux.py --require-dbus target/release/xcast-launcher
```

Expected: both PASS. Keep any X11/window-manager limitation in the output and evidence; do not broaden this to Wayland or physical GPU acceptance.

- [ ] **Step 6: Add both routes to desktop CI**

Add `dbus` and `dbus-x11` to the Ubuntu dependency installation and add:

```yaml
      - name: Check Linux single-instance activation without D-Bus
        if: runner.os == 'Linux'
        run: xvfb-run -a python3 scripts/acceptance/single-instance-linux.py target/release/xcast-launcher
      - name: Check Linux single-instance activation over D-Bus
        if: runner.os == 'Linux'
        run: dbus-run-session -- xvfb-run -a python3 scripts/acceptance/single-instance-linux.py --require-dbus target/release/xcast-launcher
```

Run the existing `cross-platform-linux.py` check unchanged as a regression gate.

- [ ] **Step 7: Commit acceptance and CI coverage**

```bash
git add scripts/acceptance/single-instance-linux.py .github/workflows/desktop.yml
git commit -m "test: verify Linux single-instance activation"
```

### Task 6: Documentation and final verification

**Files:**
- Modify: `docs/cross-platform.md`
- Modify: `docs/compatibility.md`
- Modify: `docs/remaining-tasks.md`
- Create: `docs/evidence/2026-11-13-single-instance-activation/README.md`

**Interfaces:**
- Consumes: actual outputs from Tasks 1–5; no new runtime interfaces.

- [ ] **Step 1: Update behavior documentation**

Replace “no single-instance activation” with the implemented per-data-directory behavior. Document D-Bus preference, Unix fallback, Windows named objects, state preservation, second-process exit behavior, `--list-apps` independence, and the three-second failure boundary. Keep Wayland and real Windows focus explicitly unverified until native acceptance exists.

- [ ] **Step 2: Record actual evidence**

In the evidence README, paste exact commands and summarized outputs for package tests, strict clippy, release build, both Linux acceptance routes, the existing Linux regression, Windows CI, and macOS CI. Include commit IDs and CI URLs only after the runs finish. State explicitly what was not tested; do not copy historical test counts as current results.

- [ ] **Step 3: Run the complete touched-package verification**

Run on macOS:

```bash
cargo test --locked -p xcast-core -p xcast-launcher -p xcast-desktop
cargo clippy --locked -p xcast-launcher --all-targets -- -D warnings
cargo build --locked --release -p xcast-launcher
git diff --check
```

Run on Linux CI or an equivalent supported host:

```bash
cargo test --locked -p xcast-core -p xcast-launcher
cargo clippy --locked -p xcast-launcher --all-targets -- -D warnings
cargo build --locked --release -p xcast-launcher
xvfb-run -a python3 scripts/acceptance/cross-platform-linux.py target/release/xcast-launcher
xvfb-run -a python3 scripts/acceptance/single-instance-linux.py target/release/xcast-launcher
dbus-run-session -- xvfb-run -a python3 scripts/acceptance/single-instance-linux.py --require-dbus target/release/xcast-launcher
```

Run Windows tests, clippy, and release build on `windows-latest`. Push only under the existing user authorization, wait for both desktop jobs and full macOS CI, and record actual links. Do not rerun superseded historical CI.

- [ ] **Step 4: Inspect the final diff and repository state**

Run:

```bash
git diff --check origin/main..HEAD
git status --short --branch
```

Expected: no whitespace errors and no unintended generated files. Leave ignored, verified artifacts alone; delete only temporary files created by this implementation that are not deliverables.

- [ ] **Step 5: Commit documentation and evidence**

```bash
git add docs/cross-platform.md docs/compatibility.md docs/remaining-tasks.md docs/evidence/2026-11-13-single-instance-activation/README.md
git commit -m "docs: record single-instance activation acceptance"
```

Push under the existing authorization if the final code commits have not already been pushed, then confirm `main`, `origin/main`, and `github/main` identify the intended final commit.
