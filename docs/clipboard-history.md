# Clipboard history

Search for **Clipboard History** in the launcher. Capture is off by default; click
Enable capture or press ⌘E to opt in. Local features require no account. Enabling
starts from the current pasteboard change count, so the existing clipboard is not
imported. A native helper checks for changes every 350 ms; rapid intermediate
copies may be missed.

Search saved text, file paths or source application IDs. Return pastes the selected
item into the previous application; ⌘Return copies it. Paste requires macOS
Accessibility automation permission. ⌘P pins/unpins, ⌘D deletes, ⌘⇧D requests
clearing all history (repeat to confirm; Escape cancels), and ⌘E pauses capture.
Pausing keeps saved history and expiry still runs. Buttons expose the same actions.

⌘R cycles retention presets: 1 day/100 items, 7 days/250 items, 30 days/500 items
(the default), and 90 days/1000 items. Pinned entries are exempt from age and count
limits. Retention runs after capture, before a history query, when settings change,
and every minute while the app is running. Clear removes pinned items too. These
are logical SQLite deletions: neither secure physical erasure of database/WAL pages
nor clearing the system clipboard is promised.

## Data and privacy

History stores text, HTML and one file URL per capture in the local SQLite database;
images and multi-file collections are not supported. It stores file paths, not file
contents. Combined captured payloads over 1 MiB are skipped. Duplicate content moves
to the front and preserves its pin. Source application is the frontmost application
at capture time, a best-effort attribution that can be wrong. History is excluded
from sync and SaaS APIs. The app data directory is private (0700); the database and
existing SQLite sidecars use 0600. This is not encryption at rest.

The helper skips items bearing the `nspasteboard.org` concealed, transient,
auto-generated or restored markers, and several legacy password-manager/clipboard
markers. Marker filtering depends on the copying application: unmarked passwords
and other sensitive text can still be saved. Review history and pause capture when
needed. No per-application capture exclusion UI is provided yet.

The helper is a trusted native child of XCast, with access to the system pasteboard;
it is not an extension worker and has no separate Seatbelt profile. Its executable
is content-addressed under the private data directory, verified before reuse, and
restarted after failure. A new helper baselines the clipboard rather than replaying
changes missed while it was stopped.

## Extension SDK

`Clipboard.read()` / `readText()` return the current clipboard at offset 0 and
saved previous items at integer offsets 1–5. Previous items exclude the current
content and use capture order, independent of pin ordering. Without enabled capture
and saved history, previous offsets return empty content. `Clipboard.copy` and
`Action.CopyToClipboard` forward `concealed` and `transient`, publishing the marker
and content together. Marked current content remains readable through the SDK;
the markers prevent history persistence, not access to the current clipboard.

Clipboard calls are mediated by the host. Any registered extension can request the
current clipboard and up to five previous items; there is no per-extension approval
prompt. Extension processes keep their existing Node and Seatbelt restrictions.
Clipboard JSON travels to the native script over stdin, not process arguments.
The SDK transport limits both serialized requests and responses to 1 MiB, so JSON
escaping can reject content smaller than the raw capture limit. Existing absolute
file paths and HTML with optional text are supported. `Clipboard.paste` with
`closeMainWindow: false` is supported for extension-driven paste: the host captures
the exact frontmost target PID before launcher activation, verifies it again before
sending Command-V, and fails closed if that target is gone or changed. Real-window
acceptance still requires an unlocked macOS session with Accessibility permission.

References: [Raycast Clipboard](https://developers.raycast.com/api-reference/clipboard),
[Actions](https://developers.raycast.com/api-reference/user-interface/actions),
[pasteboard conventions](https://nspasteboard.org/).
