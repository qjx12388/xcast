# AI Command prompt references: public evidence

Sources were checked 2026-11-14. No native Raycast prompt, AI service, account, clipboard, selection, or configuration was accessed for this slice. Earlier field-reference findings are in [field references](../2026-11-14-r3-field-references/reference.md).

## Explicit source claims

Raycast's [AI Commands manual](https://manual.raycast.com/ai/ai-commands.md) calls Prompt “The instructions sent to the model” and says typing `{` inserts a dynamic placeholder. It demonstrates `Translate {selection} to Swedish` and `{argument name="Language"}`, saying Raycast prompts for Language before the command runs. It also says other placeholders pull in clipboard, current date and focused app. The same page describes running a command from Root Search, selecting a model, and output behavior; it does not define the actual serialized model request or the resolved prompt bytes.

The [Dynamic Placeholders manual](https://manual.raycast.com/dynamic-placeholders.md) introduces Quicklinks, Snippets and AI Commands. It describes `{selection}` as selected text from the frontmost application, with the previous message used **in AI Chat**; it does not specify capture timing or absent-selection behavior. `{argument}` creates an input, up to three different arguments; matching names reuse a value. A default makes an argument optional, and `options` provides choices. It lists `{snippet name="…"}` as inserting referenced content and says only snippets that do not themselves reference other snippets can be inserted. The snippet row has no context restriction, but no specific AI prompt reference example is given; AI applicability is inferred from the introduction and unqualified row.

The dynamic manual says modifiers work on all placeholders, lists `uppercase`, `lowercase`, `trim`, `percent-encode`, `json-stringify`, and shows chaining. Under context formatting it says **“AI Commands → Placeholders are wrapped with `"""` to delimit them for the AI”** and says `raw` opts out of default formatting, illustrated with `{clipboard | raw}`. The manual does not illustrate a resolved AI prompt or specify exact bytes around the delimiter, escaping, or modifier and wrapping order.

The table's context footnotes cannot be used as a consistent exhaustive matrix: it labels date rows both “Only available in Snippets” and “Only available in Quicklinks”, whereas the AI Commands manual explicitly mentions current date in a prompt. Selection is marked both “Only available in AI Commands” and “Only available in Quicklinks”. The introduction and dedicated AI manual are evidence of intended contexts, not a resolution of every footnote.

## Contract and verification gates

A documented baseline for an AI prompt is to support selection and arguments, respect named reuse, required/default/option semantics and the three-argument limit, and provide the documented default triple-quote delimiter with `raw` opt-out. Clipboard and current date are described by the AI manual; snippet references are supported by general statements rather than a dedicated example. Single-level reference restriction and general modifier vocabulary are documented. Exact placeholder availability and error semantics remain subject to native verification.

The sources do not establish:

- whether referenced child arguments and contextual placeholders are evaluated or share the parent prompt's argument scope; capture timing and behavior when selection or clipboard is unavailable;
- whether wrapping occurs per child, per outer reference, both, or neither; order of child and reference modifiers relative to wrapping; and the scope of each `raw`;
- exact output for empty values, literal `"""` within values, escaping or whitespace around delimiters, and whether values are reparsed;
- lookup matching, missing/duplicate references, rejection behavior for nested references, malformed syntax, size limits, or handling of unsupported context tokens;
- the actual prompt submitted to a model, including additional system messages, model-provider transformations, and differences between macOS, Windows and iOS.

Any implementation decisions for these gaps are XCast policy, not measured Raycast fidelity. Native investigation should use isolated synthetic inputs and avoid live AI submission, user snippets/preferences, clipboard and sensitive selection unless a separate safe mechanism is established.
