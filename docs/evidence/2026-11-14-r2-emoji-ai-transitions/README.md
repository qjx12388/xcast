# Emoji AI sections and transitions — partial R2

This comparison uses the installed **Raycast 2.12.1.0 for macOS arm64** on
2026-11-14. It does not establish that the installed build is the latest release.
The [reference manifest](reference/manifest.json) identifies the executable and
retained captures. Queries were synthetic public phrases; no account settings,
custom keywords, clipboard contents or target documents were read or changed.

## Reference observations

| Input/state | Observed Raycast behavior | Retained evidence |
| --- | --- | --- |
| `rocket`, then plain Tab | Four local matches stay above a separate AI section; duplicates can occur across sections. The first AI result is selected after completion. | [Loaded sections](reference/settled-tab-loaded.png), [AX](reference/settled-tab-loaded.json) |
| Plain Tab again after completion | AI items disappear during loading, then new suggestions appear; local matches remain. Tab regenerates rather than returning to a local-only grid. | [Loading](reference/settled-tab-loading.png), [loaded](reference/settled-tab-loaded.json), [earlier result set](reference/rocket-tab-4.json) |
| All Categories → Frequently Used → Smileys & People | Local counts change from four to one to three. The same eight AI values remain in the same order, including values outside the local category. | [Frequent](reference/category-frequent.json), [Smileys](reference/category-smileys.png) |
| `celebrating a successful launch` | No local section; an AI Results heading appears automatically, then eight suggestions. Plain Tab clears and regenerates that section too. | [Loading](reference/no-match-loading.json), [loaded](reference/no-match-loaded.png), [refresh](reference/no-match-tab-loaded.json) |
| `thumbs up`, then Tab | Local 👍 remains; AI suggestions include exact toned sequences such as 👍🏻 and 👍🏿. Opening Actions on the first toned suggestion retains its exact selected value. | [Tone results](reference/tone-ai.png), [actions](reference/tone-actions.png) |

The action menu also exposes **Copy All Emojis from Section** and **Save as
Snippet**. Their resulting behavior was not executed in this comparison and
remains a roadmap item. Tone submenu execution, reference keep-open insertion,
keyboard navigation at every section boundary and Tab during an in-flight
request remain unverified. No clipboard or paste action was invoked in Raycast.

A subsequent [section-copy and snippet-draft comparison](../2026-11-14-r2-emoji-section-snippet/README.md)
executes those two actions and supersedes their pending status above. The tone,
keep-open and keyboard-boundary limits remain open.

REA opened the selected executable, but its native UI capture rejected this
window: the helper selects CG layer 0 while Raycast's Main Window is layer 8.
Observation therefore used the existing process-scoped
`scripts/acceptance/native-ax.swift` helper and `screencapture -x -l WINDOW_ID`.
Input was sent only to the selected Raycast PID using System Events. Captures
retain named controls, glyphs and geometry from that window, with unrelated AX
container records omitted. The REA binary session was closed after observation.
An early fast Tab probe was not used to infer settled behavior; the retained
refresh waited ten seconds before comparison.

## Implementation contract

Both XCast clients retain local matches above a separate AI section, preserve
duplicate glyphs across sections, and select the first AI result on completion.
An open macOS action menu or preview keyword/variant editor preserves its source
selection while a reply arrives.
Each selected row retains its local/AI provenance: copying a local duplicate
does not learn an AI phrase. Learning from an AI result rebuilds local matches
while preserving that AI selection. Plain Tab requests a fresh result set,
including after an empty result or failure. Category changes affect local
matches and preserve the current AI response without another request.

These corrections supersede the earlier slice's replacement-grid, Tab-toggle
and AI-category-filter descriptions in the
[initial AI evidence](../2026-11-14-r2-emoji-ai/README.md). Opt-in provider use,
bounded catalog-only output, account-free local search and keyword-storage
limits remain as documented there. Canceling a blocking request can still delay
its replacement until the existing transport deadline; it cannot recall a query
already sent. Exact model output, ranking, reference account/default settings
and full inventory equivalence are not claimed.

## Validation

Package verification passed: 298 desktop tests, 65 launcher tests, desktop and
launcher builds, and launcher Clippy with warnings denied. Locale JSON, Python
syntax and diff checks passed. The deterministic loopback fixtures verify
XCast's behavior; matching their output is not evidence of Raycast model
equivalence.

The [macOS acceptance](macos/README.md) passed against the final release binary,
including duplicate learning, category retention, response completion with an
action menu open, immediate local lookup after saving, two keep-open pastes and
failed-paste recovery. The original clipboard was restored and verified. Some
newer catalog symbols show missing-glyph boxes with this Mac's fonts; catalog
sequence coverage does not establish rendering parity.

The [Linux acceptance](linux/README.md) passed against the final ARM64 release
binary. It covers simultaneous sections, refresh/retry, category-preserved AI
order without extra requests, duplicate provenance, exact tone copying and
keyword persistence. The screenshots show the selected AI section scrolled into
view; local rows can be above the visible viewport. Preview section headers use
the grid's uniform 64-pixel row height, so visual fidelity remains partial.

Native Windows validation remains open by the user's choice. Linux acceptance
uses ARM64 Docker, virtual X11 and software graphics; physical GPU, Wayland,
native IME and short-display behavior remain unverified. This slice does not
close R2, R8 or the full parity roadmap.
