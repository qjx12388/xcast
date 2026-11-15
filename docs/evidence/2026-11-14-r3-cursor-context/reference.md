# Cursor and contextual placeholders: public reference

Primary Raycast manuals were checked 2026-11-14, after consulting [nested snippet evidence](../2026-11-14-r3-nested-snippets/reference.md) and [AI prompt evidence](../2026-11-14-r3-ai-field-references/reference.md). This is documentary evidence only: no live user selection, clipboard, app context, AI request, native Raycast behavior, or browser session was accessed.

## Cursor

The [Dynamic Placeholders manual](https://manual.raycast.com/dynamic-placeholders.md) marks `{cursor}` for Snippets and states: “Moves the cursor to this position when pasted or injected. A snippet can contain only one `{cursor}` placeholder.” The [Snippets manual](https://manual.raycast.com/snippets.md) gives `;;log` expanding to `console.log({cursor})` as a keyword example. It separately documents both Copy to Clipboard and Paste to Active App in Search Snippets, as well as keyword auto-expansion. These descriptions support positioning on paste/injection and a keyword use case; they do **not** say what Copy to Clipboard puts on the clipboard or whether copying later permits repositioning.

The documented limit is one marker per snippet, but the source does not specify duplicate-marker error handling, markers introduced by a referenced snippet, modifiers on a cursor, interaction with arguments, or positioning units (bytes, Unicode scalars, graphemes, UTF-16, or platform key events). It does not describe line breaks, combining characters, emoji, bidirectional text, application-specific cursor handling, unavailable permissions, or failed placement. Its general statement that modifiers work on all placeholders does not explain how a non-text cursor effect is transformed. Snippets documentation lists a 65,536 character snippet text limit, without defining its counting unit or establishing a cursor-specific limit.

An implementable first slice can treat the marker as a non-text insertion position and remove it from emitted text, then attempt placement after paste/injection with one marker. The removal and failure policies for copy, duplicate markers, references, and target-app cursor movement require measured native behavior; identify any selected XCast behavior as such.

## Other contexts

| Placeholder | Source statements and limits | Unresolved |
| --- | --- | --- |
| `{selection}` | Dynamic manual describes frontmost app selected text and marks AI Commands and Quicklinks; in AI Chat it instead uses the previous message. [Quicklinks manual](https://manual.raycast.com/quicklinks.md) explicitly includes selected text. It also describes an independent setting to pass selected text to a single argument when a Quicklink is invoked by hotkey. | Capture timing, absence/permissions, formatting, injection and selection within referenced snippets. It is not marked for Snippets in the dynamic table. |
| `{browser-tab}` | Dynamic manual marks AI Commands and requires the browser extension; default output is Markdown. It documents `format="markdown"`, `format="text"`, `format="html"`, and `selector="a.author.text-bold"`. | Content extraction details, unsupported or missing tabs, permissions, selector failure, timing, and other contexts. |
| Focused app | [AI Commands manual](https://manual.raycast.com/ai/ai-commands.md) says placeholders can pull in the focused app, but the dynamic table does not name an app placeholder or define its syntax/value. | Exact token, app metadata, contexts, and failure behavior; do not invent syntax. |
| `{calculator}` | Dynamic manual says it evaluates a math expression and marks Snippets, AI Commands and Quicklinks; the Snippets manual describes it as a v2 feature and Quicklinks manual mentions calculator results. | Expression syntax, available operations, input UI, error, formatting and evaluation timing. |

The dynamic table labels several rows with multiple footnotes each saying “only available” in a different context, so those labels conflict read literally. The AI Commands manual independently mentions current date although date rows list only Snippets and Quicklinks. Treat this as a documentation inconsistency, not proof of a complete cross-field matrix. The dynamic page describes Mac and Windows availability, whereas the Snippets and AI Commands pages list Mac, Windows and iOS; these labels do not prove every placeholder works identically across platforms.
