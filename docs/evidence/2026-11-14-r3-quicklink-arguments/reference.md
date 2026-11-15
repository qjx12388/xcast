# Quicklink arguments and dynamic placeholders: public reference

First-party documentation accessed 2026-11-14 via HTTP. No native Raycast
probe was performed. The sources describe behavior but do not establish all
platform-specific details or execution order.

## Documented behavior

[Quicklinks](https://manual.raycast.com/quicklinks#dynamic-placeholders)
says placeholders are replaced when a Quicklink runs, and identifies current
date, clipboard, selection, calculator and entered arguments as examples. Its
Link field accepts web URLs, file and folder paths, deeplinks and search URLs;
the page labels Quicklinks available on Mac, Windows and iOS, but does not
establish identical placeholder behavior on each platform. Open With is
documented as Mac only.

[Dynamic Placeholders](https://manual.raycast.com/dynamic-placeholders)
lists `{clipboard}` (last copied text, removed when no text was copied
recently), `{snippet name="…"}` (content of a snippet that does not itself
reference another snippet), and `{argument}`. It lists `{date}`, `{time}`,
`{datetime}`, `{day}` and `{uuid}`, plus selection, calculator and browser
tab placeholders. The table assigns multiple footnotes labeled “Only available”
to some rows, including both Snippets and Quicklinks for date/time and UUID;
those labels are internally contradictory when read literally. The Quicklinks
page independently names current date but does not specifically verify UUID
or snippet-reference behavior in Quicklinks. The snippet and clipboard rows
are unmarked; their exact supported contexts need native confirmation.

[Arguments](https://manual.raycast.com/dynamic-placeholders#arguments)
documents at most three different arguments, matching names sharing one input,
required values by default, optional defaults, and choice `options`.
Quicklinks gives examples in query and path positions. Its settings also
describe passing selected text to a single-argument Quicklink invoked by
hotkey; that is a distinct workflow.

[Modifiers](https://manual.raycast.com/dynamic-placeholders#modifiers)
says Quicklinks automatically percent-encode special characters in placeholder
values; `raw` opts out. It lists `uppercase`, `lowercase`, `trim`,
`percent-encode`, and `json-stringify`, and supports chains. The page does not
define the full encoded character set, how default encoding composes with
explicit encoding or other modifiers, or whether inserted snippet content is
encoded as one value or evaluated in stages. In particular, it does not
justify percent-encoding the entire literal URL or assuming double-encoding
behavior.

The same page describes system-regional date/time defaults, custom `format`,
`locale`, and offsets; `format` and `locale` cannot be combined. Clipboard
history offsets require Clipboard History to be enabled. These features are
separate from bare placeholders and should not be inferred from support for
them.

## Recommended bounded slice

Implement ordinary Quicklink argument prompts across clients: required and
default values, repeated named arguments, at most three distinct inputs, and
percent-encoded argument values. Preserve existing target/application
validation, keep the target stable during the form, and document any encoding
character-set and platform limitations. Options and modifiers remain open.
Date, time, UUID, leaf snippet
references and clipboard need their own scoped work and explicit limitations:
the sources do not establish the evaluation and encoding order for inserted
snippet content, and clipboard access must respect the host's privacy checks.
Do not silently substitute unsupported modifiers, attributes,
context-dependent placeholders or nested references.

## Still unestablished

Native verification is needed for exact token and malformed-input parsing,
case and duplicate-name lookup, missing references, self-reference, reference
content evaluation and encoding order, encoding character set and modifier
composition, clipboard availability/privacy and timing, repeated UUID values,
clock sampling and system formatting, and platform differences. The published
sources do not establish a full placeholder grammar, a URL-component-aware
encoding policy, or equivalent handling of file paths and deeplinks. Their
examples do not establish a complete Raycast compatibility claim.
