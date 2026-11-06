# Grid layout continuation — 2026-11-06

Phase B remains open. This increment addresses the content/label geometry
identified in the [previous official Raycast comparison](../2026-11-06-phase-b-continuation/README.md#official-raycast-comparison).
Delivery is local only; GitHub Actions has not run.

## Implemented and observed

Grid content now has its own rounded tile with a selected outline. Titles,
subtitles and trailing accessory icons sit below it, within each column.
The tile uses the section aspect ratio, then the root ratio, then square.
Long labels render a visible ellipsis on one line. A GPUI nowrap measurement
cache previously caused clipping without an ellipsis; using normal whitespace
with a one-line clamp lets the measured width update.

All native runs used the ad-hoc debug bundle, isolated synthetic extensions
and storage, and owned-window captures. Root ran GUI acceptance serially;
each harness stopped its process and restored the original input source.

| Check | Evidence and observed result |
| --- | --- |
| Controlled List/Grid | [Log](controlled.log), [state](controlled/result.json): search/selection updates, Cmd+G List item once, Grid root twice total, Cmd+K panel |
| Eight square tiles | [Screenshot](controlled/grid-item-size-small.png): eight separate tiles, labels below and selected B outlined |
| Root ratio and long labels | [Screenshot](labels/grid-small-labels.png): eight 3:2 tiles, title/subtitle ellipsis and trailing stars contained within columns |
| Section override | [Screenshot](labels/grid-wide-sections.png): 24 items, eight columns, section 16:9 overrides root 3:2 |
| Keyboard and scrolling | [State sequence](labels/result.json): wide-0 → wide-8 → wide-16 → tall-0 → wide-23; [tall](labels/grid-tall-section-scrolled.png) shows three 3:4 tiles with labels visible; [return](labels/grid-wide-section-return.png) shows selected wide-23 |
| Tooltips | [Log](tooltip.log), [List icon](tooltip/list-icon-tooltip.png), [legacy List accessory](tooltip/list-legacy-accessory-tooltip.png), [Grid content](tooltip/grid-content-tooltip.png), [Grid accessory](tooltip/grid-accessory-tooltip.png): actual hover and OCR |
| Desktop tests | [153 passed](test.log), including section/root/default ratio regression |
| Desktop build and bundle | [Build](build.log), [bundle](bundle.log): passed; development ad-hoc signing only |
| Formatting and clippy | [Formatting](fmt.log) passed with empty output; [clippy](clippy.log) passed with existing warnings |

The retained [initial label screenshot](labels-before-ellipsis/grid-small-labels.png)
shows clipping before the final one-line clamp fix. That preliminary run failed
because the OCR expectation required an offscreen section heading; the next
attempt also revealed Vision reads `tall-0` as `tall-O`. Final acceptance checks
the exact selected ID in LocalStorage and OCRs the visible `tall-1` and subtitle.
The [final log](labels.log) and final screenshots above supersede those attempts.
Synthetic JS and manifests are retained beside each capture. File hashes are
in [sha256.json](sha256.json).

## Independent review and regression correction

A separate read-only reviewer checked the code and archived Grid screenshots.
The review caught a shared-renderer regression: the legacy List `accessoryIcon`
had moved into the title row. The final code retains its original outer-column
placement below the title; only Grid places it beside the title. The same image
ID, size and tooltip are preserved. The reviewer confirmed that code correction.
The rebuilt final bundle passed all four hover/OCR checks, including the added
legacy List accessory fixture. Root inspected that screenshot and confirmed the
star below the List title. Final desktop tests, build, bundle, fmt and clippy
were rerun after the correction. The final independent review confirmed the
code, documentation and four tooltip captures agree, with no further concrete
blocking issue found. The controlled and section screenshots above
exercise the unchanged Grid geometry from the preceding run in this increment.

## Scope of the result

The official app was not reopened in this increment. The previous archive's
Raycast screenshot is the fixed reference; current captures show the geometry
improvement, not a new official-app run or full visual parity. Launcher size,
spacing, typography, image scaling/quality and other view combinations still
need comparison. Bridge/workspace/export checks were not rerun for this
desktop-only change; their previous results remain historical.

Cross-Space movement remains explicitly unsupported. Multi-display acceptance,
actual native operations on non-UTF-8 filenames, other comparative SDK visual
combinations and external-provider acceptance remain open. Store, SaaS
production hardening and release phases have not started.
