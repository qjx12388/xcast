# Cross-platform desktop preview verification — 2026-11-12

This evidence applies to the separate `xcast-launcher` entry, not complete
Windows/Linux parity with the macOS client. See [scope](../../cross-platform.md).

## Local automated checks

Rust 1.99.1, locked dependency versions:

| Environment | Check | Result |
| --- | --- | --- |
| macOS ARM64 | `cargo test --locked -p xcast-core -p xcast-launcher -p xcast-desktop` | 58 core + 4 launcher library + 14 launcher GUI helper + 278 existing desktop tests passed |
| macOS ARM64 | `cargo clippy --locked -p xcast-launcher --all-targets -- -D warnings` | Passed; upstream future-incompatibility notices remain |
| macOS ARM64 | Native preview build/window | Opened; local application catalog populated; input/IME acceptance not claimed |
| Debian 12 ARM64 Docker | `cargo build --offline --locked -p xcast-launcher` | Passed |
| Debian 12 ARM64 Docker | `cargo test --offline --locked -p xcast-core -p xcast-launcher` | 58 + 4 + 14 passed |
| Debian 12 ARM64 Docker | `cargo clippy --offline --locked -p xcast-launcher --all-targets -- -D warnings` | Passed |
| Debian 12 ARM64, Xvfb X11, Mesa 25.0.7 software Vulkan | `python3 scripts/acceptance/cross-platform-linux.py /build/debug/xcast-launcher` | Passed, including nonblank content check |

The isolated X11 harness creates its own temporary data directory and checks:

- Rendered window content is nonblank, excluding borders from the pixel check.
- Create note, Tab between title/content, save and search.
- Favorite, quit/restart, retain data, edit existing title.
- Deletion request leaves data intact; Escape cancels; explicit confirmation deletes.
- Calculator result copies to the clipboard and pastes into a saved note.
- A fixture Desktop Entry appears in search and launches its marker program.
- Custom global shortcut accepts input after application launch.
- Per-user Linux installation honors XDG data directories and GIO can launch
  the installed entry with spaces, `$`, `%u`, backslash and quotes in HOME.

The fixture executable only writes a marker in the temporary test directory.
All launcher processes started by the harness are terminated afterward.
Xvfb has no real desktop compositor; this does not prove minimized-window
restoration under a window manager. The harness waits for a mapped window
before assigning focus to avoid startup races.

## Fixes verified during acceptance

- GPUI's old transitive `xattr` fails against libc 0.2.191 on Linux because
  `ENOATTR` was removed. Cargo.lock pins compatible libc 0.2.186; use `--locked`.
- GIO checks an Exec executable before expanding `%%`. The Linux desktop entry
  invokes `/usr/bin/env` with the quoted, percent-escaped executable as its
  argument, so a percent-containing home directory works without a shell.
- Do not hide system XDG data directories in the GUI harness: the Vulkan
  software driver is discovered there, independently of the application catalog.

## Software Vulkan black-frame diagnosis

The same debug executable rendered uniformly black under Debian 12 ARM64's
Mesa 22.3.6 llvmpipe driver. An ordinary X11 image window captured correctly,
while GPUI 0.2.2's official `hello_world` example also rendered black. Window
manager/compositor changes, present-mode changes and a valid XDG_RUNTIME_DIR did
not fix it. Updating the test container's Mesa packages to 25.0.7 from Debian
bookworm-backports fixed the original reproduction without rebuilding XCast;
removing Openbox and xcompmgr afterward retained the working display.

The content check rejects the archived black frame (interior pixel deviation
0.0) and accepts the new frame (0.0813). It crops to the central 80% by 70% to
exclude exposed window-border strips, which otherwise gave a false positive
after resizing. The complete behavior harness passed again on Mesa 25.0.7.
This establishes the tested driver combination, not a universal minimum Mesa
version or acceptance of every physical GPU.

The following screenshot contains only an isolated fixture note:

![Linux X11 preview with Mesa 25.0.7](linux-mesa25-note.png)

## CI and acceptance limits

The [desktop workflow](../../../.github/workflows/desktop.yml) targets Windows
x86_64 and Ubuntu 24.04 x86_64 and uploads portable folders after successful
checks. For application source commit `fe7651c32dbf488276da034fcec4dea251b956b2`:

- [Desktop run 43378424151](https://github.com/qjx12388/xcast/actions/runs/43378424151):
  both platforms passed tests, strict launcher clippy, release builds, packaging
  and artifact upload. Linux also passed X11 behavior and installer acceptance.
  This initial run predates the blank-content check.
- [macOS run 43378424012](https://github.com/qjx12388/xcast/actions/runs/43378424012):
  existing workspace and bridge CI passed.

For the final acceptance update `b52a349a948843f08ef820fda5d84afbb889ae9a`:

- [Desktop run 43388188502](https://github.com/qjx12388/xcast/actions/runs/43388188502):
  **passed on Windows and Ubuntu**, including tests, strict launcher clippy,
  release builds, portable packaging and upload. Ubuntu's X11 acceptance also
  passed the new interior nonblank-frame check and all behavior/installer checks.
- [macOS run 43388188605](https://github.com/qjx12388/xcast/actions/runs/43388188605):
  **passed** the existing workspace and bridge CI.

Portable artifacts are development builds retained for 14 days, not signed
releases. The Linux artifact was built on Ubuntu 24.04; other distribution
versions have not been certified. Artifact copies are also available locally
under ignored `output/cross-platform-validation/`.

No real Windows desktop, Linux GPU/compositor, physical keyboard/IME, human
screen reader, clean-machine installation or signing acceptance is claimed.
Wayland global shortcuts, mobile/tablet clients, desktop feature parity,
single-instance activation and automatic updates are not implemented.
The preview never contacts an AI provider. Test fixtures contain no credentials.
