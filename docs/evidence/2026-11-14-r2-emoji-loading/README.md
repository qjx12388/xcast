# Emoji AI loading selection — 2026-11-14

This bounded continuation of the [navigation comparison](../2026-11-14-r2-emoji-navigation/README.md)
uses installed Raycast 2.12.1.0 on macOS ARM64. The [reference record](reference/README.md)
retains window screenshots, filtered accessibility captures and SHA-256 hashes.
The installed version matches the public ARM64 download in the
[version check](../2026-11-14-raycast-version-reference/reference.md).

## Reference and implementation

With four local `rocket` results, the reference displays an outlined AI loading
tile. Its apparent selection is a visual interpretation; the reference AX
capture exposes no selected flag for it. Left reaches the last local result,
Up reaches the first, and completion selects the first AI result even after
navigation to a local item. Separate Return and Command-Return trials left the
disposable editor and complete clipboard unchanged while loading was visible.
These are bounded observations, not a specification of every loading action.

Both XCast clients now select a virtual loading tile after local results when a
request starts. Arrows can leave it for local results and return to it. The tile
stays outside the catalog and real result arrays, so activation, copy, section
copy, snippet creation, usage and learning cannot treat it as an emoji. Completion
selects the first AI result through the existing watcher; an open action menu
keeps its captured real-result target. The macOS accessibility tree exposes a
localized loading label and selection state and omits the submit control while
the tile is selected.

The compact indicator uses XCast's existing selected-cell presentation. This
does not establish pixel-level fidelity to Raycast's outline or animation.
Reference repeated-Tab and Escape captures establish visible states only; they
do not reveal request cancellation, queuing, restart or provider semantics.

## Verification

- Desktop: 305 tests and release build passed.
- [macOS native acceptance](macos/README.md) passed on release SHA-256
  `6ee044a12ec083fd13efecdd05658cb3db3fe881b0d1092c307a0a4d9893be59`.
  Held responses verify selected loading accessibility state, inert Return and
  Command-Return, unchanged clipboard/editor/usage/preferences, horizontal
  navigation, Up into the preceding local row and first-AI completion. Existing
  menu-target, repeated paste, tone-paste, learning and persistence checks pass;
  the original clipboard was restored and verified. Two earlier full runs
  failed a later paste check. Diagnostic evidence supports a harness race
  between identical result IDs across queries, without proving the cause of
  each failure. A browse reset now establishes a fresh response before that
  check; focused probes and the final full run pass on the same binary.
- Launcher: 69 tests, build and strict Clippy passed. Independent source review
  found no remaining material issue after correcting focused horizontal input,
  catalog-refresh selection preservation, label overflow and a duplicate tile
  in local-row padding.
- [Linux ARM64 native acceptance](linux/README.md) passed on release SHA-256
  `b9d58e5193d347358558d5c994521fa2798d8883f6cf63928f9bb13f3b3a1366`.
  A held loopback response checks loading actions, local navigation and first-AI
  completion with and without local matches. Screenshots confirm a single tile
  and no label clipping. Existing tone, source, navigation and persistence
  checks also pass.

## Open gates

Native Windows validation remains open by user choice after GitHub Actions
billing blocked execution. Linux uses virtual X11/Openbox and software graphics;
physical input/GPU, Wayland and native accessibility acceptance remain open.
The periodic catalog-refresh path has source review but was not independently
forced during native loading acceptance. Loopback fixtures establish client
behavior without establishing model or ranking fidelity. Other grid widths and
modifiers, exact keep-open visibility, successful reference snippet-save return,
richer editor behavior and broader catalog coverage remain open. Earlier
evidence keeps its original limits; this slice supersedes only the loading
interaction gap it directly checks.
