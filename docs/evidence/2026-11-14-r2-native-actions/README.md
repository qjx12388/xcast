# R2 native actions — 2026-11-14

This is a partial implementation of [R2](../../roadmap.md#r2--native-utilities-and-applicationfile-actions).
The audit baseline uses public Raycast macOS 2.12 documentation; no authenticated
reference-app runtime comparison has been performed.

## Running applications

The macOS launcher application action panel now includes **Hide Application**
and **Quit Application**. Hide uses AppKit's application hide operation; Quit
requests normal termination so an app can present an unsaved-document prompt or
refuse. Acceptance of a termination request does not prove the app exited.

Targets match canonical bundle paths, including renamed symlink aliases. The
launcher snapshots owned paths, process IDs and launch dates on the UI thread,
resolves paths in the background, and rechecks instance identity before acting.
One pending request bounds filesystem work; a blocked filesystem lookup cannot
be interrupted. Missing or ineligible instances produce a visible error.

```sh
cargo test --locked -p xcast-desktop --quiet
cargo build --locked --release -p xcast-desktop
XCAST_ACCEPTANCE_BINARY="$PWD/target/release/xcast-desktop" \
  python3 scripts/acceptance/app-actions-window.py
```

- Desktop suite: **275 passed**, zero failures; final run 23.01 seconds.
- Release build passed, with compiler warnings.
- Native acceptance passed against SHA-256
  `ddaf6d24f92f3bfea225e199448a0a4c14d3c4adb8b6993fc23445011d8b8983`.
- The retained script opens the actual launcher's action panel through native
  accessibility and acts on a disposable regular AppKit application. Hide
  changed visibility, normal Quit exited, a second Quit showed an unavailable
  error, and an app delegate refusing termination remained alive.
- [Retained result](application-actions.json); original run artifacts:
  `/var/folders/sx/sw22hsbn7n1_3v0vcd0l7c600000gn/T/xcast-app-actions-window-dwbch6un/`.
- Unit coverage checks Unicode/space-containing paths, renamed symlinks,
  same-named distinct bundles and unavailable bundle paths.

Multi-instance behavior, actual PID reuse, unavailable volumes, unsaved-document
dialogs, physical keyboard use and human screen-reader use remain unverified.
The Windows/Linux preview has no equivalent Hide/Quit actions. These actions
remain local and account-free; extension permission boundaries are unchanged.

## File Search

The macOS File Search action panel provides **Open File**, **Show in Finder**
and **Quick Look**. Open/Reveal run in the background and report command failures.
Preview requests use one worker with one queued request; rejected requests do
not cancel accepted work. Changing query or leaving File Search invalidates
pending previews and closes the owned preview. An owned monitor cleans up its
child when the launcher exits without affecting unrelated previews.

```sh
cargo test --locked -p xcast-desktop --quiet
cargo build --locked --release -p xcast-desktop
XCAST_ACCEPTANCE_BINARY="$PWD/target/release/xcast-desktop" \
  python3 scripts/acceptance/file-actions-window.py
```

- Final desktop suite: **285 passed**, zero failures; debug and release builds
  passed with existing compiler warnings.
- Native acceptance passed against SHA-256
  `c74e9e54dd1faba5689644810f75f0f57d6810b61ff533c3ed1131936ecc7bb6`.
- [Retained result](file-actions.json); original artifacts:
  `/tmp/xcf-ylpq9_l7/`.
- The native accessibility run verified the action panel, opening a disposable
  file in a new default-handler window, Finder's selected path, preview toggle
  and replacement, mode exit, host-death cleanup, unrelated-preview survival,
  stale-file errors and later preview-process failure reporting.
- Failure injection used SIGKILL on the owned `qlmanage` process to guarantee a
  nonzero exit. SIGTERM did not produce a failure status and was not counted as
  evidence of failure reporting. Initial preview success means request
  acceptance; it does not prove the preview window rendered.
- Unit checks cover command arguments/errors, bounded queue rejection,
  cancellation before spawn and asynchronous monitor failure delivery.

The script requires Spotlight-indexed fixtures under Documents. A successful
Open leaves its disposable document and directory intact so it does not close
user-facing documents or remove an open document's underlying file. The final
passing run preceded only this harness-cleanup adjustment.

Folder previews, file metadata/recent files, folder navigation/sort, duplicate,
terminal/share/AI actions and Windows/Linux equivalents remain open. Slow
filesystem work cannot be interrupted; a small cancellation-check-to-spawn
scheduling window remains, followed by owned-process cleanup. Extension callers
receive initial Quick Look acceptance only, without later monitor errors.
Physical keyboard, human screen-reader and unavailable-volume behavior remain
unverified. Local actions require no account.
