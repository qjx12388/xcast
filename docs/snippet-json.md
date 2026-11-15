# Snippet JSON import and export

Both desktop clients provide **Import Snippets** and **Export Snippets** without
an account. Import follows the
[documented Raycast JSON example](evidence/2026-11-14-r3-snippet-json/reference.md):

```json
[
  {"name": "Greeting", "text": "Hello 👋\nWelcome", "keyword": ";hello"},
  {"name": "Address", "text": "221B Baker St., London"}
]
```

Choose a JSON file, review its names, text and requested keywords, then confirm
the import. Selection alone does not save anything. Cancel leaves content
unchanged. Each imported item receives a new identity, including items with the
same name as an existing snippet. Text and placeholders are stored literally;
import does not evaluate templates or copy or paste content.

Import saves the whole batch in one transaction. Invalid input or a database
failure leaves entries, keywords and pending sync changes unchanged. When a
requested keyword is already registered, the new snippet keeps that keyword
but cannot trigger expansion until the collision is resolved. The existing
registration is preserved. Import does not enable system-wide keyboard
observation. See [keyword behavior](content-documents.md).

Export writes an **unencrypted** JSON array with names, plain text and requested
keywords. It is an interchange file, not a full backup: it omits local expansion
enabled state, aliases, usage and team-sharing provenance. Requested inactive
keywords are included. Tagged snippets cannot be exported in this format;
export fails instead of silently removing tags. Save to a new path: an existing
file is never overwritten. On Unix, new export files use mode `0600`; Windows
uses the destination directory's inherited access controls.

## CLI

```sh
xcast-desktop snippets import snippets.json
xcast-desktop snippets export new-snippets.json
xcast-launcher snippets import snippets.json
xcast-launcher snippets export another-new-file.json
```

Use `XCAST_DATA_DIR` to select a profile, as with other CLI commands. An explicit
CLI import is the confirmation; it has no interactive review step. The command
reports the number imported and any inactive keywords, without printing snippet
bodies. Exports use the same plaintext format described above.

## Format boundaries

Only string `name`, string `text` and optional string `keyword` are accepted.
An absent or empty keyword means no requested keyword. Explicit nulls, extra
fields, missing required fields and wrong types are errors. This prevents a
file carrying unknown metadata or rich content from being partially imported.
An empty array is valid and imports nothing.

XCast limits files to 8 MiB and batches to 1,000 snippets. Names must contain
non-whitespace text and fit within 512 UTF-8 bytes. Text can be empty and is
limited to 1 MiB per item. Nonempty keywords use the
[existing expansion validator](text-expansion.md), including its body limits.
Names and bodies retain their exact spelling, whitespace, Unicode and line
breaks. Export uses the same bounds, with JSON escaping and indentation counted
toward its file limit. These limits and validation/collision choices are XCast
behavior, not established Raycast equivalence.

The public manual establishes the import example and review workflow; it does
not establish a complete Raycast export schema. Rich snippets, tag-bearing
files, encrypted `.rayconfig` backups, Quicklink files, exact native reference
validation and merge semantics remain open. See the
[evidence and platform gates](evidence/2026-11-14-r3-snippet-json/README.md).
