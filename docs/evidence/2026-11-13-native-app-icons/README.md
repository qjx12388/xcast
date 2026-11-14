# Native application icon evidence — 2026-11-13

This record applies to `xcast-launcher` on Windows and Linux. It does not change
macOS `xcast-desktop` icon handling or the extension permission boundary.

## Implemented behavior

- Application entries render before icon work completes. Background batches of
  16 update the current catalog generation without resetting query, selection,
  focus, forms, global shortcuts, or single-instance activation.
- Windows resolves Win32 executable/shortcut icons through bounded PowerShell and
  System.Drawing, retaining the native image size (typically 32 px). UWP package
  manifests select local `Square44x44Logo` variants nearest to 64 px.
- Linux resolves absolute Desktop Entry `Icon=` paths and names through hicolor
  and `/usr/share/pixmaps`. PNG, SVG, and ICO files up to 2 MiB are accepted.
- The profile-local `icons` cache keys canonical source identity, length, and
  modification time, producing a new GPUI image path when the source changes.
  Missing, invalid, or decode-failed icons use GPUI's explicit initial-marker
  fallback.

## Local automated checks

Rust 1.99.1, locked dependencies, macOS ARM64:

```sh
cargo test --locked -p xcast-core -p xcast-launcher
cargo clippy --locked -p xcast-launcher --all-targets -- -D warnings
cargo build --locked --release -p xcast-launcher
```

Passed: 58 core, 29 launcher library, and 14 launcher GUI-helper tests; strict
clippy and the release build also passed. The launcher tests cover catalog icon
metadata, PNG/SVG/ICO validation, the 2 MiB limit, Linux absolute/theme/pixmaps
resolution, size/SVG selection, cache invalidation, Windows icon locations, UWP
variant selection, and stale-generation/result-pruning behavior.

The pre-existing unrelated local desktop `file_icon` baseline failure is not
modified or hidden by this work. The final macOS workspace CI result is recorded
below separately from the local limitation.

## Real Linux X11 red/green acceptance

The existing isolated `scripts/acceptance/cross-platform-linux.py` harness now
creates a 64×64 pure `#FF00FF` Desktop Entry icon, captures the owned window with
ImageMagick, and requires at least 400 matching pixels before launching the
fixture. This uses the actual rendered list, not only catalog metadata.

A parent worktree at `70369e1` (before GPUI icon rendering) produced the expected
red result:

```text
AssertionError: Acceptance condition timed out
```

The final implementation at `172640d` passed:

```text
PASS: native application icon rendered in the real X11 window
PASS: nonblank rendered content/X11 create/save/search/favorite/restart/edit/delete confirmation/calculator clipboard/native application launch/hotkey input
PASS: per-user Linux installer and GIO launch with spaces, $, %, backslash and quotes in HOME
```

Both runs used Debian 12 ARM64, Xvfb, and Mesa 25.0.7 software Vulkan. The
temporary parent worktree and Docker test artifacts were removed after the
checks. Xvfb does not establish physical-GPU or window-manager acceptance.

## Windows and final CI

The final implementation commit is `99091b5182dd153953440932ac1e6a772778bc27`.

[Desktop run 43559111109](https://github.com/qjx12388/xcast/actions/runs/43559111109)
passed on both platforms:

- [Ubuntu job 132338585402](https://github.com/qjx12388/xcast/actions/runs/43559111109/job/132338585402):
  58 core, 35 launcher library, and 14 GUI-helper tests passed, followed by the
  complete existing X11 regression and the known-color native-icon assertion.
- [Windows job 132338585568](https://github.com/qjx12388/xcast/actions/runs/43559111109/job/132338585568):
  58 core, 25 launcher library, and 14 GUI-helper tests passed; strict clippy,
  release build, portable packaging, and artifact upload also passed.

The Windows-only test extracts the built-in `notepad.exe` and real temporary
shortcut fixtures through the bounded PowerShell path, including a comma-bearing
path and nonzero-index fallback, and validates non-empty PNG files. UWP coverage
uses local manifest and asset selection logic; it does not install or claim
acceptance of a real UWP application matrix.

[macOS run 43559111111](https://github.com/qjx12388/xcast/actions/runs/43559111111)
also passed: 58 core, 278 desktop, 29 launcher library, 14 GUI-helper, 9 server,
and 254 JavaScript tests, plus the configured workspace clippy command.

## Not accepted by these checks

- No real installed-UWP package matrix or every Windows shortcut/packager layout.
- No XPM support or complete desktop-specific icon-theme inheritance.
- No physical GPU, real Wayland compositor, keyboard/IME, assistive technology,
  clean-machine installation, signing, or production-release acceptance.
- Portable CI artifacts remain unsigned development builds.
