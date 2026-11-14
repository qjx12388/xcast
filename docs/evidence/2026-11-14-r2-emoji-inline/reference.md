# Inline emoji completion: reference contract

Research date: 2026-11-14. Raycast's [Emoji & Symbols manual](https://manual.raycast.com/emoji-symbols.md#inline-autocomplete) says typing `:` in a Raycast text field opens inline suggestions; typing more searches by name, and selecting a result inserts it at the writing position. It lists Notes, snippet and quicklink editors, AI command and chat editors, and standard Raycast text inputs and text areas. It limits inline completion to Raycast's own UI, not third-party applications. Results use the picker search, ordered by pinned emoji, frecency and name matches, and respect the default skin tone.

The manual does not specify the frecency formula, exact ordering tie-breaks, keyboard or mouse interaction and dismissal, undo semantics, input method editor behavior, or a setting to disable inline autocomplete. Its settings list covers column count, primary action, default tone, and saving AI-generated keywords. No installed Raycast runtime was inspected.

XCast choices include Escape dismissal, treating replacement as one undoable edit, and guarding masked fields and active composition. These choices are not established by the manual. A preference to disable inline completion would be an XCast choice unless another source or runtime evidence establishes Raycast's behavior.
