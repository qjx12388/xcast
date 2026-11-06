# ActionPanel layout continuation — 2026-11-06

Phase B remains open. This increment corrects the full-width stacked ActionPanel
identified in the [retained official comparison](../2026-11-06-phase-b-continuation/README.md#official-raycast-comparison).
The official app was not reopened. Delivery is local only; Actions has not run.

## Implemented and observed

ActionPanel is a 350-point lower-right overlay with a 320-point maximum height.
Short submenus shrink to their content and show the current submenu title.
Rows show icons, modifier symbols, a Return hint on the selected action when it
has no explicit shortcut,
submenu chevrons, destructive color and one-line title ellipsis. Outside clicks
dismiss the panel. Up/Down and Tab/Shift-Tab wrap and keep selection visible.

All native runs used the final ad-hoc debug bundle, isolated synthetic extensions
and storage, and owned-window screenshots. GUI acceptance ran serially. Scripts
stopped their launchers and restored the original input source. Runtime data
directories and helper executables are excluded from this archive.

| Check | Evidence and result |
| --- | --- |
| Overlay and unchanged list position | [Initial](panel/initial.png), [opened](panel/opened.png), [native log](native.log): left-list OCR is identical with and without the popup; star icon, modifier shortcut, submenu chevron, destructive row and section are visible |
| Outside click and Escape | [Outside closed](panel/outside-closed.png), [Escape closed](panel/escape-closed.png): action-list content disappears |
| Keyboard, mouse and shortcut callbacks | [Counts](panel/result.json): first action 1, second action 3, mouse action 1; Cmd-Shift-Return dispatches the second action with the panel closed and open, without invoking the selected first action |
| Short submenu and reopening | [Submenu](panel/submenu.png), [reopened](panel/submenu-panel-reopened.png): current title and nested action are visible; onOpen and nested callback each run once |
| Pointer scrolling | [Wheel bottom](panel/wheel-bottom.png): wheel input reaches action 48 without snapping back to keyboard selection |
| Keyboard wrap and long title | [Down wrap](panel/wrapped-first.png), [Shift-Tab last](panel/shift-tab-last.png), [Tab first](panel/tab-first.png), [Up wrap](panel/wrapped-last.png): selection remains visible; last title uses ellipsis; final callback runs once |
| Dynamic override | [Override](panel/override.png), [selection](panel/override-selection.png), [counts](panel/result.json): replacement panel has only its new action and callback runs once |
| Controlled List/Grid regression | [Log](controlled.log), [state](controlled/result.json), [Grid](controlled/grid-item-size-small.png), [panel](controlled/action-panel.png): controlled search/selection, eight small tiles, Action prop changes and item/root Cmd+G dispatch exactly once pass |
| Desktop tests | [154 passed](test.log), including modifier-label coverage |
| Build and bundle | [Build](build.log), [bundle](bundle.log) pass; development ad-hoc signing only |
| Formatting, clippy and fixture syntax | [Formatting](fmt.log), [clippy](clippy.log), [static checks](static.log) pass; clippy retains existing warnings |

The first overflow fixture exposed a real pointer-scrolling defect: rendering
called `scroll_to_item` unconditionally, resetting wheel position to the selected
action. Scrolling now occurs only on opening, keyboard navigation and preserved
submenu snapshots. The final run above uses that fix. An earlier full desktop
run also hit the existing browser replacement/disconnection test once; its
[targeted retry](retry-browser.log) and subsequent full runs passed without
changing browser code.

## Independent review and scope

A separate read-only reviewer checked the renderer, shortcut dispatch and scroll
paths without running another GUI. Its concerns about modified Return precedence
in the fallback handler and a fixed first-action Return hint were addressed;
the window-level shortcut interceptor also dispatches and stops propagation.
The final review verified all 44 hashes and checked documentation against logs
and callback counts; it found no new concrete blocking issue. Screenshots were manually
inspected for popup position, short submenu height and long-title ellipsis.

These captures demonstrate the focused layout and interaction correction.
Independent action search, exact typography/material, all icon combinations,
screen-reader behavior and complete Raycast pixel parity remain open. Bridge,
parser and full workspace suites were not rerun for this desktop-only increment.

Cross-Space movement remains unsupported. Real multi-display acceptance, native
operations on actual non-UTF-8 filenames, other SDK visual combinations and
external-provider acceptance remain open. Store, SaaS production hardening and
release phases have not started. File hashes are in [sha256.json](sha256.json).
