# Quicklink JSON import and export

Both desktop clients provide **Import Quicklinks** and **Export Quicklinks**
without an account. The import shape follows the
[Raycast manual](evidence/2026-11-14-r3-quicklink-json/reference.md):

```json
[
  {"name": "Search", "link": "https://example.com/?q={argument}"},
  {"name": "Downloads", "link": "~/Downloads", "iconName": "folder-16", "openWith": "Finder"}
]
```

Choose a file, review its names, literal targets, icons and applications, then
confirm. Choosing or cancelling does not change content. Import does not open
targets, evaluate placeholders, fetch icons, run applications or execute a shell.
It saves each new entry, optional metadata and pending sync change in one
transaction. Invalid input or a database failure rolls back the entire batch.

An existing Quicklink with exactly the same name and target is skipped, even if
the incoming icon/application differs. Within one file, the first such entry
wins. The same name with a different target imports separately. New entries get
fresh identities and a target-derived display subtitle; existing entries and
their metadata are never replaced.
The manual documents duplicate skipping, while exact comparison and batch
failure rules are XCast choices awaiting native comparison.

## Export and metadata

Export writes a new **unencrypted** JSON file containing names, targets and
optional icon/application values. It refuses to overwrite an existing file.
Unix exports use mode `0600`; Windows inherits destination directory access
controls. Tagged entries and entries with custom nonempty subtitles cannot be
exported in this format: export fails before writing instead of discarding those
fields. A subtitle equal to the target is redundant and does not block export.
Aliases, shortcuts, favorites, usage and team provenance are excluded.
This file is interchange, not a full backup or encrypted `.rayconfig` file.

Icons and preferred applications are retained as device-local metadata. Their
presence in this JSON file does not add them to private sync or team sharing.
The macOS client only renders recognized bundled icons. Arbitrary icon paths or
URLs are preserved for export, not read or downloaded. The portable client does
not render imported icon metadata or support a preferred application; it reports
an unsupported-application error rather than opening in a different application.

Import accepts literal paths, deeplinks and template text for preservation.
**Import success does not establish launch support.** Current portable launch
supports validated HTTP(S) URLs with [ordinary argument prompts](evidence/2026-11-14-r3-quicklink-arguments/README.md), not filesystem paths, deeplinks or full dynamic
placeholders. Both clients support required/default/repeated arguments and URL
component encoding and [argument choices](evidence/2026-11-14-r3-argument-options/README.md);
exact native choice semantics and modifiers remain open. macOS supports
preferred application dispatch; paths, other placeholders and application
resolution are not verified by these transfer checks. The review warns about
these limitations. The preset Quicklink library and active-tab autofill remain
separate roadmap work.

## CLI

```sh
xcast-desktop quicklinks import quicklinks.json
xcast-desktop quicklinks export new-quicklinks.json
xcast-launcher quicklinks import quicklinks.json
xcast-launcher quicklinks export another-new-file.json
```

`XCAST_DATA_DIR` selects a profile. An explicit CLI import is confirmation;
there is no interactive review. Commands report counts without printing target
contents. CLI and GUI use the same core format and transaction behavior.

## XCast format limits

Only string `name`, string `link`, optional string `iconName` and optional string
`openWith` are accepted. Empty optional strings normalize to absent values.
Nulls, unknown fields, wrong types and missing required fields fail the batch.
An empty array is valid. Files are limited to 8 MiB and 1,000 items; names must
be nonblank and at most 512 UTF-8 bytes; targets must be nonblank and at most
1 MiB. Targets and optional metadata reject control characters; optional values
are at most 1,024 bytes. Accepted strings otherwise retain their exact spelling
and whitespace. JSON escaping and indentation count toward the export size cap.

These bounds, validation rules and export shape are XCast behavior. Public
documentation establishes the import fields and an unencrypted JSON export,
but does not establish Raycast's exact export serialization, matching
normalization, malformed-input behavior or cross-platform chooser interactions.
See the [checks and open gates](evidence/2026-11-14-r3-quicklink-json/README.md).
