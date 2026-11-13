# Native interface refinement — 2026-11-11

This pass covers the main search window/results/footer, action panel, extension
List, Grid, Detail and Form. It improves spacing, typography, icon clarity and
visual consistency using the existing GPUI renderer and assets. No dependencies
were added. Local features still work without an account; extension execution
and permission boundaries are unchanged.

## Visible changes

- Neutral dark surfaces, restrained selection states, consistent borders and
  rounded corners. Search uses a 64-point header and 18-point input; result rows
  use 13-point titles with secondary text and trailing type labels.
- Application/file icons resolve off the render thread. Empty-query results put
  installed tools and common local commands ahead of configuration commands.
  Empty search has a centered explanation.
- Footers show the current action and keycaps. The note editor's mouse and AX
  Save Note action persist edits, matching the existing keyboard save behavior.
- List subtitles use normal weight. Grid symbols are limited to 64-point
  previews and small tinted SVGs rasterize at up to 128 pixels, avoiding enlarged
  16-pixel bitmaps. Custom images retain their existing sizing rules.
- Detail typography is more compact. Metadata remains below the document.
  Forms use a drawn separator, aligned helper/error text and visible checkbox
  labels.

## Before and after

These are native window captures, not mockups. The viewport is 750 × 475 points;
the display captured 1500 × 950 pixels. Test data was created in an isolated
temporary data directory. The root screenshots also show the locally installed
application catalog; no personal notes, clipboard data or account were used.

| Surface | Before | After |
| --- | --- | --- |
| Search | [Before](before/root.png) | [After](after/root.png) |
| List | [Before](before/list.png) | [After](after/list.png) |
| Action panel | [Before](before/actions.png) | [After](after/actions.png) |
| Application query | — | [After](after/application.png) |
| Empty results | — | [After](after/empty.png) |
| Grid | — | [After](after/grid.png) |
| Detail and metadata | — | [After](after/detail.png) |
| Form | — | [After](after/form.png) |

Before images were taken before this pass. Grid, Detail and Form have no matching
before capture. Historical Raycast references used for review are in
[the earlier native comparison](../2026-11-06-phase-b-continuation/screenshots/),
including `raycast-list.png`, `raycast-grid.png`, `raycast-panel.png` and
`raycast-metadata.png`.

## Verification

```sh
cargo build -p xcast-desktop
cargo test -p xcast-desktop
python3 scripts/acceptance/interface-polish.py /tmp/xcast-interface-evidence
git diff --check
```

- Desktop build passed; desktop package tests: **238 passed, 0 failed**. This
  includes small-vector resolution/tint/alpha and grid symbol layout checks.
  Existing Objective-C macro cfg and dependency warnings remain.
- The native harness passed all checks in [result.json](result.json). It checks
  application and empty search, default ordering, note-title persistence in
  SQLite, extension page transitions, form edits and checkbox state persisted
  through the extension's LocalStorage.
- AX snapshots accompany all eight after captures. Geometry checks keep visible
  input, submit and action controls inside the window.
- All eight screenshots were visually inspected. The harness activates and
  captures only its own process, uses AX actions/value updates and terminates
  its owned process afterward. It does not inject keyboard events, launch an
  application result or open the fixture's example.com links.
- The harness waits for macOS to register the owned application before
  activation and removes any stale result marker before each run.

## Limits

This pass does not establish pixel-level Raycast parity or revalidate keyboard
navigation, IME composition, full VoiceOver traversal, Docker extensions or every
built-in settings page. Detail metadata keeps the existing vertical layout.
Application/file icons can briefly show a generic fallback while loading.
Screenshots use one dark appearance and one window size. The tested executable
is the local debug build; no release bundle was installed or published.
