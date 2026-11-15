# Rich and nested snippets: Raycast reference

Official public documentation checked 2026-11-14. These are documentation claims; no native behavior or personal data was inspected. Exact Raycast versions are not specified for most behaviors. The [Snippets manual](https://manual.raycast.com/snippets.md) labels the feature Mac, Windows, iOS and says v2 adds tags and `{calculator}`; this does not establish every rich-content capability per platform.

## Documented

- The [Snippets manual](https://manual.raycast.com/snippets.md) says the **Snippet Text** field accepts “plain text, formatted content, code,” and text that is repeatedly typed. It describes keyword expansion and separate **Copy to Clipboard** and **Paste to Active App** actions. It warns that hard returns or formatting can be lost depending on the target application or paste method. This documents formatted content and target-dependent outcomes, but does not identify a rich-text data model or guarantee a particular style survives.
- The [Dynamic Placeholders manual](https://manual.raycast.com/dynamic-placeholders.md) defines `{snippet name="…"}` as inserting a named referenced snippet, but says “Only snippets that don't reference other snippets can be inserted.” It does not describe rich formatting preservation when composing snippets, errors for missing/recursive references, or whether names must be unique.
- [Snippets import](https://manual.raycast.com/snippets.md#importing-snippets) specifies an array of objects with required `name` and `text` and optional `keyword`, showing string text values. It lists import from TextExpander, aText, Espanso, and PhraseExpress. The [Import & Export manual](https://manual.raycast.com/import-export.md) says individual snippets export as unencrypted JSON, while full `.rayconfig` exports include snippets and are encrypted with a passphrase. It does not supply a rich-text or image serialization schema or promise lossless rich-format round trips. The Snippets page describes 65K characters and elsewhere 65,536; the counting unit and precise boundary remain unverified.
- The [Snippets manual](https://manual.raycast.com/snippets.md) refers to clipboard entries during expansion and allows tuning response time, but does not define pasteboard types, clipboard restoration, image payloads, or preservation after copy/paste. The manual does not explicitly establish image snippets or embedded-image support.

## Open reference gates

Native tests with owned fixtures are needed for editor input and persistence of styles, links, lists, line breaks and images; supported clipboard representations and precedence; copy versus active-app paste versus keyword expansion; target app and OS differences; nested snippet rich-content behavior and invalid/missing/cyclic references; and JSON and `.rayconfig` round-trip fidelity. Avoid inferring image support from the general phrase “formatted content.”

## Narrow next implementation

XCast already implements one-level named text references in its prepared renderers; its missing and nested-reference outcomes remain explicit XCast choices until native tests establish Raycast behavior. The next rich-content step is an owned-fixture matrix identifying actual editor input, storage, clipboard and paste representations, before choosing a storage model. Defer rich-text and image parity claims until those representations and round trips are observed.
