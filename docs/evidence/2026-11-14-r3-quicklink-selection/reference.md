# Quicklink selected text: reference evidence

Checked 2026-11-14 against Raycast's public manuals. These are documentation findings, not observations of native Raycast behavior.

## Documented behavior

- The [Quicklinks manual](https://manual.raycast.com/quicklinks.md) says dynamic placeholders in the link “are replaced when the Quicklink runs” and can use selected text. The [Dynamic Placeholders reference](https://manual.raycast.com/dynamic-placeholders.md) describes `{selection}` as inserting “the selected text from the frontmost application.” Its table marks selection for Quicklinks and AI Commands, but its “Only available” footnotes conflict with one another; do not infer an exhaustive context matrix from them.
- The dynamic placeholder reference says modifiers work on all placeholders. It lists `uppercase`, `lowercase`, `trim`, `percent-encode`, and `json-stringify`, permits chaining, and states: “Quicklinks → Special characters are percent-encoded to keep the link valid.” The `raw` modifier opts out of this default formatting. `json-stringify` produces a JSON string, including quotes; the separate automatic triple-quote formatting described there is for AI Commands, not Quicklinks.
- Separately, the [Quicklinks settings](https://manual.raycast.com/quicklinks.md#settings) document **Pass Selected Text as Argument**: Raycast can pass selected text from the active application to a Quicklink with a single argument when invoked via hotkey. This is an argument autofill setting, not documented as a prerequisite for `{selection}`. The same manual separately documents **Autofill selected text** for the Create Quicklink command, which pre-fills its URL field; that is an editor behavior.

## Not established by these sources

- The precise capture moment relative to invoking Raycast, changing focus, opening argument prompts, and running a Quicklink; whether multiple occurrences share one capture; and capture mechanics or permissions.
- The result when selection is absent, inaccessible, empty, non-text, or capture fails. The reference specifies removal for an empty clipboard, but does not say that this applies to selection.
- Exact percent-encoding character set, encoding order relative to modifiers, interaction between explicit `percent-encode` and default encoding, and effects of `raw` combined with other modifiers. Exact argument quoting, whitespace and Unicode handling, and encoding for the hotkey argument setting are likewise unspecified.
- Behavior with multiple argument occurrences or names, non-hotkey invocation, existing argument defaults, or unavailable selection when the single-argument setting is enabled.

Native Raycast tests are required to resolve these details; the manual alone does not establish platform-specific fidelity.
