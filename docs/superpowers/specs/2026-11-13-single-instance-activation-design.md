# Single-instance activation for Windows and Linux

Date: 2026-11-13
Status: Approved design, pending implementation

## Goal

Make the Windows/Linux `xcast-launcher` GUI a single-instance application per
`XCAST_DATA_DIR`. Launching it again must activate the existing window and
preserve its current query, selection, and unsaved form state. The second
process must exit successfully after the primary accepts the activation request.

This is the first of three separately designed and verified desktop projects.
Native application icons and local AI conversations follow; they are not part
of this implementation. Tray and autostart integration are also out of scope.

## Requirements

- GUI startup claims one instance for the current data directory before opening
  SQLite or a window.
- `--list-apps` remains an independent diagnostic command and does not claim
  the GUI instance.
- A second launch never clears or replaces the primary window's state.
- Different data directories remain independent so acceptance tests and
  intentional isolated profiles can run concurrently.
- Failure to deliver an activation request produces a visible error and a
  nonzero second-process exit; it never falls back to opening another window.
- The activation channel carries no query, form, credential, or document data.
- Wayland retains its platform boundary: single-instance behavior is required,
  but raising the window depends on compositor support for xdg-activation.

## Architecture

Add an `instance` module to the `xcast-launcher` library. It owns the native
registration or lock, the local activation listener, and a bounded event sender.
The GUI consumes activation events through the existing 100 ms window update
loop and uses the same `activate_window()` and input-focus path as the global
shortcut.

A stable FNV-1a 64-bit hash of the canonical data-directory path names the
native resources. The hash reduces name collisions and is not a security
boundary. Native resource names must remain valid when the path contains
spaces, shell characters, percent signs, or non-ASCII text.

### Linux: D-Bus first, local lock and socket always available

Use the existing locked `zbus` 5.19 dependency as a direct Linux dependency.
The primary holds an exclusive nonblocking `flock` on `instance.lock` for its
entire lifetime. It also listens on a current-user-only Unix socket,
`instance.sock`, regardless of D-Bus availability. These two local mechanisms
are the authoritative uniqueness and fallback activation path, including when
the D-Bus connection disappears after startup.

When a session bus is available, the primary additionally requests a
profile-specific well-known name derived from `cc.corrin.xcast` and the data
directory hash. It exposes `org.freedesktop.Application` at
`/cc/corrin/xcast`; `Activate` accepts an empty platform-data dictionary and
queues one activation event. D-Bus is the preferred activation route in a
normal desktop session. Primary connection, service registration, and name
acquisition share a three-second setup deadline. If setup times out or fails,
the primary continues with the local lock and socket instead of blocking GUI
startup.

A second process first fails to acquire the same `flock`. It calls the primary's
D-Bus `Activate` method when the profile-specific name has an owner. If D-Bus
is unavailable, the name has disappeared, or activation delivery fails, it uses
the Unix socket. If both routes fail, it reports the error and exits nonzero.
It never tries to become primary while the original primary still holds the
lock.

The primary removes a stale socket only after acquiring `instance.lock`, so two
starting processes cannot both delete and bind the endpoint. Socket permissions
are `0600`; activation messages and replies have bounded read/write timeouts.

### Windows: named mutex and named pipe

The primary creates a per-profile named mutex in the current session and holds
it for its lifetime. `ERROR_ALREADY_EXISTS` identifies a secondary process.
The primary also creates a per-profile named pipe restricted to the current
user. The secondary connects to that pipe and sends the same bounded activation
message used by the Unix fallback.

A primary that cannot create its pipe releases the mutex and exits with an
error. A secondary waits briefly for the primary's startup listener, then
reports a bounded activation error rather than opening another window. Windows
kernel object lifetime handles process crashes without stale lock files.

## Activation flow

1. Parse arguments. Return `--list-apps` output without claiming an instance.
2. Resolve the data directory and claim the primary or secondary role.
3. For a primary, start the local listener before opening SQLite and the window.
   Queue activation notifications until the GPUI window is ready.
4. For a secondary, deliver one activation request over D-Bus when available,
   otherwise over the platform-local channel. Exit `0` only after the primary
   confirms that the request entered its activation queue.
5. In the primary GUI, coalesce repeated activation notifications and call
   `window.activate_window()`. For root search, focus the search input; for an
   open form, retain the currently focused title/body field without forcing a
   focus change. Global shortcuts use the same path. Do not modify the current
   model, query, selection, focus, or form.

The activation queue holds at most 16 notifications. Repeated requests may
coalesce while an activation is already pending. The D-Bus, socket, and pipe
implementations do not accept arbitrary commands or user content.

## Errors and lifecycle

- Unknown, oversized, or malformed local messages are rejected without an
  activation event.
- One bad client or timed-out request does not terminate the primary listener.
- Socket and pipe reads/writes time out after two seconds. Secondary activation
  delivery, including startup handoff retries, has a three-second overall
  deadline.
- If the primary exits between detection and delivery, the secondary retries
  the claim once. It opens a new window only after acquiring the primary lock
  itself.
- Normal shutdown drops the instance guard, releases native registrations and
  locks, and removes the Unix socket. Crash recovery relies on D-Bus/kernel
  object lifetime and `flock`; only the socket pathname needs stale cleanup.
- A later D-Bus disconnection does not weaken uniqueness because the primary
  continues to hold `flock` and serve the Unix socket.
- Raw OS errors may remain untranslated, consistent with the existing launcher.

## Tests and acceptance

### Automated package tests

Run on the supported CI platforms with locked dependencies:

- Primary/secondary activation round trip for each native implementation.
- Concurrent claims cannot produce two primaries for one data directory.
- Different data directories produce independent resources.
- Primary drop permits a later claim; abnormal endpoint remnants are recovered.
- D-Bus-unavailable startup uses the local listener without losing activation.
- Invalid verbs, oversized messages, disconnects, and timeouts are bounded and
  do not emit activation events.
- Resource names remain stable, valid, and distinct for special-character and
  non-ASCII paths.
- Windows CI exercises the mutex/named-pipe implementation; this is not a claim
  of real Windows desktop focus acceptance.

### Linux behavior acceptance

Extend `scripts/acceptance/cross-platform-linux.py` or add a focused runner
using the same isolated real executable and temporary data directories.

Run the second-launch scenario twice: once inside an owned D-Bus session and
once without a session bus. For each route:

1. Start the primary and create distinguishable search and unsaved-form state.
2. Move focus away from XCast and launch a second process with the same data
   directory.
3. Assert that the second exits `0` within the deadline, exactly one XCast
   window remains, the existing window receives activation, and the prior
   search/form state is intact.
4. Assert that a process with a different data directory remains an independent
   primary.
5. Terminate the primary and verify that a later launch can become primary.

Record the X11/window-manager limits explicitly. Wayland compositor activation
and real Windows focus require separate native acceptance and are not inferred
from package tests or Xvfb.

### Verification and documentation

Before completion, run the touched package tests, strict launcher clippy, the
release build, and the desktop CI workflow. Update `docs/cross-platform.md`,
`docs/compatibility.md`, `docs/remaining-tasks.md`, and a dated evidence file
with actual commands, results, and remaining native acceptance limits.
