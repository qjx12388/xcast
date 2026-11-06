# Text Expansion

Select a Snippet in launcher search and press **⌘K** to assign a keyword such as
`;signature`. Return saves; an empty keyword removes the assignment. Keywords
must be unique, case-sensitive, 2–64 visible ASCII characters without whitespace.
Assigning a keyword does not enable input observation.

Search **Text Expansion** to open its settings. **Grant permissions** explicitly
requests macOS Accessibility (replace typed text) and Input Monitoring (observe
keywords). Then choose **Enable / retry** or press ⌘E. **Pause** / ⌘P stops the
helper. Return or **Save exclusions** saves comma-separated application bundle
IDs. Terminal, iTerm2, 1Password and System Settings are excluded by default; the
list is editable. Enable requires at least one eligible snippet. No account is
required, and expansion is off by default.

In an eligible text field, type the whole keyword followed by Space, Tab or Return.
XCast replaces the keyword and preserves the delimiter's normal behavior. Unicode,
emoji and multiline snippet bodies are supported. Keywords are matched against
the current typed ASCII token, not existing document text or pasted content.
Navigation, mouse clicks, focus changes, modified shortcuts and non-ASCII input
reset matching; backspace updates a token of supported length. Commands using
⌘/Control/Option and held-key repeat do not expand.

Argument templates and empty bodies are ineligible. A body is limited to 16,384
UTF-16 units, with at most 1,000 eligible keywords and 8 MiB of serialized helper
configuration. Edits to snippets and settings reload while the launcher runs
(normally within 600 ms). Deleting a snippet removes its keyword. Configuration
errors stop the previous observer; Pause works even with an invalid keyword map.

CLI equivalents, using the same `XCAST_DATA_DIR` as the running launcher:

```sh
cargo run -p xcast-desktop -- add-snippet Signature 'Hello 👋'
cargo run -p xcast-desktop -- snippet-keyword 'snippet:Signature' ';sig'
cargo run -p xcast-desktop -- text-expansion status
cargo run -p xcast-desktop -- text-expansion enable
cargo run -p xcast-desktop -- text-expansion exclude com.apple.Terminal com.googlecode.iterm2
cargo run -p xcast-desktop -- text-expansion disable
```

CLI enable saves the setting but does not request permissions or start a GUI.
Use the launcher permission action when macOS grants are missing.

## Permission boundary and limitations

The trusted Swift helper observes session keyboard events with CGEventTap and
injects tagged backspace/Unicode events. It does not read or replace the clipboard.
It retains the current ASCII token in memory (up to 65 characters, including
an overflow sentinel), the pending snippet body, and up to 256 keyboard events
typed during insertion. It does not log keystrokes. The keyword map reaches it via
stdin, not process arguments. Keywords and exclusion settings stay in local SQLite
and do not enter sync payloads. Snippet bodies retain their existing sync behavior.

The helper runs as XCast's native child without a separate Seatbelt profile; it
has the user's granted event/Accessibility access. This does not grant those
permissions to extension workers, which retain their existing Node/Seatbelt
boundary. The helper executable is verified against embedded bytes before reuse
in the private data directory. It exits when the parent pipe closes; the host
restarts crashes after a short delay. Permission denial requires an explicit
Enable / retry action after access has been granted.

Insertion runs asynchronously in chunks of at most 4,096 UTF-16 units without
splitting surrogate pairs. The delimiter and buffered keyboard events are replayed
in order after the body; a subsequent complete keyword can also expand.
Accessibility checks run every 100 ms and on application activation. Unsupported
fields, failed checks and detected secure text fields block matching. A temporary
Accessibility failure pauses insertion; it resumes only after confirming the same
eligible field. Failure lasting one second cancels pending insertion. Focus changes,
mouse input, configuration changes and event-tap interruption also cancel it.
Cancellation discards pending text and buffered input; already inserted text
cannot be rolled back. Password
detection is best effort: some browser/custom fields do not expose secure metadata,
and focus can change between checks. Use app exclusions or Pause when needed.
Input methods, custom editors, remapped keys and application-specific Tab/Return
handling can differ. Browser password fields, IME composition and every text editor
have not been accepted in real windows. This is a
local Raycast-style subset; per-snippet enable controls, synced keywords,
non-ASCII keywords and expansion of argument templates remain unsupported.

Reference: [Raycast Snippets](https://manual.raycast.com/snippets).

## Acceptance

With a logged-in macOS desktop and Accessibility/Input Monitoring already granted,
run the isolated real-window regression:

```sh
scripts/bundle-macos.sh
python3 scripts/acceptance/text-expansion.py
```

It uses a separate data directory and AppKit text editor, stops its own processes,
and restores the previous keyboard input source. It does not change TCC grants.
Nine checks passed on 2026-11-05: the unobserved input control, the maximum
16,384-unit emoji body, ordered buffered input, surrogate boundaries and consecutive
expansions, token suffix rejection, Space/Tab/Return, secure fields and 64-character
keywords. An additional eight real-window checks covered keyword editing, opt-in
enable, Pause, exclusions, live multiline edits, crash restart and parent cleanup.
