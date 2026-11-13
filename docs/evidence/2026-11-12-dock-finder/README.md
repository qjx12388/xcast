# Dock/Finder and native window acceptance — 2026-11-12

The app now provides native application, Edit and Window menus. Close hides the
launcher while retaining its view, Hide hides the application, and Minimize
actually miniaturizes the window. Dock/Finder reopen and Show Main Window restore
the existing window, draft and focused field. Quit requests extension cleanup and
stops the app's native helpers. Cmd-W/M/H/Q take precedence over extension actions.
Native menu text follows the saved English, Simplified Chinese, Traditional
Chinese or Japanese preference without restarting.

## Defects found and fixed

- The original app had no standard application menu or Quit item; the pre-fix
  failure is preserved in `regression-red.log`.
- GPUI 0.2.2 omits the macOS miniaturizable style for a window with no titlebar.
  Adding that style restores native minimization. Native traffic lights created
  by the style change are hidden so they do not overlap the custom search header.
- Native menu dispatch already holds the active GPUI window. Immediately updating
  that window from a global action fails with `window not found`. Deferring the
  Minimize and Show actions until dispatch returns fixes both actions.

## Validation

- `release-build.log`: standalone Release packaging passed.
- `desktop-tests.log`: all 277 desktop tests passed.
- `signature.log`: strict deep verification passed; this is a local ad-hoc signature.
- `build.json`: bundle path, executable SHA-256, macOS version and architecture.
- `result.json` and `acceptance.log`: native acceptance results, including:
  - ten search rounds and ten unsaved settings-form rounds, each covering
    Close, Minimize and Hide followed by Dock/Finder reopen (60 recovery cycles);
  - draft/focus retention, and confirmation that the unsaved cloud URL was not saved;
  - explicit Minimize → Show Main Window, and four locale menu updates;
  - ten further Finder opens retaining one process and one window;
  - native menu Quit and Dock Quit, with no surviving owned processes;
  - unchanged Dock pin configuration.

Screenshots are limited to XCast, its Dock item and dedicated Finder windows
containing the isolated test bundle. No synthetic keyboard events are sent. The
test uses temporary data and a separate Keychain namespace, then restores the
original app's running/visibility state and LaunchServices registration.
Finder icon sizes are set through the temporary folder's View Options slider and
verified against its visible size label. On this Mac, the AppleScript icon-size
property accepted writes without changing the rendered size. The harness expects
an English Finder interface and does not change Finder's global defaults.

Visual evidence:

- `dock-running-icon.png`: XCast's teal X icon with the running indicator.
- `finder-icon-32.png`, `finder-icon-128.png`, `finder-icon-256.png`: Finder icon sizes.
- `finder-list.png`, `finder-get-info.png`: Finder list and Get Info icons.
- `search-restored.png`, `form-restored.png`: restored draft/focus without traffic
  lights overlapping the custom header.

Reproduce from the repository root on an unlocked Mac with Accessibility and
screen capture authorized:

```sh
scripts/bundle-macos.sh --release --standalone
cargo test -p xcast-desktop
python3 scripts/acceptance/system-window.py --output output/system-window
```

The current app remains at `target/release/bundle/XCast.app`; there is no separate
installation under Applications. This acceptance is on the current Mac. Physical
keyboard/IME, human VoiceOver, a clean Mac and notarization remain deferred. Menu
shortcut declarations and reserved-action routing do not establish hardware key
delivery or IME behavior. Existing local data is retained, but live extension
state across hide/reopen is not exercised by this test. No owned extension or
native helper was running in the isolated test, so shutdown of active helpers
is not established by the Quit checks.
