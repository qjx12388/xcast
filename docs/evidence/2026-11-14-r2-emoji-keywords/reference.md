# Raycast Emoji & Symbols: custom keywords

Research date: 2026-11-14. The [official Emoji & Symbols manual](https://manual.raycast.com/emoji-symbols.md) describes custom keywords for macOS and Windows. It says to highlight an emoji, choose **Edit Custom Keywords** from the action panel, enter and save keywords, then search by Unicode name or custom keywords. It lists Command-E on macOS and Control-E on Windows for assigning custom keywords, and says matching considers the symbol name, category, and custom keywords.

The manual does not define the input format, limits, validation, matching algorithm, edit/cancel/clear semantics, persistence scope, association with tone variants, or accessibility behavior. No installed Raycast runtime was inspected. These details must not be treated as verified Raycast parity.

XCast's implementation choices are a freeform trimmed text value for an exact Unicode sequence, at most 512 Unicode characters with no control characters, up to 1,000 records, and empty save removes the value. Search combines case-insensitive terms across built-in and custom text before category filtering and tone/pin ordering. A base-sequence keyword follows the current default tone; a keyword on an exact toned sequence retains that variant. Those are XCast choices, subject to XCast acceptance, rather than claims about undocumented Raycast behavior.
