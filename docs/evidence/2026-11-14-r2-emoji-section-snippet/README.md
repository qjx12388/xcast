# Emoji section copy and snippet drafts — partial R2

This bounded comparison uses installed **Raycast 2.12.1.0 for macOS arm64** on
2026-11-14. It does not prove that this is the latest available binary. The
[reference manifest](reference/manifest.json) identifies the executable and
retained files. Only synthetic public queries and selected-window captures are
retained; the user's original clipboard is not included.

## Reference observations

| Action/state | Observed behavior | Evidence |
| --- | --- | --- |
| Copy All Emojis from Section, local `rocket` results | Ctrl+Cmd+C copies exactly `🚀 🧑‍🚀 👨‍🚀 👩‍🚀`, joined by single ASCII spaces with no leading/trailing space. The picker disappears and a Copied to clipboard HUD is exposed through AX. | [Before](reference/copy-local-before.png), [clipboard](reference/copy-local-clipboard.json), [HUD AX](reference/copy-local-hud.json) |
| Same action, selected AI section for `thumbs up` | Only the AI section is copied, preserving displayed order and exact toned sequences: `👍🏻 👍🏼 👍🏽 👍🏾 👍🏿 🫡 👌 🤙`. A separate local singleton copy yields `👍`. | [AI before](reference/copy-ai-before.png), [AI clipboard](reference/copy-ai-clipboard.json), [singleton](reference/copy-singleton-clipboard.json) |
| Save as Snippet, local 👍 | Cmd+S opens a draft named `Thumbs Up` with body `👍`. | [Local draft](reference/snippet-local-draft.png), [AX](reference/snippet-local-draft.json) |
| Save as Snippet, AI 👍🏻 | Cmd+S opens a draft whose name and body both contain the exact `👍🏻` sequence. | [AI draft](reference/snippet-ai-draft.png), [AX](reference/snippet-ai-draft.json) |
| Escape from either draft | Returns to the same query, category, local/AI rows and source selection. | [AI return](reference/snippet-ai-cancel.png), [local return](reference/snippet-local-cancel.png) |

The copy and snippet observations used separate settled responses; AI values can
vary between probes. The [action menu](reference/actions.png) identifies the
commands and shortcuts. The initial AXPress on a menu item did not execute the
action; only the subsequent verified keyboard dispatch is used here.

Clipboard probes took a full private backup, checked ownership/change counts,
read only the test output, then restored and verified the original item bytes.
Copying hides the old main window, making its selected-window screenshot black;
those images are omitted. The retained AX HUD and test clipboard output provide
the post-action evidence. REA's helper could not capture this layer-8 window, so
observation used process-scoped `scripts/acceptance/native-ax.swift` and
`screencapture -x -l WINDOW_ID`, as in the preceding transition slice. AX files
retain named controls, glyphs and geometry and omit empty container records.

No Raycast snippet was saved, so successful-save return behavior is unverified.
The reference editor has keyword, tags, icon and rich-text controls. This slice
reuses XCast's existing editors; it does not establish editor layout or field
parity. Attempts to verify exact reference keep-open insertion were inconclusive
and are not treated as passing evidence. Tone action execution, all keyboard
section boundaries and Tab during an in-flight request remain open.

## XCast implementation contract

Both clients provide **Copy All Emojis from Section** and **Save as Snippet**.
Section copy captures the selected local or AI section in display order, joins
its exact glyphs with single spaces and dismisses the picker. macOS uses
Ctrl+Cmd+C; the preview uses Ctrl+Shift+C on Windows/Linux to preserve its
existing tone shortcut. macOS reports asynchronous clipboard errors and hides
only after success, then displays its copied HUD. The preview uses its existing
clipboard write and minimized-window dismissal path; it has no separate HUD.
Neither section copy nor snippet creation learns an AI phrase or increments
emoji usage.

Cmd+S on macOS / Ctrl+S on Windows/Linux opens a prefilled snippet draft. Local
results use the displayed name; AI results use the exact glyph as the name.
The exact selected glyph is the body. Save and cancel return to the picker and
preserve query, category and source selection. Successful-save return is an
XCast choice pending reference verification. Each save gets a fresh ID, so
same-name snippets remain distinct. Leaving the draft through a global create
shortcut or settings discards its return state. Pending AI completion preserves
the editor's source selection and cannot return the user to an abandoned draft.

## Validation and remaining gates

Package checks passed: 301 desktop tests, 66 launcher tests, desktop release
and launcher builds, and strict launcher Clippy. Locale JSON, acceptance-script
syntax, diff checks, reference hashes and AX/clipboard consistency checks passed.

The [macOS acceptance](macos/README.md) passed against the final release binary:
exact local/AI section copy and on-screen hiding, no keyword learning, canceled
draft restoration and two distinct same-name snippet saves. The original
clipboard was restored and verified. Existing AI section/refresh/learning and
successful/failed paste regressions also passed. The Cmd+L draft-abandonment path
has source review and a focused transition test, but was not exercised natively.

The [Linux acceptance](linux/README.md) passed against the final ARM64 release
binary under virtual X11 **with Openbox**, covering exact section copy without
usage/keyword changes, dismissal and hotkey reopening, local/AI duplicate source
restoration, snippet cancel/save and same-name persistence after restart. An
earlier Ctrl+Alt+F12 test shortcut was consumed before reaching the application;
the final run used Ctrl+Alt+K. GPUI's existing activation path restored the
minimized window, so no X11 workaround or new dependency is retained.

This slice leaves R2/R8 and full parity open. In addition to the reference limits
above, native Windows validation remains open by user choice after GitHub
Actions billing blocked execution. Linux tests use ARM64 Docker, virtual X11 and
software graphics; physical GPU, Wayland, native IME and short-display behavior
remain unverified. Newer symbols can still show missing-glyph boxes with the
observed Mac's fonts.
