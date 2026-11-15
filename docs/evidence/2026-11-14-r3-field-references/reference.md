# Snippet references in Quicklink and AI Command fields

First-party documentation was accessed 2026-11-14. No Raycast native runtime, GUI, clipboard, or account interaction was performed for this slice. The installed app's identity and limits of earlier non-mutating investigation are recorded in the [date locale reference](../2026-11-14-r3-date-locale/reference.md); they do not establish reference behavior.

## Documented behavior

Raycast's [Dynamic Placeholders manual](https://manual.raycast.com/dynamic-placeholders.md) introduces placeholders for Quicklinks, Snippets and AI Commands. Its unqualified `{snippet name="…"}` table row says it “Inserts the content of the referenced snippet” and “Only snippets that don't reference other snippets can be inserted.” The [Quicklinks manual](https://manual.raycast.com/quicklinks.md) says placeholders are replaced when a Quicklink runs; the [AI Commands manual](https://manual.raycast.com/ai/ai-commands.md) says the Prompt field accepts a dynamic placeholder. Together these support field reference availability, but neither manual gives a concrete snippet-reference example in either field. The dynamic table marks some other tokens with mutually awkward “only available” footnotes; it is not a reliable complete context matrix.

The dynamic manual says modifiers work on all placeholders, documents `uppercase`, `lowercase`, `trim`, `percent-encode`, `json-stringify`, chaining, and `raw`, and says Quicklinks automatically percent-encode special characters while AI Commands wrap placeholders in triple quotes; `raw` opts out of default formatting. Applying a modifier to a snippet reference follows from these general statements; a modified reference is not individually illustrated. The manual also documents argument prompts (up to three distinct arguments, matching named arguments reuse values, with optional defaults and options), clipboard, dates, selected text and other placeholders generally. It does **not** explicitly say which child placeholders or arguments are evaluated when contained within a referenced snippet in either field.

## Implementable baseline and gates

A bounded implementation can recognize the documented quoted-name reference in each field, look up and insert a referenced snippet, reject a child that contains a further snippet reference, and support the documented general modifier vocabulary. Its chosen lookup, processing order, context acquisition, failure handling, and output encoding must be identified as XCast behavior until compared with Raycast. Reference support in the two fields is an inference from the documentation's broad scope, not a separately demonstrated Raycast example.

Native verification is needed before treating any of these as parity:

- Whether child literals, dynamic values, arguments and modifiers are expanded, and which Quicklink or AI context each child receives; when clipboard/selection are acquired; whether cursor markers have meaning in either field.
- Whether arguments inside a child are collected in the parent prompt, deduplicated across boundaries, counted toward the three-argument limit, and how defaults/options interact across repeated names.
- Whether default percent-encoding or triple-quoting applies once to the whole referenced value, separately to child placeholders, both, or neither; ordering of child modifiers and parent reference modifiers; and scope of `raw` on either side. In particular, the general encoding statement alone does not settle double encoding.
- Missing or duplicate names, case/normalization, quoted-name escaping, unrecognized syntax, empty children, malformed inputs, nested-reference errors and whether a failure leaves literal text or aborts the field. One-level restriction does not specify the failure mode or cycle algorithm.
- Whether placeholder-looking user values are reparsed, exact supported character and size limits, and platform/version differences.

Any tests of these decisions should distinguish a documented rule from an XCast-selected policy. A safe native comparison must avoid altering the user's existing snippets or preferences, accessing sensitive selection/clipboard, invoking live AI services, or opening arbitrary links; such a workflow was not established here.
