# Phase B: native material and menu combinations (2026-11-08)

This increment improves extension surfaces and records additional native menu
combinations. Phase B remains incomplete: the measurements below establish
specific behavior and visual samples, not full Raycast parity.

## Changes

- The native window uses blurred backing. Extension surfaces use a translucent
  root; their search field and unselected List rows inherit it. The selected row
  retains its highlight, and the main launcher retains its opaque background.
- Shortcut keycaps have tighter gaps, padding and corner radii. Their measured
  Return-key dimensions remain 18×18 at the normalized comparison size.
- The Metadata split divider extends below the independently scrolling body.
- Menu acceptance covers sections, images, disabled items, a nested menu and
  Cmd-Shift-J. A test-only observer reads recursive actual NSMenuItem properties;
  extension LocalStorage counters independently verify dispatched callbacks.
- Visual and menu screenshots use ScreenCaptureKit with an explicit owned-window
  allowlist and an owned opaque backdrop. Native display backing scale is
  preserved. Menu full-desktop diagnostic capture was removed. A bounded tooltip
  retry now handles a failed owned capture, while retaining the exact OCR check
  and failing the suite if both attempts fail.
- The ActionPanel mouse fixture clicks the current Actions-button center.

No dependency or extension permission boundary changed. Local SDK features
remain usable without an account.

## Final bundle and verification

Final binary SHA256 ([record](bundle-sha256.txt)):
`5ffc128c0a7158687df987c10cfdd2e99badabafbbc922fa352f013a5a0b2169`.

[Desktop tests](desktop-tests.log): **158 passed**, zero failures.
[Build/ad-hoc bundle](bundle.log), [clippy](clippy.log) with existing warnings,
[fmt](fmt.log), [Python syntax and `git diff --check`](verification.log) pass. The menu run compiles
the final Swift capture helper and Objective-C observer. The narrow independent
[surface review](review.txt) found no additional confirmed issue; it did not run
GUI tests and does not certify the whole increment.

All eight native suites below ran serially against that bundle:

| Suite | Accepted scope |
| --- | --- |
| [Visual](visual.log) | Nine owned states, seven reference pairs, OCR, controlled Grid state, surface continuity, divider and pixel assertions. [Measurements](visual/result.json). |
| [ActionPanel](action.log) | Search, main/Form input preservation, keyboard/mouse, submenu/override, overflow, shortcuts and callback counters. [Result](action/result.json). |
| [Physical IME](ime.log) | Actual system Pinyin `com.apple.inputmethod.SCIM.ITABC`: main `prefix-ni hao` → `prefix-你好`, action search and Form `ni hao` → `你好`, cancellation, backspace and composition dispatch guards. [States](ime/result.json). |
| [Components](components.log) | List/Grid/Detail/Form loading, switching and callbacks. [State](components/result.json). |
| [Metadata](metadata.log) | Row/accessory combinations, tooltip, independent scrolling, links/tags, action focus and empty fallback. [Result](metadata/result.json). |
| [DatePicker](date-picker.log) | Native calendar selection plus editable date/time text, invalid drafts, accept/cancel, and custom/default action shortcuts. [Result](date-picker/result.json). |
| [Navigation](navigation-repeat.log) | Action.Push/onPush, Detail Cmd-K/Escape, actual header return/onPop, second push and Cmd-B/useNavigation.pop. One failure preceded [retry](navigation-retry.log) and repeat passes; see below. |
| [MenuBarExtra](menu.log) | Primary/alternate tooltip OCR, loading updates, template/replacement image properties, sections, nested callbacks, Cmd-Shift-J and disabled root/submenu click guards. [Result](menu/result.json). |

The final [primary tooltip](menu/primary-tooltip-ocr.png) and
[alternate tooltip](menu/alternate-tooltip-ocr.png) were visually inspected,
along with the owned section/submenu captures. Navigation callback assertions
are live LocalStorage checks; that script has no result JSON.

## Visual measurements

The retained reference is the existing
[comparison fixture](../2026-11-06-phase-b-continuation/comparison-fixture) and
its sibling captures. Images are converted to sRGB and normalized to 750×475.
All seven final pairs were visually inspected:
[dates](visual/comparison-dates.png), [Metadata](visual/comparison-metadata.png),
[root panel](visual/comparison-panel-root.png),
[submenu](visual/comparison-panel-submenu.png),
[scroll](visual/comparison-panel-scroll.png),
[List](visual/comparison-list.png), [Grid](visual/comparison-grid.png).

| Sample | Reference | Final |
| --- | --- | --- |
| List/Grid chevron bounds | `[22,25,29,38]` | `[22,25,29,38]` |
| List footer left edge | 442 | 443 |
| List primary brightness | 222.975 | 221.725 |
| Return keycap size | 18×18 | 18×18 |
| Metadata divider x / minimum contrast | 284 / 21 | 285 / 9 |
| Grid unselected border contrast / selected chroma | 0 / 0 | 0 / 0 |

The surface regression initially measured search=21, unselectedRow=21 and
body=43, failing the [continuity assertion](surface-regression-red.log).
Removing the opaque child fills yields search=43, unselectedRow=43, body=43,
with selectedRow=52. These are targeted checks, not a whole-window similarity
score. Fonts, spacing, exact blur/material and all visual combinations remain open.

## Native background response

Filtered allowlisted screenshots flatten behind-window NSVisualEffectView and
cannot establish live response. The visual suite's built-in-display probe was
rejected because a foreign layer-20 window overlapped the sample. It remains
unaccepted; the ownership guard was preserved.

A separate [external-display reproduction](material-external-probe.py), run
from the repository root, passes the [dark/light/dark check](material-external.log):
**28.8007 → 59.2232 → 28.8007** median brightness.
The [result](material-external/result.json) records the display at
`(-2560,0)`, 2560×1440, scale 1, and the final bundle hash. The built-in display
was 1800×1169 at scale 2. The reproduction selects a display to the left of the
main display; that setup assumption is explicit in the script.

The live sample is cropped before capture to a 350×1-point strip and never
written as an image. Pre/post checks require only the owned target and backdrop
in the sampled stack. These checks cannot exclude transient interference. This
accepts native background response only, without asserting a matching blur kernel
or whole-window parity.

## Failed attempts and remaining intermittency

- [Navigation first attempt](navigation-first-failed.log) timed out on the second
  onPush after an actual header return. The retained
  [returned page](failed/navigation-header-returned-before-second-push-timeout.png)
  shows the correct root page. Two unchanged reruns passed. No root cause or
  application fix is claimed for that intermittent failure.
- [Menu first attempt](menu-first-failed.log) failed owned tooltip capture.
  The bounded-capture [retry run](menu-retry-failed.log) completed all callbacks,
  image/property checks and alternate tooltip OCR, but both primary tooltip
  capture attempts found no intersecting owned window and the suite failed.
  Its [result](menu-failed/result.json) explicitly reports `itemTooltipOCR: false`.
- A temporary attempt to rearm tooltip tracking through the next menu row
  [failed](menu-tracking-experiment-failed.log): its
  [capture](failed/menu-tracking-experiment-without-tooltip.png) contains the menu
  without a tooltip, followed by invalid retry geometry. That change was reverted.
  The [final run](menu.log) uses the original outside/return pointer sequence,
  passes both exact OCR checks and all callbacks, with no tooltip failure.
  Earlier failures remain unresolved; one final pass is not deterministic proof.

## Retention and boundaries

Only synthetic owned-window PNGs, OCR/AX text, result JSON, observer records and
verification logs are archived. No full-desktop screenshots, data directories,
databases, helper executables, clipboard or input-source backups are included.
Text log trailing whitespace is normalized. Temporary sources are listed in
[artifact-sources.json](artifact-sources.json); committed files are the durable
record.

Full visual parity remains open. Cross-Space/shared-Space movement and spanning
retain their [prior tested scope](../2026-11-07-phase-b-shared-spaces/README.md)
and were not rerun here. Real non-UTF-8 native read/create/rename/delete/Trash
remain blocked by the available filesystems, as recorded in the preceding
acceptance archives. Binary-safe bridge transport does not close that native
filesystem gap. No filesystem proxy or broader permissions were introduced.

Bridge/workspace tests were not rerun for this desktop-only increment. Store,
Phase C/D and GitHub Actions were not started. Delivery is a local commit only.
