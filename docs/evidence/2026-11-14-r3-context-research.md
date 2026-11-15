# Browser and calculator placeholder reference

Public Raycast documentation checked 2026-11-14. The pages are live and do not specify an exact Raycast release for these placeholder behaviors. No native Raycast or browser state was inspected.

## Browser content

The [Dynamic Placeholders manual](https://manual.raycast.com/dynamic-placeholders.md) says `{browser-tab}` inserts the focused browser tab's content, requires the [Raycast Browser Extension](https://www.raycast.com/browser-extension), and marks it for AI Commands. Its context footnotes say “Only available” for multiple contexts at once, so the table is internally contradictory and cannot establish an exhaustive platform/context matrix. The manual is labeled Mac and Windows; that label alone does not establish feature availability on each platform or minimum versions.

Documented forms:

- `{browser-tab}` or `{browser-tab format="markdown"}`: content converted to Markdown by default.
- `{browser-tab format="text"}`: plain text without styling.
- `{browser-tab format="html"}`: full HTML content.
- `{browser-tab selector="a.author.text-bold"}`: extract a CSS-selected part of the page.

The [AI Commands manual](https://manual.raycast.com/ai/ai-commands.md) documents built-in Summarize Webpage and Ask About Webpage workflows and entering `{` in a custom prompt to insert a dynamic placeholder. AI Commands are labeled Mac, Windows, iOS and Pro Exclusive; the page does not establish browser-tab support on every listed platform. No source here specifies whether DOM changes, rich content, scripts, form values, shadow DOM, frames, metadata, images, links, hidden elements or multiple selector matches are included, or gives Markdown serialization rules. It does not establish focus/capture timing, size limits, extension versions, permission prompts, or missing/unsupported browser, invalid selector and empty-result handling. These are native reference gates, not assumptions about implementation.

## Calculator

The [placeholder manual](https://manual.raycast.com/dynamic-placeholders.md) defines `{calculator}` only as “Evaluates a math expression” and marks it with all three conflicting context footnotes. It does not document expression input syntax, whether an argument or UI prompt supplies it, output formatting, invalid inputs, capture timing, or whether it uses the same evaluator as Root Search. The separate [Calculator manual](https://manual.raycast.com/calculator.md) documents Root Search expressions such as `52% of 900`, `square root of 625`, unit/currency and date conversions; additional expression categories are labeled Mac and Windows. Those examples establish Root Search capabilities only, not that every expression works inside `{calculator}`.

## Modifiers and formatting

The placeholder manual says modifiers work on all placeholders, lists `uppercase`, `lowercase`, `trim`, `percent-encode`, and `json-stringify`, and allows chains such as `{clipboard | trim | uppercase}`. It says Quicklinks percent-encode special characters by default, AI Commands wrap placeholders in triple quotes, and `raw` opts out of default formatting. Modifier ordering relative to browser extraction/conversion or calculator evaluation, default wrapping, and errors is not specified.

## Recommended next implementation and reference gates

First establish a narrow, explicit context-provider boundary and deterministic tests for documented placeholder parsing and modifier flow, without claiming extraction or evaluation parity. Before claiming browser fidelity, verify on identified Raycast and extension versions: supported OS/browser combinations; focused-tab selection and capture timing; Markdown/text/HTML output for rich fixtures; CSS selector matching and multiple matches; limits, denied access, missing extension and error behavior; and modifiers/default wrapping. Before claiming calculator fidelity, verify expression-entry workflow and syntax, accepted grammar, precision/formatting, invalid and empty input, supported contexts, and modifier/default wrapping behavior. Keep native Windows verification open until a Windows run is available.
