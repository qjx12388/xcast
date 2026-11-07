# Phase B action and Metadata increment (2026-11-06)

This archive retains synthetic owned-window captures, results and logs. It contains
no personal desktop captures, application databases, executable helpers, clipboard
backups or credentials. This is an incremental acceptance record, not a Phase B
completion certificate.

## Behavior and visual changes

- Metadata alternates neutral row backgrounds, uses compact labels/tags and a
  semibold link, and leaves space below the block. A detail List caps accessories
  at 30% of the row, keeping leading accessories intact and clipping trailing
  ones so titles/subtitles retain space, as in the retained reference.
- Action root search says “Search for actions...”; submenu search says “Search...”.
  Submenus retain an ellipsis without an extra chevron. Default shortcuts show
  separate compact keycaps: List/Grid/Detail Return and Cmd+Return; Form
  Cmd+Return and Cmd+Shift+Return. Explicit alternative shortcuts still work.
- Shortcut submission shares the native/host submit path. PickDate opens its
  native dialog and SaaS/MCP actions reach their host handlers. A temporary action
  index avoids changing persistent selection when an action emits no React
  snapshot. Date draft and IME guards remain in that shared path.

## Verification

Desktop tests: **158 passed**. Development bundle, fmt, clippy (existing warnings),
Python syntax and available static fixtures pass. Native suites run serially.
Default shortcut rules have unit coverage for List/Grid/Detail/Form; direct native
first/second default-shortcut acceptance covers List and Form.

- [ActionPanel](action-panel.log), [result](action-panel/result.json): full panel
  regression, List first/second defaults while closed/open, Form secondary with
  draft preservation, then Return and Cmd+Return primary actions. Independent
  counters require both primary callbacks rather than reusing an old success flag.
  This full run precedes only the final default-keycap string normalization;
  the visual run below uses the final bundle.
- [Metadata](metadata.log), [result](metadata/result.json): narrow accessory
  clipping, leading icon tooltip, tags, root/empty actions, four long details,
  independent scrolling and blank-detail clearing.
- [Dates](date-picker.log), [result](date-picker/result.json): editable text and
  native calendar, bounds/draft guards and PickDate custom/default shortcuts.
- [Physical Pinyin](ime.log), [result](ime/result.json): main/action/Form native
  composition/commit/cancel/backspace and input-source restoration.
- [Host account actions](host-actions.log):
  login Cmd+Return and Register Cmd+Shift+Return, followed by form Cmd+Return,
  plus forgot/verify/reset. Requests originate in the isolated UI and exact bodies
  are checked against a loopback stub; this is no production-service claim.
- [Visual states](visual/result.json): eight states and seven normalized pairs
  reuse the unchanged synthetic fixture and retained Raycast 2.11.1/API 2.11.1
  captures. OCR verifies rendered state, not equality. The immutable fixture has
  an invalid PNG checksum; valid footer-icon evidence remains in the prior archive.

The SaaS harness previously clicked the first field again after moving Down,
overwriting Email with the password. It now focuses each actual inline 56-point
row beneath the 45-point header; exact HTTP-body assertions remain intact.

## Remaining acceptance boundaries

Materials, exact font metrics, footer and MenuBarExtra combinations still need
complete visual comparison. Editable numeric dates plus native calendar remain
the user-selected difference from Raycast expression entry. Full parity is open.

The [bounds/byte-path archive](../2026-11-06-phase-b-bounds-byte-paths/README.md)
remains authoritative: macOS 27.2 with separate Spaces relocates the tested
`(-400,100) 600×300` straddling rectangle; XCast rejects and verifies restoration.
Ordinary physical dual-display and active/inactive Space moves retain their
recorded passes, but arbitrary straddling is unaccepted and Space/bounds changes
are non-atomic. No global Spaces setting was changed.

Actual `ff` filename bytes on the owned OrbStack mount passed macOS list/stat and
SDK Buffer clipboard transport. Native read/create/rename returned EINVAL;
unlink reported success without deletion according to an independent Linux
oracle; Trash rejected. Linux operations passed and the volume was removed.
A filesystem supporting actual macOS byte-path operations is still required for
native acceptance. No Linux proxy or permission expansion was introduced.
Store/C/D and GitHub Actions remain unstarted; delivery is local only.
