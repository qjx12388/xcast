# ActionPanel independent search — 2026-11-06

Phase B remains open. This increment adds an independent compact search field to
the [preceding popup layout](../2026-11-06-action-panel-layout/README.md), using
the existing IME-aware TextInput. No dependency was added. The official Raycast
app was not reopened; the [retained comparison](../2026-11-06-phase-b-continuation/README.md#official-raycast-comparison)
remains the reference. Delivery is local only; Actions has not run.

Title filtering trims the query, uses Unicode lowercase substring matching and
keeps original action indices. Navigation wraps matching actions, and empty
results cannot execute a stale selection. Opening clears the query and retains
the previous action selection; a new submenu scope resets the query. Search
receives focus while open, and dismissal restores the main input. Plain/Shift
keys and Cmd-A/C/X/V belong to editing while searching; other modified action
shortcuts still dispatch. These claims concern this implementation's behavior,
not an exact reproduction of Raycast's search ranking.

## Final validation

The final ad-hoc development bundle was used in both full native runs, serially,
with synthetic public-SDK extensions, isolated storage and owned-window captures.
Scripts terminated their launchers and restored the original input source.
Runtime data directories and helper executables are excluded.

| Check | Evidence and result |
| --- | --- |
| Independent query and original index | [Filtered second action](panel/search-second.png), [single result](panel/search-second-only.png), [counts](panel/result.json): mixed-case `sEcOnD` runs action index 1; second callback totals 4 while first remains 1; main query stays `preserved` |
| Empty results, typing and global-hotkey focus | [Empty](panel/search-empty.png), [cleared](panel/search-cleared.png), [native log](native.log): `no-such-action` crosses the fixture's plain `h` shortcut without dispatch, survives Option-Space focus, and Return/arrows/Tab dispatch nothing; the footer no longer advertises a stale Return action; Cmd-A/Backspace restores the full list |
| Main query and focus restoration | [Outside dismissal](panel/search-outside-closed.png), [preserved query](panel/search-main-preserved.png), [counts](panel/result.json): typing after action, Escape and outside click reaches main input; final query is `preserved action escape outside` |
| Overflow, reopen and submenu search | [Filtered last action](panel/search-last.png), [reopened](panel/search-reopened-clear.png), [submenu reset](panel/search-submenu-reset.png): last raw index dispatches, reopening clears search and keeps selection visible, filtered submenu entry resets its query; submenu onOpen totals 2 |
| Edited Form draft | [Search](panel/form-search.png), [restored](panel/form-restored.png), [result](panel/result.json): filtered second action submits `draft edited`, wrong first action remains null, typing after submit produces `draft edited retained` |
| Existing popup regressions | [Opened](panel/opened.png), [mouse row](panel/mouse-before.png), [submenu](panel/submenu.png), [wheel bottom](panel/wheel-bottom.png), [wrapped selection](panel/wrapped-last.png), [override](panel/override.png): unchanged main-list position, keyboard/mouse/modified shortcut, scrolling, wrap, long title and dynamic override all pass; mouse/nested/override each 1, scroll 2 |
| Controlled List/Grid | [Log](controlled.log), [state](controlled/result.json), [Grid](controlled/grid-item-size-small.png), [panel](controlled/action-panel.png): controlled search/selection, Action changes, eight small tiles and item/root Cmd-G dispatch pass; gridActions totals 2 |
| Desktop unit/integration tests | [Log](test.log): 156 passed, including Unicode filtering, raw indices, filtered section offsets and plain/Shift/Cmd editing shortcut precedence |
| Build and bundle | [Log](bundle.log): debug build and ad-hoc signature verification pass |
| Formatting, clippy and fixture syntax | [Formatting](fmt.log), [clippy](clippy.log), [static](static.log): pass; formatting is silent on success, existing clippy warnings remain |

Final fixture sources are retained under [panel/extension](panel/extension/package.json)
and [controlled/extension](controlled/extension/package.json). The native command
was `python3 scripts/acceptance/action-panel-window.py`; the regression command
was `python3 scripts/acceptance/controlled-list-grid-window.py`.

## Calibration and intermediate failures

Earlier captures included varying shadow margins despite a fixed content size,
which invalidated normalized OCR crop comparisons. Panel captures now exclude
shadows (`screencapture -o`) and use content-relative regions. Adding the search
field also moved the mouse-action row center from y=230 to y=246 points.

One full run still failed filtered outside dismissal: its [failed screenshot](intermediate/outside-failed.png)
retains the popup after the attempted click. Diagnostic observations showed
frontmost-process changes between pointer movement and clicking, but do not prove
that every earlier failure had that cause. The acceptance helper now re-raises
the owned window after pointer movement as well as before it. A minimized
[five-click reproduction](focused/reproduction.py) passed ([log](focused.log),
[first closed](focused/outside-0.png), [fifth closed](focused/outside-4.png)),
then the complete final native script passed. No application mouse fix was made
based solely on this failed run. Private diagnostic window/process dumps and
temporary application probes are excluded; probes were removed before the final
bundle and 156-test run.

## Scope and review

A separate read-only reviewer checked search dispatch, raw indices, focus,
submenu and async snapshot handling. It found shortcut conflicts, which were
corrected before the final build. It also identified a misleading stale Return
footer on empty results; the footer, icon and destructive styling now clear in
that state, with a full-window native OCR assertion. While action search is
open, a Form textarea no longer advertises its main-input newline behavior.
Screenshots were manually inspected for filtered/empty states, outside dismissal,
Form preservation and Grid overlay. Final read-only review verified all 67 archived
file hashes, README links, callback counts and footer branches, with no blocking
finding; the reviewer did not operate the GUI or rerun the test suite.

Real IME composition is not accepted by this increment: reusing the IME-aware
input and guarding marked text is implementation evidence only. Native acceptance
exercises Cmd-A; Cmd-C/X/V precedence is covered by unit tests. Exact materials,
typography, all icon/visual combinations, accessibility and full pixel parity
remain open. 
Bridge, parser and full-workspace suites were not rerun for this desktop-only
increment. Cross-Space movement remains unsupported; real multi-display
acceptance and native operations on actual non-UTF-8 filenames remain open.
Store, SaaS production and release work have not started. File hashes are in
[sha256.json](sha256.json).
