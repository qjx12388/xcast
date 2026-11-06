# Phase B continuation — 2026-11-06

**Phase B remains open.** The earlier [Phase B archive](../2026-11-06-phase-b/README.md)
is retained as historical evidence. This archive adds real two-Space failure
evidence, final-code regressions, real Cmd+G dispatch, and a first comparison
against installed Raycast 2.11.1.0. All delivery remains local; GitHub Actions
has not run.

## Cross-Space result and final implementation

On macOS 27.2 (26B123), the original singular
`CGSMoveWindowToManagedSpace` symbol was absent. The plural
`CGSMoveWindowsToManagedSpace` existed. An experimental call using
`(UInt32, CFArray, UInt64) -> Void` did not move the owned fixture into the
second real Space within the three-second membership check. See
[the failed run](cross-space-experiment-failed.log) and
[its report](cross-space-experiment-result.json): target `space:4693`, observed
cleanup membership `space:3`.

That experiment is **not the committed implementation**. Its ABI was not
independently confirmed, so the new plural call and the old singular movement
call were removed. The final helper explicitly rejects a different Space,
validates desktop availability before changing fullscreen state or bounds,
and retains same-Space bounds and fullscreen operations. Space enumeration
and membership still use the existing private read APIs. There is no claim
that cross-Space movement works, that all private APIs are stable, or that SIP
caused the observed failure. System security settings were not changed.

Temporary Spaces were removed; [cleanup readback](space-cleanup-result.json)
shows only the original active Space. The final-code cross-Space harness
[skipped with one Space](window-single-space-result.json), restored the owned
window, and did not claim a multi-Space pass. The real two-Space failure above
must not be replaced by that later skip. No destination visual acceptance was
obtained.

The harness now stops/reaps its SDK host before restoring the known owned
window, even when the SDK never reports a pending move. Cleanup failure writes
`failed-cleanup`; PASS is emitted only after cleanup succeeds.
[Five isolated self-check cases](window-cleanup-selfcheck.log) cover success,
skip, initial failure, and cleanup failure without native UI.

## Final-code verification

| Check | Result / evidence |
| --- | --- |
| Desktop build | [Passed](build.log) |
| Ad-hoc debug bundle | [Passed](bundle.log); no release signing claim |
| Desktop tests | [152 passed](desktop-tests.log) |
| Formatting | [Passed](fmt.log), empty output |
| Desktop clippy, all targets | [Passed with existing warnings](clippy.log) |
| Same-Space SDK move/readback | [Passed](window-same-space.log); owned before/after screenshots |
| Fullscreen SDK enter/restore | [Passed](window-fullscreen.log), [result](fullscreen-result.json); invalid desktop rejection preserves fullscreen, independently checked by System Events |
| Final one-Space cross-Space run | [Skipped](window-single-space-skip.log), cleanup verified |
| List item and Grid root Cmd+G | [Passed](cmd-g.log), [state](cmd-g-result.json); observed counts one then two, with no duplicate during the checked interval |

The Cmd+G run used the real keyboard shortcut instead of selecting the action
through Cmd+K. No shortcut production defect was reproduced. Python syntax
checks and the fullscreen fixture's Node syntax check passed. Bridge 250/250,
parser 4/4, and workspace 180/180 remain the preceding archive's results;
they were not rerun in this continuation.

## Official Raycast comparison

The [synthetic fixture](comparison-fixture/package.json), its source/assets,
dependency lock, and [hashes](comparison-fixture-sha256.json) are retained.
The official API CLI [build passed](raycast-build.log) using API 2.11.1 and
React 19.2.0. Node 22.17.1 was below the package's declared 22.22.2 minimum;
these observations establish the displayed samples, not complete SDK runtime
conformance. The unique temporary developer extension was stopped and its
newly created registration directory removed
([cleanup result](raycast-cleanup-result.json)). No account or login was changed.

The same source files were loaded in isolated XCast storage as raw `dist/*.js`.
[XCast capture/OCR results](xcast-capture-result.json) cover all four commands.
Screenshots were inspected to contain only the synthetic command. Raycast's
window content was 750 × 475; XCast's was 620 × 480. Most Raycast captures use
the exact content region, while XCast captures and the initial Raycast Date
capture include window shadows. These are visual observations, not normalized
pixel measurements or an exhaustive comparison.

| Input | Raycast sample | XCast sample | Remaining difference |
| --- | --- | --- | --- |
| Dates | [Fields](screenshots/raycast-dates.png), [dropdown](screenshots/raycast-date-calendar.png) | [Fields](screenshots/xcast-dates.png) | Raycast displays natural-language dates and an expression dropdown; XCast displays numeric editable values and offers the separately accepted native calendar. Calendar is a user-selected product difference. The filename `raycast-date-calendar.png` denotes the inspected dropdown, not a calendar. |
| Metadata | [Sample](screenshots/raycast-metadata.png) | [Sample](screenshots/xcast-metadata.png) | Raycast uses side-by-side list/detail and aligned metadata rows; XCast stacks the list/detail and renders inline metadata. Typography, spacing and hit targets are not equivalent. |
| ActionPanel | [Root](screenshots/raycast-panel.png), [submenu](screenshots/raycast-panel-submenu.png), [overflow](screenshots/raycast-panel-scroll.png) | [Root](screenshots/xcast-panel.png) | Raycast overlays a compact lower-right popup; XCast uses a broad panel. Full submenu/scroll visual parity remains open. |
| Controlled List | [Sample](screenshots/raycast-list.png) | [Sample](screenshots/xcast-list.png) | Both show alpha/beta/gamma with controlled alpha search; header, row height, margins and footer differ. |
| Small Grid | [Sample](screenshots/raycast-grid.png) | [Sample](screenshots/xcast-grid.png) | Both show eight items after Cmd+G; Raycast places labels below near-square cards, while XCast places labels inside taller cards. |

The Date fixture's November 1–3 bounds precede the November 6 test date. The
observed official dropdown offered an expression field and “No Date”; this
sample does not establish all date-expression or candidate-date behavior.
MenuBarExtra received no new official comparison in this continuation.

## Remaining gates

Cross-Space movement needs a working, verified implementation and independent
destination visual acceptance. Complete Metadata/MenuBarExtra/ActionPanel/
DatePicker/List/Grid visual combinations, physical multi-display behavior, and
native operations on actual non-UTF-8 filenames remain open. This machine's
filesystem previously rejected creation of those filenames. No Store, SaaS
production, or release work was started.

Only owned-window/synthetic-extension screenshots are archived. Full-desktop,
Mission Control, Raycast root suggestions, user profile/configuration,
executables, and `node_modules` captures are excluded.
