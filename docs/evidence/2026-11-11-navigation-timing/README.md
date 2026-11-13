# Navigation publication timing — 2026-11-11

Two publication races were reproduced in the command-preferences navigation flow.
The fix changes only accessibility publication order, not navigation routes,
settings data, extension permissions or scene validation.

## Diagnosis

1. The 150 ms event poll published AX nodes inside its GPUI update, before deferred
   input observers synchronized the form/list model. AX exposed the new alias
   `mathbox` with a scene hashed from the old form. An immediate Submit carried
   that old scene and was rejected after the observer updated the form.
   [Diagnostic trace](stale-scene-before.log) records matching Set scenes followed
   by a Submit scene mismatch; [failure](save-before.log) remains on Calculator.
2. The same poll could publish the next page before rendering supplied its hit
   targets. Native publication clears geometry for changed snapshots, so Back
   could be exposed with zero bounds. Deferring input synchronization alone still
   [fails](layout-after-defer-only.log). The retained old standalone Release also
   [fails](before.log) under the new native regression fixture.

The periodic publish now runs after the input observers. Visible windows publish
through rendering, which supplies semantics and geometry in the same main-thread
render; hidden/minimized windows retain periodic semantic updates. Stale scene
rejection remains intact, including protection for reused list/field IDs. No
retry, arbitrary action delay, new dependency or persistent diagnostic logging
was added to the application.

The original slow [navigation diagnostic](../2026-11-11-usability/navigation-repro.py)
passed 25 rounds again before this fix. That does not establish the cause of the
historical failure. The faster regression exposes actual faults in the same path;
there is no complete event trace of the initial wrong-hub failure, so these two
races cannot be asserted to be its unique explanation.

## Verification

- `cargo build -p xcast-desktop`: [passed](build.log).
- `cargo test -p xcast-desktop`: [257 passed](tests.log); existing warnings remain.
- Standalone Release [packaging/signature checks](release-build.log) passed.
- Fast native AX + mouse navigation: [debug 100 rounds](debug-stress.log),
  [Release 100 rounds](release.log), [machine result](release/result.json).
  Each round restores the Settings filter and second selection via mouse Back,
  filters by the saved alias, opens Calculator and returns via AX Back. Setup
  changes and immediately saves the alias without an action-settling sleep.
- Pure AX Back comparison: [25 rounds passed](ax-only.log), [result](ax-only/result.json).
- Hidden setup edits/saves via AX, then restores the app and runs 10 visible
  rounds: [passed](hidden.log), [result](hidden/result.json).
- Original full interface fixture, including the historically failing mouse Back
  / Calculator reopen segment: [passed](interface-release.log),
  [machine result](interface-release/result.json). It also covers aliases/hotkeys,
  settings/root context and List/Grid/Detail/Form action behavior.
- Native publication contract: [passed](publication.log). Existing hidden-window
  snapshot invalidation checks remain; new checks ensure visible non-render
  publication preserves the complete prior scene/bounds until rendered publication.
  Compile with the current Command Line Tools to avoid this machine's older Xcode
  linker rejecting SDK 27.2 `.tbd` architectures:
  `DEVELOPER_DIR=/Library/Developer/CommandLineTools /usr/bin/clang -fno-objc-arc -framework AppKit scripts/acceptance/test-accessibility-publication.m -o /tmp/xcast-accessibility-publication`.

Reproduce the timing check (unlocked macOS session, Accessibility permission):

```sh
XCAST_ACCEPTANCE_BINARY="$PWD/target/release/bundle/XCast.app/Contents/MacOS/xcast-desktop" \
  python3 scripts/acceptance/navigation-timing.py /tmp/xcast-navigation-check --rounds 100
```

Add `--hidden` to edit/save while hidden, or `--ax-back` to use AX for both
returns. The fixture uses temporary data and an F19 shortcut; it does not edit
user settings. It polls observed state without an action-settling delay; the
80 ms mouse-down duration is retained for AppKit event delivery.

Current application was restarted from the new standalone bundle; signature,
executable mapping and the native 750 × 475 window were verified in
[install.json](install.json). The previous bundle is retained as a temporary backup.

## Limits

Synthetic mouse and AX checks do not establish physical keyboard, IME or human
VoiceOver acceptance. This is not proof against every possible navigation race.
The app remains ad-hoc signed and not notarized. Local use requires no account;
no extension process permission boundary changed.
