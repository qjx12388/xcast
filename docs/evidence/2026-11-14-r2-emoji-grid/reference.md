# Raycast Emoji & Symbols: grid and categories

Research date: 2026-11-14. The current [official Emoji & Symbols manual](https://manual.raycast.com/emoji-symbols.md) describes macOS and Windows; it is not a version-pinned runtime observation.

- **Grid columns:** Settings offers 6, 7, 8, 9 and 10 columns.
- **Resize:** Command-minus and Command-plus on macOS; Control-minus and Control-plus on Windows. Command-0 or Control-0 returns to the default.
- **Categories:** filters in the navigation bar browse groups; the manual names Smileys & People, Symbols and Flags as examples, followed by “and more.”

The manual does not state the numerical default, behavior at the endpoints, settings persistence, an exhaustive category list, keyboard category navigation, arrow-key behavior, or the scope of the resize shortcuts while search has focus. Any XCast choices for those details are implementation decisions, not verified Raycast runtime parity. No installed Raycast build was tested for this note.

XCast chooses eight columns as the default, clamps resizing to six through ten, and keeps the selected category for the current picker session. These are XCast decisions pending native verification, not claims about unspecified Raycast behavior.
