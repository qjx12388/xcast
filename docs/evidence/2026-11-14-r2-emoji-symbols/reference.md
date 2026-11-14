# Raycast Emoji & Symbols: reference behavior

Research date: 2026-11-14. Raycast's [macOS changelog](https://www.raycast.com/changelog) lists version 2.12 on 2026-11-13. The [current Emoji & Symbols manual](https://manual.raycast.com/emoji-symbols) documents the feature for macOS and Windows, but is not a version-pinned runtime test. The separate [Emoji Picker marketing page](https://www.raycast.com/core-features/emoji-picker) describes inline selection; its broad platform claims should not be treated as proof of native Linux availability.

## Documented behavior

| Area | Raycast's documented behavior | Source |
| --- | --- | --- |
| Browse and search | Search by name or description; matching includes symbol name, category and custom keywords. Category filters browse groups such as Smileys & People, Symbols and Flags. The grid has a configurable 6–10 columns, with keyboard resizing and reset. | [Manual](https://manual.raycast.com/emoji-symbols#emoji-symbols) |
| Primary action | Enter pastes the selected result into the active input by default; the primary action can be changed in settings. | [Actions and settings](https://manual.raycast.com/emoji-symbols#actions) |
| Copy and paste | On macOS, Command-Enter copies; Command-Shift-Enter pastes and keeps the window open. The manual specifies corresponding Windows shortcuts. | [Actions](https://manual.raycast.com/emoji-symbols#actions) |
| Favorites | Command-period pins or unpins on macOS (Control-period on Windows); pinned emoji always appear at the top of the grid. | [Actions and tips](https://manual.raycast.com/emoji-symbols#actions) |
| Skin tones | A default skin tone is configurable. For supported emoji, separate Paste with Skin Tone and Copy with Skin Tone actions open a six-preview submenu; an individual choice does not change the default. Their macOS shortcuts are Option-Command-V and Option-Command-C. | [Skin tones and settings](https://manual.raycast.com/emoji-symbols#skin-tones) |
| Inline suggestions | Typing `:` in Raycast text fields opens inline emoji suggestions; results follow pinned, frecency and name-match ordering and respect the default skin tone. This works in Raycast's own surfaces, including Notes, snippet and quicklink editors, AI fields and ordinary inputs, not arbitrary third-party apps. | [Inline autocomplete](https://manual.raycast.com/emoji-symbols#inline-autocomplete) |
| Keywords | Users can assign and save custom keywords to an emoji or symbol using an action; names and custom keywords are searchable. | [Custom keywords](https://manual.raycast.com/emoji-symbols#custom-keywords) |
| AI suggestions | AI results appear when no direct matches exist; Tab can request alternatives for a direct match. A setting can save the search phrase as a keyword on the copied or pasted result. | [AI results and settings](https://manual.raycast.com/emoji-symbols#ai-results) |
| Unicode | A Copy Unicode action exists (Option-Shift-Command-C on macOS); the manual does not specify the copied representation. The changelog says Greek letters were added in v2.8. | [Actions](https://manual.raycast.com/emoji-symbols#actions), [changelog](https://www.raycast.com/changelog) |

## Practical acceptance targets

These are tests of the documented contract, not claims that XCast already provides it:

1. Pin and unpin a result; verify pinned entries appear at the top, including after a restart if XCast promises persistence. Test multiple pinned entries without assuming their internal ordering.
2. For a tone-capable emoji, expose six previews through both per-use actions; copy or insert the exact selected sequence. Verify that a per-use choice does not change the default, and that changing the default affects eligible results and inline suggestions. Confirm unsupported symbols do not offer those actions.
3. Verify the configured primary action, explicit copy, and paste-and-keep-open with a disposable focused target. Test complete multi-code-point Unicode sequences. Confirm unavailable targets produce a visible error.
4. Verify category navigation, keyboard grid controls and configurable 6–10 column counts, custom-keyword add/edit/search, and inline `:` completion within supported app text surfaces. Keep offline search available without an account; AI behavior can be evaluated separately.
5. Exercise frecency through repeat use and pinning without asserting a particular undocumented scoring formula. Test optional AI suggestions only when configured and available, including no-match and Tab paths.

## Not established by these sources

The manual does not establish a separate recents view, the standalone picker's exact recency/frequency scoring or tie-breaking, pinned-item ordering, retention or sync behavior, default-tone migration or multi-person tone-selection rules, Unicode-copy encoding, accessibility tree/focus semantics, or precise dismissal and error behavior. It does not establish that all documented capabilities work identically in a particular installed Raycast release. These require controlled observation of a specific build and platform before being called runtime parity. No Raycast app runtime was inspected for this note.

Follow-up observation: the [Copy Unicode runtime note](../2026-11-14-r2-emoji-unicode/reference.md) records actual payloads from installed Raycast for macOS 2.12.1.0. It resolves the representation for those samples; the remaining unknowns above still apply.
