# Raycast Quicklinks JSON and library: public reference

First-party sources accessed 2026-11-14. These are documentation claims; no native import, export, or GUI probe was performed.

## JSON import and export

[Quicklinks: Import Quicklinks](https://manual.raycast.com/quicklinks#import-quicklinks) describes importing a JSON file containing an array of objects. It specifies required string fields `name` (title) and `link` (URL), plus optional string fields `iconName` and `openWith`. If absent, `iconName` uses the default Quicklink icon and `openWith` uses the default web browser. Its examples include these objects, preserving literal braces and file paths:

```json
[
  { "link": "https://duckduckgo.com/?q={argument}", "name": "Search DuckDuckGo" },
  { "openWith": "Finder", "iconName": "folder-16", "link": "~/Downloads", "name": "Downloads" }
]
```

The same page says Raycast reports how many items were added and how many duplicates skipped; it defines a duplicate as another Quicklink with the same title and content. It does not define matching normalization, conflicts within a file, invalid-record handling, transaction behavior, string emptiness, nulls, extra fields, accepted icon names, or how `openWith` resolves applications. The examples establish only the shown forms, not a complete accepted URL or filesystem validation policy. Create Quicklink supports web URLs, file and folder paths, deeplinks and search URLs; its optional Open With control is marked Mac only.

[Import & Export](https://manual.raycast.com/import-export#export-snippets-or-quicklinks) states that the **Export Quicklinks** command saves an unencrypted JSON file with no passphrase; it does not publish an exact export schema or specify metadata round-trip. Its separate `.rayconfig` import and v1 migration rules must not be assumed to describe the individual Quicklinks JSON importer.

## Library and placeholders

[Quicklinks: Add from Library](https://manual.raycast.com/quicklinks#add-from-library) directs users to **Settings → Quicklinks → Add from Library**, search ready-made Quicklinks, and select one to open a prefilled Create Quicklink form. A search-term preset uses `{argument name="Query"}`; the user may adjust it before saving. The page does not specify a library API, full catalog, ordering, synchronization, or offline behavior. JSON import and adding from the library are separate documented flows.

[Dynamic Placeholders](https://manual.raycast.com/dynamic-placeholders#arguments) says up to three different arguments are supported. Matching named arguments reuse a value; unnamed arguments each produce an input. A default makes an argument optional, and `options` supplies choices. [Modifiers](https://manual.raycast.com/dynamic-placeholders#modifiers) says Quicklink substitutions percent-encode special characters by default, while `raw` opts out; an explicit `percent-encode` modifier also exists. This describes execution, not an instruction to encode placeholder text when reading or writing JSON.

## Scope for implementation

The sources support a bounded import of arrays containing the documented required string fields and handling duplicates by same title and content, with clear limits on unsupported optional metadata. They do not establish enough to claim full Raycast validation, icon/application resolution, export schema fidelity, library catalog parity, or platform-specific behavior. Unknown fields, invalid rows, metadata preservation, and the exact duplicate comparison require controlled native verification. The manual labels Quicklinks available on Mac, Windows, and iOS, but that label alone does not establish that each import/export or library operation exists identically on every platform.
