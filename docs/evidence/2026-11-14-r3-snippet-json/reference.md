# Raycast snippet JSON: public reference

First-party sources accessed 2026-11-14; no native import or export was performed. These are documentation claims, not a complete behavioral specification.

[Raycast's Snippets manual, Importing Snippets](https://manual.raycast.com/snippets#importing-snippets), describes choosing a file in **Import Snippets**, reviewing entries, and confirming. For JSON it specifies an array of snippet objects with `name` and `text` required and `keyword` optional. The documented example includes an entry without `keyword`:

```json
[
  {
    "name": "Personal Email",
    "text": "sherlock@gmail.com",
    "keyword": "@@"
  },
  {
    "name": "Home Address",
    "text": "221B Baker St., London"
  }
]
```

The source says to save the file with a `.json` extension. It describes `name` as the title, `text` as the inserted content, and `keyword` as the expansion trigger; the example uses strings. The documented shape does not mention tags or rich formatting. Omission is not evidence that the importer rejects, preserves, or ignores extra fields.

[Import & Export](https://manual.raycast.com/import-export#export-snippets-or-quicklinks) says **Export Snippets** saves snippets as an unencrypted JSON file without a passphrase. It does not provide an export schema or state whether metadata or formatting round-trips. Its separate descriptions of `.rayconfig` import and v1 migration have their own merge rules; those rules should not be assumed to apply to the individual JSON snippet importer.

The published example does not specify null or empty keyword handling, type coercion, whitespace preservation, duplicate and keyword-collision handling, invalid item behavior, atomicity, tag or rich-content representation, field ordering, or exact exported values. These require controlled native observation before claiming behavioral parity. The manual lists Snippets on Mac, Windows and iOS, but this alone does not establish JSON import/export availability or identical behavior on every platform.
