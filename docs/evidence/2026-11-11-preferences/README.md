# Native preferences and shared appearance — 2026-11-11

This pass follows the [launcher interaction work](../2026-11-11-launcher-interactions/README.md).
It extends the existing GPUI client and shared editor, with no new dependency or
account requirement.

## Changes

- XCast Settings opens through the search command, footer gear and ⌘,. Its searchable
  hub links General, Launcher Shortcut, Clipboard History, Text Expansion, Docker
  Extensions, Automatic Updates and Private Sync. General returns to the hub; the
  hub returns to search. Existing subordinate settings retain their previous routes.
- General saves System/Dark/Light appearance and return-to-search behavior locally.
  Appearance uses a separate atomic local file, defaults to System on missing or
  malformed data, and leaves the existing window behavior format intact. The
  window appearance observer refreshes native surfaces on macOS appearance changes.
- Shared search, list, grid, detail, form, action panel, editor, toast, keycap and
  tooltip surfaces use the current palette. Metadata and accessory defaults follow
  it; explicit extension colors remain authored and may have different contrast.
- Built-in SVG symbols now use a GPUI asset source and current text color. Native
  capture initially exposed a missing back arrow: GPUI SVG cannot load its source
  without an AssetSource. Only named SVG files are accepted by that source;
  externally resolved/raster/tinted images keep their existing image path.
- Empty main/file search results no longer expose Open or Actions in the footer or
  accessibility tree. The action panel has a 120 ms fade-in, bypassed when macOS
  Reduce Motion is enabled.
- The shared editor supports Option word movement/deletion, Command line
  movement/deletion, Shift selection, ⌘Z undo and ⌘⇧Z redo. History retains at most
  100 snapshots / 1 MiB per stack, resets when changing fields, and is disabled for
  masked fields. Marked composition uses its initial snapshot rather than storing
  every interim replacement.

## Native Release captures

Both sets are actual owned 750 × 475-point windows, captured from the staged
standalone optimized Release executable. The fixture uses isolated local data,
synthetic extension content, native application indexing and native AX actions;
it does not synthesize keyboard events or use a development-only launch hook.
Its separate launcher shortcut avoids collision with the running installed app.

| Surface | Dark | Light |
| --- | --- | --- |
| Settings hub | [Capture](release-dark/settings.png) | [Capture](release-light/settings.png) |
| General | [Capture](release-dark/general.png) | [Capture](release-light/general.png) |
| Favorites / Suggestions | [Capture](release-dark/root.png) | [Capture](release-light/root.png) |
| App query | [Capture](release-dark/application.png) | [Capture](release-light/application.png) |
| Main actions | [Capture](release-dark/main-actions.png) | [Capture](release-light/main-actions.png) |
| Empty search | [Capture](release-dark/empty.png) | [Capture](release-light/empty.png) |
| List | [Capture](release-dark/list.png) | [Capture](release-light/list.png) |
| Extension actions | [Capture](release-dark/actions.png) | [Capture](release-light/actions.png) |
| Grid | [Capture](release-dark/grid.png) | [Capture](release-light/grid.png) |
| Detail / metadata | [Capture](release-dark/detail.png) | [Capture](release-light/detail.png) |
| Form | [Capture](release-dark/form.png) | [Capture](release-light/form.png) |

Each PNG has a sibling AX JSON snapshot. Dark and light contact sheets are kept
alongside the full-resolution images. Earlier debug captures are intermediate
observations and do not define the delivered result.

## Verification

- `cargo test -p xcast-core -p xcast-desktop`: **50 core + 246 desktop tests pass**.
  Coverage includes appearance persistence/fallback, named SVG lookup restrictions,
  default text contrast on main/surface backgrounds, Unicode word/line boundaries,
  bounded history, selection restoration, redo invalidation and password/composition
  history policy. Existing compiler/dependency warnings remain.
- Desktop debug and optimized Release builds pass. The final standalone bundle
  includes the optimized executable, Node, bridge resources and native helpers.
- Native acceptance checks both explicit themes, save/restart, System persistence,
  settings filtering/restoration and back navigation, alongside favorite restart,
  action filtering/submission, note saving, launch recording, empty-result controls,
  list/grid/detail/form transitions and geometry, editing and checkbox state.
- Copied-bundle acceptance checks the ad-hoc signature, bundled Node and bridge
  with a restricted PATH, isolated extension storage and a live native GUI.
- All 22 final page captures are visually reviewed, including light metadata,
  uncolored tags, accessory text, back arrows and action symbols.

Results: [dark](release-dark/result.json), [light](release-light/result.json),
[tests](tests.log), [Release build](release.log), [packaging](bundle.log),
[standalone](standalone.log), [dark run](release-dark.log),
[light run](release-light.log), [installation](install.json).

## Delivery and limits

The installed local app is `target/release/bundle/XCast.app`; the previous bundle
is backed up before replacement. Installation records include old/new hashes,
backup and running executable checks. User data is preserved.

This is a concrete refinement pass, not full Raycast parity. Physical keyboard,
real IME, human VoiceOver traversal, live macOS appearance switching, animation
frame timing and Reduce Motion toggling were not exercised end to end. Secure
Input remains enabled; acceptance does not bypass it. Native screenshots cover
750 × 475 points, not every size or existing settings subpage. The app remains
ad-hoc signed and unnotarized. Extension runtime and permission boundaries are
unchanged; this work adds no OS sandbox guarantee.
