# Metadata layout continuation — 2026-11-06

Phase B remains open. This increment fixes the stacked List/detail geometry
identified in the [retained official comparison](../2026-11-06-phase-b-continuation/README.md#official-raycast-comparison).
The official app was not reopened. Delivery is local only; Actions has not run.

## Implemented and observed

`List.isShowingDetail` renders the selected detail beside the list, in an
independently scrolling right pane. Each item ID identifies its scroll
container. Metadata titles use a muted left column; values/icons and wrapping
tags align right. Separator rows draw a line. Link handlers attach to the value
region. List titles/subtitles use a one-line ellipsis in detail mode.

All native runs used the final ad-hoc debug bundle, isolated synthetic extensions
and storage, and owned-window captures. GUI acceptance ran serially. Each script
stopped its launcher process and restored the original input source. Runtime
data directories and helper executables are excluded from this archive.

| Check | Evidence and result |
| --- | --- |
| Split layout and Metadata | [Screenshot](metadata/metadata-visible.png): list left, detail right; Status, Actions and Documentation titles/values in columns |
| Explicit IDs | [Native log](native.log), [first top](metadata/first-top.png), [first bottom](metadata/first-bottom.png), [second top](metadata/second-top.png), [second bottom](metadata/second-bottom.png): each starts TOP and reaches BOTTOM |
| Generated IDs | [third top](metadata/third-top.png), [third bottom](metadata/third-bottom.png), [fourth top](metadata/fourth-top.png), [fourth bottom](metadata/fourth-bottom.png): SDK generates `auto:3`/`auto:4`; exact selection asserted; left-pane OCR unchanged before/after detail scrolling |
| No detail and return | [Blank](metadata/blank-detail.png) clears the right pane; [return](metadata/metadata-return.png) restores Metadata |
| Tooltip and callbacks | [Tooltip](metadata/accessory-tooltip.png), [actions](metadata/metadata-actions.png), [empty](metadata/empty-fallback.png), [final state](metadata/result.json): plain tag does nothing; clickable tag, root and empty action each run once |
| Controlled List/Grid regression | [Log](controlled.log), [state](controlled/result.json), [Grid](controlled/grid-item-size-small.png): controlled search/selection, eight small tiles, item/root Cmd+G counts and Cmd+K panel pass |
| Standalone Detail regression | [Log](navigation.log), [pushed Detail](navigation/pushed.png), [returned List](navigation/returned.png): Action.Push/onPush and pop/onPop pass |
| Desktop tests | [153 passed](test.log) |
| Build and bundle | [Build](build.log), [bundle](bundle.log) pass; development ad-hoc signing only |
| Formatting and clippy | [Formatting](fmt.log) passes with empty output; [clippy](clippy.log) passes with existing warnings |

The Metadata harness asserts right-pane OCR separately from the left list and
checks selection IDs through LocalStorage. Early expanded-fixture attempts
exposed two calibration issues: hover was at the icon's edge, and the right-pane
OCR crop cut the first letter off `THIRD TOP`. The final script targets the icon
center and includes the full right-pane text. The passing log above supersedes
those attempts. Synthetic JS, manifests and assets are retained beside captures.

## Independent review and scope

A separate read-only reviewer traced the shared detail renderer and SDK
publication path. Its initial concern about omitted item IDs was withdrawn:
the SDK collector assigns `auto:<index>` before publishing List items, and no
production bypass enabling List detail was found. The final native fixture
additionally exercises two omitted IDs. No concrete production-path defect
was identified by that review.
The final read-only review also checked the expanded fixture, native log,
screenshots, documentation boundaries and all 42 archive hashes, with no
concrete blocking issue found. It did not launch another GUI run.

These captures demonstrate the focused layout correction against a fixed
reference. They do not certify full typography, spacing, image combinations,
hit targets, separator/tag-wrap visuals, or Raycast pixel parity. Native link
opening was not rerun; its earlier acceptance remains historical. Bridge/parser
and full workspace suites were not rerun for this desktop-only increment.

Cross-Space movement remains unsupported. Multi-display acceptance, actual
native operations on non-UTF-8 filenames, other comparative SDK visual
combinations and external-provider acceptance remain open. Store, SaaS
production hardening and release phases have not started. File hashes are in
[sha256.json](sha256.json).
