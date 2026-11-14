# Inline emoji completion — 2026-11-14

This partial R2/R8 slice implements account-free `:` completion inside XCast.
The [reference contract](reference.md) distinguishes Raycast's documented behavior
from XCast's trigger, keyboard and ranking choices. No installed Raycast inline
completion comparison was performed for this slice.

## Implemented field inventory

| Client | Enabled fields | Exclusions |
| --- | --- | --- |
| macOS desktop | Root search; Notes title/body; snippet title/body; Quicklink title; local AI plain text/textarea fields; active extension text/textfield/textarea and enabled list/grid search | Quicklink URL; password/date/dropdown/read-only fields; emoji picker; file search; alias/shortcut/custom-keyword editors; action filter |
| Windows/Linux preview | Root search; entry editor titles; snippet and Note bodies; local AI prompt | Quicklink URL; emoji picker; alias/custom-keyword editors |

Both clients use the same GPUI input implementation and offline catalog. A colon
starts a token at the start of a field or after whitespace/open punctuation;
alphanumeric characters, underscores and hyphens extend it. Underscores/hyphens
search as spaces. URL/time/inside-word/double-colon/closed-colon forms are
excluded. A collapsed cursor must be at a grapheme boundary, in a focused,
editable, unmasked input outside marked IME composition.

The popup shows at most six results at the shaped caret, with pins before local
usage count, last-use time and stable catalog search order. This deterministic
ranking is an XCast choice; Raycast's frecency formula remains unknown. Default
tone and custom keywords apply. Up/Down selects, unmodified Enter/Tab accepts,
Escape dismisses, and mouse or desktop accessibility actions accept a row.
Insertion replaces only the token as one undoable edit, preserving the suffix.
It does not write the clipboard, submit a form, send an AI request or type into
another application. Acceptance and successful picker actions record device-local
usage without adding sync payloads.

Dismissal survives ordinary preference/usage refresh, but is reset when changing
the input's semantic field. Review caught dismissal leaking between extension
fields with identical text; completion now resets on those changes. The seeded
field-switch regression also checks that popup accessibility rows are published
with the visible suggestions, even when the text and caret position stay equal.
The launcher derives suggestions before publishing its accessibility snapshot;
previously the child rendered the popup after that snapshot, leaving its rows
absent from the native tree despite a visible popup.

## Package verification

- Core with AI enabled: **88 tests passed**.
- Desktop: **293 tests passed**; optimized build passed.
- Preview: **29 library and 30 binary tests passed**; final shared-input checks
  passed **10 tests** after the dismissal reset; optimized host/Linux builds passed.
- Final macOS desktop SHA-256:
  `f735781a54e703d07821b8c613884de9ef7733b5337b6f6d38fcee1513e3d1c8`.
- Final host preview SHA-256:
  `cb9f4279820529648d0ba157eba9651e1fdae066e0c24bb498922f4771abe074`.
- Final Linux ARM64 preview SHA-256:
  `24fe34e58ab171cc5ea84a0b3f31cea9a79375fb747550545356f9e93fb26df9`.

Core checks cover token boundaries, multibyte suffixes, ranking before result
limits, default tone, custom keywords and usage persistence without sync. Shared
input checks cover eligibility and grapheme boundaries. The desktop eligibility
matrix covers plain text, disabled search, password/date/URL/read-only controls
and active versus inactive extensions.

## Native acceptance and limits

The [macOS result](macos.json) comes from
`scripts/acceptance/emoji-inline-window.py` against the final optimized desktop.
It checks Unicode suffix preservation, Enter, undo/redo, Escape, arrow selection,
accessibility press and an actual mouse click; Notes title/body, snippet/Quicklink
titles and snippet body, local AI prompt without sending, and extension text
fields without submission, including switching between two fields seeded with
the same token after dismissing the first popup; and password/date exclusion. The harness uses an isolated profile
and a disposable extension and does not intentionally change the clipboard.
The fixture uses the legacy local worker to exercise the host's shared form
renderer; this does not certify the independent Docker SDK session lifecycle
or alter extension permissions.

The reviewed [macOS screenshot](macos-root-inline.png) shows the popup anchored
at the caret with a visible rocket emoji. Several non-emoji catalog symbols show
missing-glyph boxes on the installed fonts. Full Unicode glyph coverage is not
established.

The final optimized Linux ARM64 preview passed the full Xvfb X11 acceptance,
including root and Note title/body insertion, custom-keyword matching, exact
Unicode persistence, use counts and dismissal without replacement. The
[Linux record](linux.md) distinguishes those checks from the unexercised AI
prompt. Its [620 × 580 screenshot](linux-xvfb-noto.png) shows the popup at the
caret and a correctly rendered rocket using Noto Color Emoji. The
[DejaVu-only screenshot](linux-xvfb-dejavu.png) records the missing-font fallback;
installing an emoji-capable font fixes that sample. Other glyph coverage remains
unverified.

Native Windows verification remains open by user choice after GitHub Actions
billing/spending limits blocked its job. Xvfb does not certify a physical Linux
desktop or Wayland. Physical keyboard/IME, human screen-reader behavior, all
extension field layouts and the exact Raycast inline runtime remain unchecked.
Default tone/pin persistence is covered by core and previous picker evidence;
it was not separately exercised in this native inline run. Catalog names remain
English, and optional AI suggestions remain open. The shared implementation does
not add general text completion in third-party applications.

## Subsequent recheck

The [Copy Unicode slice](../2026-11-14-r2-emoji-unicode/README.md) reran the native
inline acceptance on its optimized desktop build and observed an intermittent
same-token field-switch failure: the focused second field showed no popup.
Focused repeated AX/keyboard loops passed but did not establish a cause or fix.
The original acceptance above remains a record of that run; this regression gate
is reopened pending diagnosis.

The original field-switch test also had a focus synchronization race: its popup predicate could match the previous field before the focus request completed. After synchronizing that predicate, another run exposed a distinct AX focus request that returned success without moving focus. Following the desktop focus fix, two consecutive full runs passed on optimized binary SHA-256 `24ac808121531f6f960e581aa89ffeb81aa5c11d374ed4bbad30d55a71d2af9c`: [first](macos-recheck-1.json), [second](macos-recheck-2.json), with a [reviewed inline screenshot](macos-recheck.png). These bounded runs do not prove every focus race is eliminated. Localized catalog acceptance is documented [separately](../2026-11-14-r2-emoji-localization/README.md); the earlier statement that names remain English describes the original run.
