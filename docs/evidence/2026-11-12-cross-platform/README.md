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
| Debian 12 ARM64, Xvfb X11, Mesa software Vulkan | `python3 scripts/acceptance/cross-platform-linux.py /build/debug/xcast-launcher` | Passed |

The isolated X11 harness creates its own temporary data directory and checks:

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

## CI and acceptance limits

The new [desktop workflow](../../../.github/workflows/desktop.yml) targets Windows
x86_64 and Ubuntu 24.04 x86_64 and uploads portable folders after successful
checks. Actual CI results must be checked separately from this local evidence.

No real Windows desktop, Linux GPU/compositor, physical keyboard/IME, human
screen reader, clean-machine installation or signing acceptance is claimed.
Wayland global shortcuts, mobile/tablet clients, desktop feature parity,
single-instance activation and automatic updates are not implemented.
The preview never contacts an AI provider. Test fixtures contain no credentials.
