# Phase B: unlocked native regression (2026-11-08)

This supersedes the locked-console pending result in the
[header/footer/Grid checkpoint](../2026-11-07-phase-b-footer-grid/README.md).
The final development bundle passes the focused native suites below. Phase B
remains incomplete; these samples do not establish complete Raycast visual parity.

## Changes

- Footer primary text is semibold white and the child gap is 6pt. The preceding
  centered chevron, neutral Actions label and neutral Grid borders are retained.
- A real header-click regression exposed a missing Detail back button: the
  shared header only handled List/Grid/Form, leaving Detail with a mode label
  and search field. Detail now has the existing navigation button and the same
  45pt no-search header as Form. An attached hidden input preserves action focus.
  The existing pop/close handler and Form choice-only focus path are reused.
- The visual harness waits for the reopened root action panel before scrolling.
  Measurement tolerances and retained reference images were not weakened.

## Final bundle and checks

[Desktop tests](desktop-tests.log): **158 passed**, zero failures.
[Build/ad-hoc bundle](bundle.log), [clippy](clippy.log) (existing warnings),
`cargo fmt --check`, `git diff --check`, and touched Python syntax checks pass.
No dependency or permission boundary changed. Local features require no account.
[Independent read-only review](review.txt) found no definite code blocker or
unsupported acceptance claim; it did not rerun the native suites.

Final `xcast-desktop` SHA256 ([record](bundle-sha256.txt)):
`c798339402538be9091a384ed169e286724b033770930d98737538c98ec84f45`.
All five native suites used this bundle, serially under the root agent:

| Suite | Result and retained scope |
| --- | --- |
| [Visual](visual.log) | Nine owned-window states, seven retained-reference pairs; OCR, controlled Grid state and sampled pixel assertions pass. |
| [Navigation](navigation.log) | Action.Push/onPush, Detail Cmd-K panel/Escape, actual header click/onPop, second push and Cmd-B/useNavigation.pop pass. LocalStorage assertions observe callback state. |
| [ActionPanel](action.log) | Search, preserved main/Form input, Cmd-K/Escape, keyboard/mouse, submenu/override, overflow and default shortcuts pass; independent counters and footer icon checks are in [result.json](action/result.json). |
| [Physical IME](ime.log) | System Pinyin `com.apple.inputmethod.SCIM.ITABC`: main `prefix-ni hao` → `prefix-你好`, action search and Form `ni hao` → `你好`; cancellation, backspace and composition dispatch guards pass. [States](ime/result.json). |
| [Components](components.log) | List/Grid/Detail/Form switching, loading transitions, action callbacks and LocalStorage assertions pass. [Final state](components/result.json). |

Final temporary artifact sources: `/private/tmp/xcast-visual-comparison-n8_xehne`,
`/private/tmp/xcast-navigation-callback-gyk0j21u`,
`/private/tmp/xcast-action-panel-window-ws08eur6`,
`/private/tmp/xcast-ime-bd7c055j`, and
`/private/tmp/xcast-components-loading-window-8vx1r7j0`.
Only synthetic owned-window PNGs, OCR, result JSON and verification logs are
retained. No desktop captures, databases, helper executables, clipboard backups
or input-source backups are included. Log trailing whitespace is normalized.

Final screenshots inspected include [Detail actions](navigation/detail-actions.png),
[header return](navigation/header-returned.png), ActionPanel root/scroll/search/
submenu/override/Form states, IME composing/committed main/action/Form states,
and Detail ready/loading/loaded/callback states. Navigation has no result JSON;
its log and screenshots accompany the script's live callback assertions.

## Visual comparison

The fixed reference is the preceding
[comparison fixture](../2026-11-06-phase-b-continuation/comparison-fixture)
and its sibling screenshots. Images are converted from embedded ICC to sRGB
and normalized to 750×475. All seven final pairs were visually inspected:
[dates](visual/comparison-dates.png), [Metadata](visual/comparison-metadata.png),
[root panel](visual/comparison-panel-root.png),
[submenu](visual/comparison-panel-submenu.png),
[scroll](visual/comparison-panel-scroll.png),
[List](visual/comparison-list.png), [Grid](visual/comparison-grid.png).

| Fixed sampled metric | Reference | Final | Assertion |
| --- | --- | --- | --- |
| List and Grid chevron bounds | `[22,25,29,38]` | `[22,25,29,38]` | Exact bounds |
| List footer left edge | 442 | 438 | Within 5px |
| List primary brightness | 222.975 | 221.725 | Within 12 |
| List primary chroma | 0.0688 | 0 | Neutral label |
| Grid unselected border contrast | 0 | 0 | No contrasting outline |
| Grid selected border chroma | 0 | 0 | Neutral border |

These are local measurements, not a whole-window similarity score. Remaining
visible differences include material/background, exact fonts, spacing/keycaps
and full Metadata/MenuBarExtra combinations. Editable numeric dates plus a
native calendar are the user's chosen product behavior.

## Failed attempts and corrections

- [Before readiness](visual-before-readiness.log), the reopened panel had not
  consumed all scroll keys; [capture](failed/panel-scroll-before-readiness.png)
  stopped at Action45. Waiting for root-panel OCR fixes the harness race.
- [Before label polish](visual-before-label-polish.log), brightness 200.847
  failed against 222.975. The [comparison](failed/comparison-list-before-label-polish.png)
  motivated the semibold white label; the threshold stayed unchanged.
- [Before Detail header](navigation-before-detail-header.log), the actual header
  click could not pop; the [capture](failed/detail-before-header.png) shows the
  missing button. The shared-header fix passes both click and Cmd-B afterward.
- `*-before-detail-header.*` logs record intermediate bundles only. The unqualified
  suite/build logs and hash above describe the final bundle.

## Remaining scope

Full visual parity remains open. Shared-Space spanning retains only the
[tested configuration and rectangle](../2026-11-07-phase-b-shared-spaces/README.md),
and was not rerun here. Native operations on actual non-UTF-8 filenames retain
the [filesystem/oracle limitation](../2026-11-06-phase-b-bounds-byte-paths/README.md):
byte transport and clipboard acceptance do not prove native read/write/rename/
delete/Trash. No additional filesystem was supplied or installed.

Root Detail navigation across every category/shortcut, all visual combinations,
other IMEs, arbitrary multi-display rectangles and other macOS versions remain
unverified. Bridge/workspace suites were not rerun for this desktop-only change.
Store/C/D and GitHub Actions remain unstarted; delivery is local only.
