# Phase B visual, bounds and actual byte-path checks (2026-11-06)

This archive records a local development bundle and serial, synthetic owned-window
acceptance. It is not a Phase B completion or full Raycast parity certificate.
No personal desktop captures, application databases, executable helpers, clipboard
backups or credentials are archived. Text output has trailing whitespace normalized.

## Changes and accepted behavior

- Shortcut modifiers and keys have outlined badges, the footer has a pointer
  Actions button, Grid selection has a border/radius, and Metadata links have a
  pointer and external-link marker. Form text editing uses the shared IME-capable
  input inside the selected row. Choice-only and empty Forms retain an attached
  keyboard focus target. No account is required.
- [DatePicker acceptance](date-picker.log): editable Date/DateTime text, native
  calendar selection, inclusive bounds, preserved time, cancel/accept and direct
  `Action.PickDate` pass. Host text resets do not emit date changes. Incomplete,
  impossible and out-of-range text stays in a draft across field switches and
  snapshots, with an inline error and zero date callbacks. Actions, including
  custom reset actions, are blocked until the invalid date is corrected; the
  calendar button and direct text correction remain available. IME composition
  must finish before dispatch. Calendar keyboard opening is Option+Return so
  ordinary DateTime spaces remain editable. Native captures/AX/OCR are in
  [date-picker](date-picker/).
- [Form reset](form-reset.log) passes keyboard editing, reset values/errors,
  LocalStorage and OCR. The harness uses keyboard selection after the first
  field's disappearing validation error changes the next row's position.
- [Real Pinyin](ime.log), [result](ime/result.json): main search, ActionPanel
  search and Form composition/commit/cancel/backspace/action guards pass on the
  final bundle. Physical input and original input-source restoration are used.
  This does not certify every IME.
- [ActionPanel](action-panel.log), [result](action-panel/result.json): pointer
  Actions opening, unchanged list behind the popup, mouse callback, shortcuts,
  search, submenu, overflow and ordinary/choice-only/empty Form focus pass on the
  final bundle. The harness focuses the owned header before the first pointer
  test. Earlier runs failed at [footer opening](action-panel-attempt-2.log) and
  [mouse callback](action-panel-attempt-3.log); the latter did not reproduce in
  the final run. A post-click capture now retains the callback's visible state.
  The intermittent missed click is not considered diagnosed or fixed.

## Window bounds: requests must actually settle

[Partial bounds](window-partial/partial-bounds-result.json) passes x-only and
width-only updates, requested and unchanged fields, independent System Events AX
readback and exact restoration. [Physical multi-display](multi-display/multi-display-result.json)
passes the SDK/host path with negative origins and 2x/1x displays, independent AX,
dominant-screen assignment and restoration.

The native helper now waits for four consecutive requested-field readbacks at
50 ms intervals within 1.2 seconds. An AX error or mismatch restores the original
position and size and reports whether restoration was confirmed. This replaces
the previous assumption that AX success meant the window retained its rectangle.
Combined Space/bounds operations remain non-atomic; original geometry is captured
after any Space move. Earlier cross-Space acceptance is in the
[native-polish archive](../2026-11-06-phase-b-native-polish/README.md).

[Straddling result](straddling/straddling-result.json): on macOS 27.2 (26B123),
separate Spaces enabled, built-in `(0,0,1800,1169)` 2x and left external
`(-2560,0,2560,1440)` 1x, the requested `(-400,100) 600×300` rectangle was not
retained. The SDK returned an explicit error and independently verified original
`(240,661) 520×288` geometry was restored. Status is
`unsupported-rectangle-restored`, **not** spanning acceptance. No global Spaces
setting was changed. Arbitrary straddling rectangles remain open.

## Actual non-UTF-8 filename: transport passes, native operations blocked

[Result](binary-path/result.json) uses a temporary owned OrbStack volume and an
existing local `redis:7-alpine` image; it starts no service and removes the volume.
Linux creates the actual filename bytes `696e76616c69642dff2e747874`
(`invalid-<ff>.txt`) and independently reads, renames and unlinks the file.

| macOS/SDK operation | Observed result |
| --- | --- |
| Native listing / stat | Exact name bytes / size 17 returned |
| Native read / create / rename | EINVAL (22) from the mounted filesystem |
| Native unlink | Returned success, but independent Linux check still found the file |
| SDK Buffer file clipboard | Exact complete path bytes roundtrip passed; original clipboard restored |
| Applications / default application | 21 candidates / TextEdit metadata returned; no file-open claim |
| SDK Trash | Rejected; independent Linux check found file still present |
| Linux read / rename / unlink oracle | PASS |

Overall result is **incomplete**, native status **filesystem-blocked**. A successful
unlink return alone is not accepted as deletion. Earlier APFS fixture creation
failed with EILSEQ; this mount exposed a real byte name but still does not supply
a functioning macOS byte-path filesystem. Native byte-path operation acceptance
requires such a filesystem and remains open.

The pasteboard server can discard an invalid/nonexistent `public.file-url` after
the producer exits. The host also writes `dev.xcast.file-url` and uses it as an
SDK read fallback. This preserves the byte URL; it does not make Finder or another
native application able to open the file. [Ordinary clipboard acceptance](clipboard.log)
also passes string/Buffer/file URL with Unicode, spaces, percent and hash. Clipboard
backups stay in memory and restoration checks test ownership before writing.
Extension processes keep their existing untrusted, host-mediated permission
boundary; no direct filesystem capability or Linux proxy was added to the SDK.

## Retained-reference visual comparison

[Eight final-bundle samples](visual/result.json) passed state/OCR checks. The
unchanged synthetic fixture and retained official Raycast 2.11.1/API 2.11.1
references are reused; the official app was not rerun. Both content frames are
normalized to 750×475; only the raw Date reference requires a `(56,56,806,531)`
crop. All other retained references are already content frames.

| State | Comparison |
| --- | --- |
| Dates | [Image](visual/comparison-dates.png) |
| Metadata | [Image](visual/comparison-metadata.png) |
| Action root | [Image](visual/comparison-panel-root.png) |
| Action submenu | [Image](visual/comparison-panel-submenu.png) |
| Action scroll | [Image](visual/comparison-panel-scroll.png) |
| List | [Image](visual/comparison-list.png) |
| Grid | [Image](visual/comparison-grid.png) |

Inspection still finds different materials, font weights, Form header/field
offsets, Metadata/accessory spacing, submenu treatment and footer combinations.
MenuBar visual combinations were not expanded here. The editable numeric dates
plus native calendar are the user's chosen product behavior and differ from the
official expression-entry control. OCR success does not establish pixel parity.
Complete visual alignment remains open.

## Validation

[Desktop tests](desktop-tests.log): **157/157**. [Development bundle](bundle.log),
[fmt](fmt.log), [clippy](clippy.log) (existing warnings), Python syntax and native
[geometry/bounds checks](native-selfchecks.log) (4/12) pass. Independent read-only
review rechecked date ranges, invalid draft pruning and IME dispatch guards with
no definite new issue. Bridge/parser/full workspace suites were not rerun in this
increment. Delivery is local only; GitHub Actions and release signing were not run.

Phase B stays open for complete visuals, arbitrary straddling rectangles and real
native non-UTF-8 operations. Store/C/D remain untouched.
