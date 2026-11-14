# Single-instance activation evidence — 2026-11-13

This record covers per-data-directory activation for the separate
`xcast-launcher` GUI. Runtime and acceptance results below apply to final
implementation HEAD `4348b99001812d70ccbc9da7a3e1887e9be3b1d3`; the
documentation commit follows that implementation without changing runtime code.

## Delivered behavior and boundaries

- Each `XCAST_DATA_DIR` has one GUI primary. A same-profile secondary forwards
  activation and exits `0` only after the primary accepts it. Delivery failure
  is an error and nonzero exit, never a second-window fallback. Different data
  directories remain independent, and `--list-apps` does not claim the GUI.
- Activation preserves query, selection and unsaved form contents. Root search
  regains input focus; an open form retains its current title/body field focus.
  The global shortcut uses the same activation path.
- Linux always holds `instance.lock` with `flock` and serves the mode-0600
  `instance.sock`. Profile-scoped D-Bus `org.freedesktop.Application` activation
  is preferred when available, with the local socket as fallback. Primary D-Bus
  connection/service/name setup is bounded too; failure or timeout leaves the
  local primary usable rather than blocking GUI startup.
- Windows uses a per-profile `Local\` named mutex and a current-user-only named
  pipe. Secondary delivery, including one claim/delivery retry, has a
  three-second overall deadline. Individual local socket/pipe I/O waits are
  capped at two seconds. The protocol carries only bounded activation messages,
  not user content or credentials.

## Final Windows and Linux CI

[Desktop run 43546379188](https://github.com/qjx12388/xcast/actions/runs/43546379188)
completed successfully at final implementation HEAD `4348b99001812d70ccbc9da7a3e1887e9be3b1d3`.
Both matrix jobs passed package tests, strict launcher clippy, release build,
packaging and artifact upload. The links below contain the actual step logs.

### Ubuntu 24.04 x86_64

Job: [132298571117](https://github.com/qjx12388/xcast/actions/runs/43546379188/job/132298571117).

```sh
cargo test --locked -p xcast-core -p xcast-launcher
```

Passed: 58 `xcast-core`, 24 launcher library and 14 launcher GUI-helper tests;
no failures. The 24 library tests include the Linux D-Bus fallback, bounded
primary setup and shared-deadline cases, clean nested-directory claiming,
relative/canonical path identity, and the bounded Unix connect regression.

```sh
cargo clippy --locked -p xcast-launcher --all-targets -- -D warnings
cargo build --locked --release -p xcast-launcher
```

Both steps passed. Only existing transitive future-incompatibility notices
appeared; there were no test, clippy, or build failures.

The existing Linux regression remained enabled and passed:

```sh
xvfb-run -a python3 scripts/acceptance/cross-platform-linux.py target/release/xcast-launcher
```

```text
PASS: nonblank rendered content/X11 create/save/search/favorite/restart/edit/delete confirmation/calculator clipboard/native application launch/hotkey input
PASS: per-user Linux installer and GIO launch with spaces, $, %, backslash and quotes in HOME
```

The no-D-Bus route forced `DBUS_SESSION_BUS_ADDRESS` to a missing socket, so the
same real-window scenarios had to use `flock` plus the Unix socket:

```sh
xvfb-run -a python3 scripts/acceptance/single-instance-linux.py target/release/xcast-launcher
```

```text
PASS: isolated profiles own exactly one window each
PASS: search text survived activation (State + Probe launched the fixture)
PASS: unsaved form kept body focus and content across activation
PASS: restart after shutdown reclaims the profile (lock/listener released)
```

The D-Bus route ran inside a real owned session bus. `NameHasOwner` independently
confirmed the profile-specific bus name before and after restart. Before every
secondary activation, the runner idempotently unlinked that profile's
`instance.sock`, so a Unix-socket fallback could not make the scenario pass:

```sh
dbus-run-session -- xvfb-run -a python3 scripts/acceptance/single-instance-linux.py --require-dbus target/release/xcast-launcher
```

```text
PASS: primary owns its D-Bus activation name
PASS: isolated profiles own exactly one window each
PASS: search text survived activation (State + Probe launched the fixture)
PASS: unsaved form kept body focus and content across activation
PASS: restart after shutdown reclaims the profile (lock/listener released)
```

Both single-instance routes also asserted that the secondary process exited `0`
and that the primary retained exactly one existing window. The form scenario
saved exactly `Draft` / `BodySuffix`, proving activation neither cleared the
unsaved body nor moved focus back to the title.

### Windows latest x86_64

Job: [132298570682](https://github.com/qjx12388/xcast/actions/runs/43546379188/job/132298570682).

```sh
cargo test --locked -p xcast-core -p xcast-launcher
```

Passed: 58 `xcast-core`, 13 launcher library and 14 launcher GUI-helper tests;
no failures. The library run includes the real Windows named-mutex/named-pipe
tests for forwarding/release, malformed and oversized requests, independent
profiles, vanished and busy clients, concurrent claims, and clean or relative
profile-path identity.

```sh
cargo clippy --locked -p xcast-launcher --all-targets -- -D warnings
cargo build --locked --release -p xcast-launcher
```

Both steps passed. Windows portable packaging and artifact upload then passed.
These are unsigned development artifacts, not signed releases.

## Final macOS CI

[CI run 43546379182](https://github.com/qjx12388/xcast/actions/runs/43546379182)
completed successfully on the same final implementation HEAD
`4348b99001812d70ccbc9da7a3e1887e9be3b1d3`, branch
`feature/single-instance-activation`. Its [test job 132298570705](https://github.com/qjx12388/xcast/actions/runs/43546379182/job/132298570705)
passed all configured steps:

```sh
cargo test --workspace
cargo clippy --workspace
npm test
```

The workspace tests passed with 58 core, 278 desktop, 18 launcher library,
14 launcher GUI-helper and 9 server tests. Workspace clippy passed with the
repository's existing warnings (this CI command is not `-D warnings`). Node
reported 254 tests, 254 passed and 0 failed. This is the actual final branch
result, not a historical run.

## Final local Linux verification

The main-session offline Linux check used locked dependencies and passed:

```sh
cargo test --locked -p xcast-core -p xcast-launcher
```

```text
58 core passed; 0 failed
24 launcher library passed; 0 failed
14 launcher GUI-helper passed; 0 failed
```

## Final local macOS verification

Host: macOS ARM64, Rust 1.99.1, locked dependencies. The combined package command
was run first:

```sh
cargo test --locked -p xcast-core -p xcast-launcher -p xcast-desktop
```

It exited `101` on the known, unrelated baseline failure
`file_icon::tests::unlaunched_app_replaces_placeholder_and_refreshes_changed_icon`.
The actual results were 58 core passed and 277 desktop passed / 1 failed. The
panic remained at `crates/xcast-desktop/src/file_icon.rs:136` with
`[234, 51, 36, 255]`. Cargo stopped after that desktop target and did not run the
launcher test targets in this combined invocation. That test was not modified.

To distinguish the touched core/launcher result from the existing desktop
failure, the following separate command was run and exited `0`:

```sh
cargo test --locked -p xcast-core -p xcast-launcher
```

```text
58 core passed; 0 failed
18 launcher library passed; 0 failed
14 launcher GUI-helper passed; 0 failed
```

The remaining brief checks passed locally:

```sh
cargo clippy --locked -p xcast-launcher --all-targets -- -D warnings
```

Exited `0` with no clippy warnings. Only existing `block` /
`proc-macro-error2` future-incompatibility notices appeared.

```sh
cargo build --locked --release -p xcast-launcher
```

Exited `0`.

## Final review fixes covered by these results

- The public claim creates and canonicalizes the profile directory before platform
  dispatch, keeping clean nested-directory and relative/absolute path identity stable.
- Unix secondary connection establishment shares the activation deadline through
  a worker/result channel; existing read/write bounds remain unchanged.
- The required-D-Bus acceptance disables the Unix socket fallback before every
  secondary activation, and its idempotent cleanup passed all three activations.
- Windows claim/activation failures show a native `MessageBoxW` error before
  returning nonzero; package CI compiles this path but does not assess dialog UX.

## Not accepted by these checks

- No real Windows desktop foreground/focus acceptance was performed. Windows CI
  proves the native mutex/pipe implementation and build, not window-manager or
  user-session behavior.
- Ubuntu used real X11 under Xvfb without a window manager. No Wayland
  compositor/xdg-activation acceptance or physical-GPU claim is made.
- Physical keyboard layouts, real IME and assistive technology were not tested.
- The local macOS GUI was not retested in this documentation pass, and the known
  desktop `file_icon` baseline failure remains open by explicit user direction.
- Portable artifact upload is not clean-machine installation, code signing or a
  production release.
