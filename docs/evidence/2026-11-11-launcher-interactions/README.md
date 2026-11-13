# Launcher interactions and native layout — 2026-11-11

This pass follows the [initial visual refinement](../2026-11-11-interface-polish/README.md).
It changes main-search interaction and Detail layout using the existing native
GPUI renderer, without adding dependencies or requiring an account.

## Delivered behavior

- Main search has a shared ⌘K action panel, with text filtering and selected-action
  submission. Actions include opening/copying, adding/removing Favorites, Show in
  Finder for applications/files, and edit/delete/keyword actions for supported items.
- Favorites persist in local SQLite. Empty queries show Favorites, Suggestions and
  Commands. All favorites and built-in commands remain available; suggestions are
  capped at eight and order by last use, launch count and title. Typed queries return
  up to 64 matches. Favorites and usage are excluded from private sync.
- A successful launch dispatch records use; it does not establish completion of an
  external action. Stats failures do not prevent opening a result.
- Snippet-keyword assignment uses ⌘⇧K; ⌘K opens actions. Other edit/delete shortcuts
  retain their behavior. Main search scrolls the selected result into view.
- Standalone Detail places metadata in a 270-point right sidebar, with enough label
  width for the fixture's Documentation title. List.Item.Detail keeps its existing
  arrangement. Sidebar metadata uses a quiet surface without alternating stripes.
- Search and extension pages share a compact 44-point footer, subtle separators and
  a smaller back chevron. The action panel is 320 points wide and up to 320 high,
  keeping the fixture's final section and action visible. Extension action autoFocus
  is retained when opening/reopening the panel.

## Native captures

The screenshots below are actual owned native windows at 750 × 475 points
(1500 × 950 display pixels). They use an isolated temporary database and synthetic
extension data, together with the local application catalog.

| Surface | Capture |
| --- | --- |
| Favorites and Suggestions | [Root](after/root.png) |
| Application query | [Application](after/application.png) |
| Main result actions | [Main actions](after/main-actions.png) |
| Empty results | [Empty](after/empty.png) |
| Extension List | [List](after/list.png) |
| Extension actions | [Actions](after/actions.png) |
| Extension Grid | [Grid](after/grid.png) |
| Detail sidebar | [Detail](after/detail.png) |
| Form | [Form](after/form.png) |

Each capture has a sibling AX JSON snapshot. Historical Raycast references remain
in [the earlier comparison](../2026-11-06-phase-b-continuation/screenshots/).
All nine final Release captures were visually inspected.

## Verification

- `cargo build -p xcast-desktop` and optimized Release build passed.
- `cargo test -p xcast-core -p xcast-desktop`: **50 core + 239 desktop tests passed**.
  The new tests cover local usage persistence without sync records and ranking a
  favorite beyond the old eight-result cutoff, alongside recent built-in commands.
- The native acceptance fixture checks application/empty search, result ordering,
  action filtering and selected-action submission, favorite add/remove/restart,
  note-title saving and launch recording, Detail sidebar geometry, extension
  action autoFocus/reopen, page transitions, form editing and checkbox state.
  It uses AX actions/value updates, with no synthesized keyboard events.
- The final captured executable is the staged standalone optimized Release bundle.
  The independent copied-bundle check verifies its signature, bundled Node/bridge
  execution with a restricted PATH, persisted extension storage and a live GUI.
- `git diff --check` passed. Existing compiler/dependency warnings remain.

Recorded results: [native assertions](after/result.json), [native run](release-native.log),
[tests](tests.log), [debug build](build.log), [Release build](release.log),
[bundle packaging](bundle.log) and [standalone acceptance](standalone.log).
The fixture opens its extension through native search and AX result activation;
it does not depend on the debug-only `XCAST_DEV_LAUNCH` hook.

## Installed local build

The final local Release app replaces `target/release/bundle/XCast.app`. The existing
bundle is backed up before replacement, and user data is preserved. See
[install.json](install.json) for binary hashes, backup, launch and signature checks.
The bundle includes Node, bridge resources and native helpers; its signature is
ad-hoc and it is not notarized.
The installed process was verified against the exact executable path and new binary
hash, with a published AX search input and a 750 × 475-point window.

## Remaining limits

This does not establish full Raycast visual or interaction parity. Light appearance,
other sizes, animated transitions, every built-in settings page, full keyboard/IME
regression and human VoiceOver traversal were not validated here. Application icons
can briefly use a fallback while loading. Extension runtime and permission boundaries
are unchanged; this UI pass makes no new sandbox claim.
