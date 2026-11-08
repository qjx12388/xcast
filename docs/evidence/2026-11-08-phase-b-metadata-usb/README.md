# Phase B: measured visual alignment and mounted USB probe (2026-11-08)

This increment closes specific visual defects in document order: Metadata,
MenuBarExtra, ActionPanel, DatePicker, then List/Grid samples. It does not certify
complete Phase B or whole-window Raycast parity.

## Changes

- Markdown H1 text uses 27.5pt; the Metadata split divider uses a translucent
  white border. Date fields have a 12pt corner radius. Editable numeric date/time
  fields and the native calendar remain the user-selected behavior.
- Native menus omit empty and recursively empty sections. A divider precedes a
  section heading when earlier content exists; no extra divider follows the
  section. The retained Raycast menu combination establishes that placement.
- ActionPanel rows use 8pt horizontal padding and updated panel/selection fills.
  Translucent keycap borders remain visible over the selected row. A 4pt margin
  below the scroll viewport keeps its final keyboard-selected row aligned with
  the reference while preserving the short submenu position. Top padding belongs to the scroll
  viewport so preceding content can paint to the panel edge when scrolled; the
  parent retains only bottom padding. Direct child indexes stay unchanged.
- Visual acceptance adds measured heading/divider, keycap contrast and action
  text-bound assertions. `--only` follows the plan's component order. The
  Metadata tooltip OCR uses a bounded region because full-window OCR merged the
  tooltip and heading; the exact tooltip assertion remains.

The synthetic wheel helper waits 100ms after asynchronous HID posting before
exiting; no retries or relaxed assertions were introduced.

No dependency, extension permission boundary or account requirement changed.

## Measurements

The retained comparison fixture and screenshots are under
[2026-11-06-phase-b-continuation](../2026-11-06-phase-b-continuation).
Owned captures are normalized to 750×475; the metrics concern those fixed samples.

| Sample | Reference | Current |
| --- | --- | --- |
| Metadata heading bounds | `[303,85,580,109]` | `[303,85,582,109]` |
| Metadata divider x / minimum contrast | 284 / 21 | 285 / 24 |
| Selected shortcut border contrast | 37.5 | 34.0 |
| Root panel text bounds | `[409,232,497,244]` | `[410,232,499,244]` |
| Submenu text bounds | `[409,396,494,405]` | `[410,396,496,405]` |
| Scrolled last-row text bounds | `[409,396,531,405]` | `[410,396,535,405]` |
| Preceding-row fragment y bounds | `[187,189]` | `[188,189]` |

All seven component reference pairs and the native menu root/submenu captures
were visually inspected. The final Metadata and panel-scroll comparisons were inspected again.
The reference fixture's blank command icon has an invalid PNG checksum; it is
not evidence of a renderer failure. DatePicker presentation intentionally differs
from Raycast's natural-language field. Filtered captures flatten live material
and cannot prove blur equivalence. The List/Grid material probe was rejected by
its occlusion guard (`aggregateResponseAccepted: false`); the preceding accepted
external-display background-response evidence retains its own scope.

## Failed checks retained

[Selected-keycap red evidence](selected-keycap-red.log) measured contrast 1.0
before the border fix. [Scrolled-row red evidence](scrolled-row-red.log) measured
the last row 4pt too low. The failed padding attempt is preserved in
[its log](scroll-padding-attempt-failed.log) and
[captures](scroll-padding-attempt-failed): adding bottom padding moved the short
submenu up 4pt and did **not** fix the final long-list row. GPUI aligns the active
child to viewport bounds including padding; using an outside margin fixes both
measured states. The unchanged assertions catch that regression.

The first Metadata tooltip OCR failure and ActionPanel wheel-scroll failures
also remain archived. Earlier unchanged full ActionPanel runs passed twice;
that alone does not resolve intermittent event delivery. The later
[delivery investigation](wheel-investigation.md) preserves the rejected timing
and routing hypotheses, the source-lifetime mitigation and its limited scope.

## Scroll top-edge follow-up

The new [assertion failed before the fix](top-fragment-red.log) because the
preceding action was completely clipped. Moving the parent top padding into the
existing scroll viewport passes [the same assertion](top-fragment-padding.log)
without changing root/submenu/final-row measurements or the child structure used
by keyboard scrolling. The [final comparison](top-fragment-padding/comparison-panel-scroll.png)
was inspected directly. The fragment is at reference y187–189/current y188–189.
This checks bright pixels and vertical extent in one fixed fixture, not row identity.

## REA investigation availability

The user-authorized REA MCP call attempted to open the installed
`/Applications/Raycast.app/Contents/MacOS/Raycast`. The local file exists, but
the connected server returned `target_unavailable`/ENOENT. Its session reports
Linux/arm64 and all native macOS observation capabilities unavailable
(`unsupported_host`); no deep provider is configured. The bounded
[availability summary](rea-availability.json) and [complete session response](rea-session.json) preserve server identity and these
limitations. No binary was opened, no native session needed closing, and no REA
rendering conclusion was inferred. Local owned-window acceptance continued.

## Verification and bundle identities

Desktop tests pass **159/159**; build/ad-hoc signing, fmt, clippy (existing
warnings), Python syntax and source/document diff checks pass. The [separate review](review.md)
found no definite new defect and records the coverage limits.

The [ten serial batches](serial-release-status.json) passed before the top-edge
padding follow-up, in the plan's component order:

| Batch | Scope | Result |
| --- | --- | --- |
| metadata-release-visual | Metadata heading and divider comparison | Pass |
| metadata-release | Accessories, tooltip and native callbacks | Pass |
| menu-release | Native menu combinations, separators and callbacks | Pass |
| panel-release-visual | Root, submenu, keycap and final-row comparison | Pass |
| action-release | Full ActionPanel, wheel, search, List/Form input and callbacks | Pass |
| dates-release-visual | Date form retained comparison | Pass |
| date-picker-release | Native calendar, editable text, PickDate, min/max and drafts | Pass |
| collections-release-visual | Fixed List/Grid comparisons | Pass |
| ime-release | Real system Pinyin in main/ActionPanel/Form | Pass |
| components-release | View switching, loading, callbacks and LocalStorage | Pass |

After the padding-only follow-up, the final rebuilt bundle passes
[top-edge visual comparison](top-fragment-padding/result.json), plus
[full ActionPanel and real Pinyin](top-fragment-status.json). Those final
functional suites cover wheel scrolling, search, submenu/override/callbacks,
input preservation, Pinyin commit/cancel/backspace and dispatch guards.
Unaffected menu/Metadata/date/collection suites were not repeated after that
last layout-only change. The earlier navigation acceptance retains its scope.

The final debug ad-hoc development bundle is identified by
[bundle-sha256.txt](bundle-sha256.txt):
`49a106bbe3ff56eeaaa4c65f90833eda327d637d28da61eb94d96a2dd3ac3d58`.
This is not a distribution-signed or notarized release. Evidence filenames using
`release` refer to a verification batch, not a release build. The ten-batch and
48/48 first-wheel-event evidence belongs to the preceding clean bundle
`66e3aaf43123e3d734bbf5e023411447e8ac0e0d33ee3a12e838d89bed941367`,
retained in [bundle-pre-top-fragment-sha256.txt](bundle-pre-top-fragment-sha256.txt).
Temporary `WHEEL_PROBE` instrumentation is absent from both clean bundles.

Only owned top-level screenshots, JSON, logs and text were copied from native
suite output; runtime data and binaries were excluded. Source directories are
recorded in [artifact-sources.json](artifact-sources.json). Wheel diagnostic
sources/patches are evidence, not production code. Raw tool output and diagnostic
patch context retain their original whitespace; diff whitespace checks apply to
source and documentation, excluding these generated evidence files. The [wheel investigation](wheel-investigation.md)
distinguishes measured improvement from unresolved event-delivery cause and
physical hardware behavior.

## USB filesystem result

The user-mounted `/Volumes/test` is Journaled HFS+, as recorded by
[diskutil](usb-diskutil.txt). The [native probe](native-filesystem-probe.py)
created files only inside its own temporary directory and removed that directory.
Valid-name create/read/stat/rename/unlink passed.

The [result](usb-result.json) shows invalid bytes `ff`, `c328` and `80` becoming
ASCII percent strings in actual directory entries. For example,
`invalid-\xff.txt` lists as `invalid-%FF.txt`. Raw aliases can be read, renamed
and deleted, but the requested filename bytes are not preserved. SDK operations
on an actual invalid-byte entry were therefore not run. This USB drive cannot
close the remaining native byte-preservation requirement. No disk was reformatted,
driver installed, service created or permission expanded.

The preceding OrbStack evidence remains unchanged: macOS list/stat and SDK byte
clipboard passed; native read/create/rename returned EINVAL and unlink did not
remove the entry, while an independent Linux oracle passed. A macOS-accessible
filesystem that actually preserves these bytes is still required.

## Remaining scope

Complete materials/blur, exact fonts/spacing/footer and every visual combination
remain unaccepted. The scrolled-panel top-edge defect is now fixed for the retained
fixture; its presence/vertical-bound assertion does not prove row identity, all
view sizes or every scroll state. Separator-only menu sections remain unverified. Cross-Space and shared-Space spanning retain the
previous [recorded configuration](../2026-11-07-phase-b-shared-spaces/README.md);
they were not rerun here. Real non-UTF-8 native file operations remain open.
Store/C/D and GitHub Actions remain unstarted; delivery is local only.
