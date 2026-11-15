# Native rich-snippet observation attempt

2026-11-14, installed Raycast for macOS 2.12.1.0. Accessibility trust was available. No saved snippet was created, no clipboard content was read or modified, and no settings were changed.

A `raycast://extensions/raycast/snippets/create-snippet` request showed Raycast's **Request to run Create Snippet** confirmation; **Run Command** was chosen without selecting **Always Run Command**. The first accessibility traversal did not find an editor. That result is inconclusive: a later traversal needed depth 30 to reach the editor controls.

The follow-up opened Search Emoji & Symbols, searched for `thumbs up`, and used Cmd+S on a result to open a snippet draft. Accessibility exposed a `Snippet` text area and a `Name & Icon` field. The unique fixture name `XCastRichFixture-20261114-6f2a941c` and plain text body `XCastRichFixture-6f2a941c Bold text` followed by `Second line` were set in the unsaved draft; the text range for `Bold` was selected. The accessibility setters reported success. No formatting command or save was performed. On resumption the Raycast process exposed no accessibility windows, so the draft could not be inspected or saved; its persistence was not established.

Rich formats, image support, persistence, copy representations, target paste, keyword expansion, and export/import fidelity remain unverified. A further test requires a positively identified editor and exact fixture ownership, an opaque in-memory clipboard backup with change-count ownership checks, fixture-only inspection, and exact-name deletion. An entire library export is outside this scope.
