# Phase B visual alignment increment (2026-11-06)

This archive covers a local development bundle and serial, synthetic owned-window
acceptance. No personal desktop captures, application databases, executable
helpers, clipboard backups or credentials are retained. Text artifacts have
trailing whitespace normalized. It is not a Phase B completion certificate.

## Visible changes

- Compact outlined shortcut badges, semibold List/Grid and action labels,
  neutral detail separator and Grid tiles, and adjusted Grid spacing.
- Form header and field sizing; the native calendar and editable Date/DateTime
  controls remain available together, as requested.
- A bordered footer command pill with the command manifest icon overriding the
  extension icon; the cache clears on return to host views. Extension-root
  canonicalization handles `/tmp` aliases without broadening icon confinement.
- Action surfaces, selection contrast, search separator, submenu ellipsis and
  nested Return-badge treatment now follow the retained reference more closely.

## Reference comparisons

The unchanged synthetic comparison fixture and retained official Raycast
2.11.1/API 2.11.1 captures are reused; the official app was not rerun. Content
frames are normalized to 750×475. Only Date requires the raw reference crop
`(56,56,806,531)`; other references already contain their content frames.
[Eight states](visual/result.json) passed state/OCR checks, including an independent
LocalStorage oracle for the controlled Grid. These checks establish rendered
state and captures, not visual equality.

| State | Side-by-side image |
| --- | --- |
| Dates | [Image](visual/comparison-dates.png) |
| Metadata | [Image](visual/comparison-metadata.png) |
| Action root | [Image](visual/comparison-panel-root.png) |
| Action submenu | [Image](visual/comparison-panel-submenu.png) |
| Action scroll | [Image](visual/comparison-panel-scroll.png) |
| List | [Image](visual/comparison-list.png) |
| Grid | [Image](visual/comparison-grid.png) |

Materials, exact font metrics, Metadata row/accessory spacing, footer combinations
and MenuBarExtra visual combinations still differ or lack complete coverage.
The requested editable numeric dates plus native calendar also differ from the
reference's expression-entry control. Complete visual parity remains open.

The retained comparison fixture's `assets/icon.png` has an invalid PNG IDAT
checksum. GPUI rejects it; it was not modified and image validation was not
weakened. The blank XCast footer icon in these comparisons is therefore not the
valid-icon rendering oracle. The separate ActionPanel fixture uses valid PNGs
and independently checks command override, manifest fallback and clearing on
host Diagnostics. Screenshot pixels are converted from their embedded display
ICC profile to sRGB before color assertions.

## Input calibration

The [failed full run](action-panel-missed-click.log) retains
[before](action-panel-missed-click/mouse-before.png) and
[after](action-panel-missed-click/mouse-after.png) captures: the target row was
hovered, but its callback did not run. A minimized open/click/callback loop
[failed on click 4](mouse-probe-before.log) with no Control/Command/Shift/Option
flags set. Changing only the down/up interval to 80ms
[passed 12 consecutive callbacks](mouse-probe-after.log). Posting CGEvents is
asynchronous; the shared acceptance helper now gives AppKit a nonzero press
interval. No action callback assertion or production event handler was weakened.
The permanent ActionPanel regression requires three independent single-click
callbacks; it never retries a failed click.

## Native behavior and platform limits

[DatePicker log](date-picker.log) and [owned captures](date-picker/) cover text,
calendar, inclusive bounds, DateTime cancel/accept/time preservation, invalid
and out-of-range draft retention, zero invalid callbacks and action guards.

The [bounds/byte-path archive](../2026-11-06-phase-b-bounds-byte-paths/README.md)
remains authoritative for physical displays and actual byte filenames. On the
current macOS 27.2 configuration with separate Spaces, AppKit relocates the tested
straddling rectangle. XCast explicitly rejects it and verifies rollback; arbitrary
cross-display straddling remains unaccepted. Cross-Space active/inactive target
movement and ordinary physical multi-display rectangles retain their prior
passing evidence. Combined Space/bounds changes remain non-atomic.

Linux created the actual invalid UTF-8 filename in an owned temporary OrbStack
volume. macOS list/stat and SDK byte clipboard passed; native read/create/rename
returned EINVAL, unlink returned success without deleting according to the Linux
oracle, and Trash rejected. The volume was removed. This is filesystem-blocked
native acceptance, not a complete byte-path operation pass. No Linux proxy or
new extension filesystem authority was added. Local features require no account;
extension processes retain the documented untrusted permission boundary.

## Validation

[Desktop tests](desktop-tests.log): 157/157. [Development bundle](bundle.log),
[fmt](fmt.log) and [clippy](clippy.log) pass (existing clippy warnings).

The final development bundle passed these suites serially:

| Suite | Result and retained evidence |
| --- | --- |
| Retained-reference visual capture | [Log](visual.log), [eight states](visual/result.json), seven side-by-side images above; state/OCR checks, not parity |
| ActionPanel | [Log](action-panel.log), [result](action-panel/result.json); three independent single clicks, keyboard/search/submenus/scroll/override, List/Form preservation, choice-only/empty Form focus, footer icon override/fallback/clearing |
| DatePicker | [Log](date-picker.log), [owned captures](date-picker/); text/calendar, bounds, invalid drafts and action guards |
| Form reset | [Log](form-reset.log), [edited](form-reset/edited-form.png), [reset](form-reset/reset-form.png); independent LocalStorage and OCR confirm Alpha/Beta restoration and error clearing |
| Real Pinyin | [Log](ime.log), [observations](ime/result.json), [owned captures](ime/); physical keycodes in main search, action search and Form, composition/commit/cancel/backspace, no unintended dispatch |

The ActionPanel result records mouse count 3 and footer sRGB pixel counts of
1296 for the command override, 1296 for the extension fallback, and zero for
both on host Diagnostics. These are independent rendering checks using valid
PNG fixtures, distinct from the invalid retained comparison icon.

Changed Python harnesses also pass AST syntax checks and the available
ActionPanel/Form reset static-fixture checks; see [static validation](static-validation.log).
Delivery is local only. Full workspace, production signing and GitHub Actions
are not certified by this increment. Store/C/D remain untouched.
