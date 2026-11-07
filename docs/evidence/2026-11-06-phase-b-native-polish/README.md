# Phase B native polish and hardware acceptance (2026-11-06)

This archive records the tested scope; it is not a complete Raycast compatibility certificate.
All GUI runs were serial and used synthetic, owned fixtures. No Mission Control or
personal desktop screenshots are retained. Delivery is a local commit only.

## Cross-Space and physical displays

- [Active target](cross-space-active/cross-space-result.json): SDK move from built-in
  Space 3 to external active Space 4740; independent destination screenshot/OCR,
  native membership and restored source checks passed.
- [Inactive target](cross-space-inactive/cross-space-result.json): SDK move from
  Space 3 to temporary same-screen Space 5759, observe destination via Ctrl+Right,
  return and independently verify source. The temporary Space was removed after
  acceptance; original Spaces 3 and 4740 remain. The first attempt exposed that AX
  omits inactive-Space windows; retaining an optional AX handle and allowing
  desktop-only moves without one fixed the return path.
- [Physical multi-display](multi-display/multi-display-result.json): built-in
  `(0,0,1800,1169)` at 2x and left external `(-2560,0,2560,1440)` at 1x, separate
  Spaces enabled. SDK and independent AX checks passed external positions
  `(-2460,1179) 600×200`, `(-650,100) 600×300`, built-in `(100,100) 600×300`, and
  restoration to `(240,661) 520×288`. Owned screenshots are retained.

The tested OS is macOS 27.2 (26B123). Movement uses a private SkyLight bridged
operation resolved from the loaded image's symbol table. AX permission, regular
application, window PID/layer and destination user-Space checks precede movement;
unavailable ABI fails explicitly. A three-second timeout can precede late
completion. Combined Space/bounds changes are not atomic: AX failure after a
successful move can leave partial success. Cross-release ABI stability is unverified.
The tested straddling rectangle `(-400,100) 600×300` was ignored by AppKit even
though AX returned success; an independent AppKit reproduction agreed. Arbitrary
cross-screen straddling geometry is not accepted. Synthetic dominant-intersection
geometry checks are separate from this physical evidence.

Harnesses: [window-management.py](../../../scripts/acceptance/window-management.py),
[SDK cross-Space fixture](../../../scripts/acceptance/window-management-cross-space-sdk-fixture.mjs),
[SDK multi-display fixture](../../../scripts/acceptance/window-management-multi-display-sdk-fixture.mjs).
Run `--cross-space`, `--cross-space --inactive-space`, or `--multi-display` serially.
The inactive harness requires exactly two user Spaces on the source screen with
source first; it never creates or removes Spaces automatically.

## Real system Pinyin

[IME result](ime/result.json) and [log](xcast-b-final-ime-window.log) cover main
search, action search and Form text input. Physical keycodes type `n i h a o`;
Space commits `你好`. Assertions cover composition, commit, Escape cancellation,
backspace and no unintended action execution. Screenshot evidence is owned-window
only. The original input source is restored. This does not claim every IME.

TIS selection alone did not activate the app's NSTextInputContext; the harness
selects Pinyin/ABC then uses Ctrl+Space while the owned window is focused.
Production marked selection now converts UTF-16 offsets relative to replacement
text; a unit regression covers non-ASCII prefix/replacement offsets.
[Harness](../../../scripts/acceptance/ime-window.py).

## Retained-reference visual comparison

The [unchanged synthetic fixture](../2026-11-06-phase-b-continuation/comparison-fixture/)
and official Raycast 2.11.1.0/API 2.11.1 screenshots from the preceding archive are
reused. [Current result](visual/result.json) captures eight final-bundle states.
The official app was not rerun this round. Images below normalize both content
frames to 750×475; XCast originals are retained at 2x. OCR checks presence and
state, not pixel equality.

| State | Side-by-side image |
| --- | --- |
| Date form | [Comparison](visual/comparison-dates.png) |
| Metadata | [Comparison](visual/comparison-metadata.png) |
| Action root | [Comparison](visual/comparison-panel-root.png) |
| Action submenu | [Comparison](visual/comparison-panel-submenu.png) |
| Action scroll | [Comparison](visual/comparison-panel-scroll.png) |
| List | [Comparison](visual/comparison-list.png) |
| Grid | [Comparison](visual/comparison-grid.png) |

Changes include neutral dark backgrounds, compact extension header, split detail,
metadata columns, preserved narrow-row accessories, smaller action popup and
search input, footer pills and labels outside Grid tiles. Materials, exact font
weights, shortcut keycaps and some icon/metadata spacing still differ. Full visual
parity and MenuBarExtra combination parity remain open. The native calendar with
editable text is the user's explicit product choice; the retained official date
reference uses expression entry instead. [Capture harness](../../../scripts/acceptance/visual-comparison-window.py).

## Final-bundle native regressions

- [ActionPanel result](action-panel/result.json): filtering, empty results, main
  List query/Form draft preservation, keyboard and pointer navigation, submenu,
  overflow, dynamic override and focus restoration passed.
- [Metadata result](metadata/result.json): tooltip, plain/clickable tags,
  root/empty callbacks, four explicit/generated-ID detail transitions and
  independent scrolling passed; empty detail clears the right pane.
- [DatePicker log](xcast-b-final-date-picker-window.log): text editing, native
  calendar selection, DateTime preservation, cancel/accept and direct
  Action.PickDate passed. Owned modal screenshots and AX/OCR snapshots are in
  [date-picker](date-picker/).
- [Controlled List/Grid result](controlled-list-grid/result.json): search,
  selection, dynamic props and exactly-once item/root shortcut callbacks passed.
- [Small Grid result](grid-small-labels/result.json): eight columns, title/subtitle
  ellipsis, accessories, root/section aspect ratios and keyboard selection
  `wide-0 → wide-8 → wide-16 → tall-0 → wide-23` passed. The compact viewport
  requires pointer scrolling to inspect labels below a tall 3:4 tile.
- [Component/loading result](components-loading/result.json): List/Grid/Detail/Form
  navigation, loading transitions and callbacks passed. The final snapshot is
  `{component:"list",loading:false,callbackCount:3,lastAction:"list"}`. The
  two-column square Grid is taller than this viewport; separate assertions scroll
  to its header or lower action row.
- [MenuBar result](menu-bar/result.json): status title/help, loading-to-ready,
  primary/Option alternate callbacks and exact tooltip OCR passed. The
  [native observer](menu-bar/native-status-images.jsonl) independently records
  item images/toolTip properties and initial/replacement template images
  (18×18 → 12×18). AX points must be scaled to primary-display screenshot pixels
  before OCR. The earlier unscaled run failed tooltip OCR; the calibrated run
  passes. Full-desktop captures and their OCR crops are deliberately excluded
  because they include personal desktop content. This is focused behavior
  evidence, not complete MenuBar visual-combination parity.

Harness calibration follows the new geometry: content OCR excludes the footer,
metadata OCR includes the heading, and expected footer text uses the compact
action label. The calendar harness explicitly raises the owned window and waits
before clicking; its first run did not select the requested day. No calendar
production change was made during this regression round. These checks retain
callback/storage oracles alongside visual assertions.

## Build and review

Final production build and ad-hoc bundle passed; desktop tests **157/157**, clippy
(existing warnings), fmt and diff whitespace checks passed. Native self-checks
passed four geometry and six bounds assertions. Independent final read-only review
found no new definite blocker after the empty-bounds/AX permission fixes; private
ABI stability and asynchronous partial success remain documented limitations.
Logs retain the outputs with trailing whitespace and empty trailing lines
normalized for Git. This is not release signing.

Real operations on non-UTF-8 filenames remain unaccepted on this filesystem
(EILSEQ when creating the fixture), despite prior binary-safe transport and native
CFURL byte-roundtrip checks. Phase B stays open; Store/C/D have not begun.
