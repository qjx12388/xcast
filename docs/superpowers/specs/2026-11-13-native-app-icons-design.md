# Native application icons for Windows and Linux

Date: 2026-11-13
Status: Approved design, pending implementation

## Goal

Replace the Windows/Linux launcher’s initial-only application markers with
native application icons where a supported icon can be resolved locally.
Win32 and UWP applications are in scope on Windows; Linux Desktop Entry `Icon=`
sources are in scope. Missing, unsupported, or failed icons retain the existing
initial/favorite marker.

This is the second of three desktop projects. It does not change single-instance
activation, implement tray/autostart, or include AI conversations.

## Requirements

- Application entries and search remain usable before icons finish loading.
- Icon work runs in the background and updates existing rows without resetting
  query, selection, focus, or form state.
- No `Entry` or SQLite schema change is needed; icons are a catalog/UI side
  channel keyed by entry ID.
- No network icon download is introduced.
- The cache is scoped by `XCAST_DATA_DIR`, so isolated profiles do not share it.
- Every failure falls back to the existing initial/favorite marker without
  preventing launch or flooding the footer with routine icon errors.

## Architecture

Add a launcher-owned icon resolver/coordinator. The catalog returns its existing
entries plus a map from entry ID to a platform icon source. The UI first renders
the existing marker, resolves icons asynchronously, and stores resolved cache
paths in an `entry_icons` map with a pending set to prevent duplicate work.

Cache files live under the current data directory. A cache key includes the
canonical source identity, file size, and modification time. Writes use a
private cache directory and atomic temporary-file replacement. A changed source
may be retried on a later scan; a failure is retained only for the current
catalog generation.

### Windows: PowerShell extraction, Rust rendering

Reuse the existing bounded PowerShell catalog pattern. Keep application entries
independent of icon extraction, and perform extraction in background batches.

For Win32 applications, resolve an executable or shortcut icon source where
available. Use shortcut `IconLocation` when present, otherwise the shortcut
target or an available executable path. `System.Drawing.Icon` extraction writes
its native-size PNG (typically 32 px) to the profile cache without forced
upscaling. An unresolvable `.appref-ms` or registered app
uses the normal fallback; it is not a fatal catalog error.

For UWP applications, parse the package family/application identity from the
Start Apps AppID. Resolve the installed package and application manifest, then
select the application’s `Square44x44Logo` resource, with the package logo as a
fallback when necessary. Choose local scale and target-size variants
deterministically, preferring the variant nearest to 64 px. Existing PNG assets
can be validated and used directly; no remote resource lookup is allowed.

PowerShell output and process lifetime retain explicit bounds. Rust validates
returned cache paths and file signatures before passing them to GPUI.

### Linux: Desktop Entry icon resolution

Read the existing `Icon=` value while parsing the Desktop Entry.

- An absolute PNG/SVG/ICO path is used directly after regular-file and size
  validation.
- A theme name is resolved through the standard hicolor icon roots and
  `/usr/share/pixmaps`, using user XDG data directories before system roots.
- Theme names may contain only letters, digits, `.`, `_`, and `-`; path
  separators, parent traversal, and absolute theme names are rejected.
- Select the closest available size to 64 px, preferring scalable SVG over a
  small bitmap when it avoids upscaling.
- XPM and unknown formats return no icon and retain the existing marker.

The initial implementation does not query desktop-specific theme configuration
or recursively implement every icon-theme inheritance rule. Hicolor and pixmaps
are the documented fallback roots.

## UI data flow

1. A catalog generation renders entries immediately with existing markers.
2. The coordinator checks the profile cache and schedules only missing sources.
3. Background batches return `entry ID → validated cache path` results.
4. The main window applies results only for IDs still present in the current
   catalog generation, updates `entry_icons`, and redraws the affected list.
5. A 60-second rescan or manual refresh replaces source metadata and permits
   changed sources to resolve again without clearing unrelated UI state.

A successful icon render replaces the marker with a 32 px image. A missing or
failed image leaves the marker intact. No application launch waits for an icon.

## Validation and error handling

- Icon files are regular files of at most 2 MiB.
- Only PNG, SVG, and ICO are accepted. Validate the path and known signature or
  extension before giving the file to GPUI; decode failure falls back.
- Cache filenames are derived from the source key, not raw untrusted names.
- Cache creation never follows a symlink into an attacker-selected output path.
- PowerShell batch output remains bounded, and malformed records are skipped
  without hiding otherwise valid applications.
- Icon failures are diagnostic log details, not routine footer warnings.
- Results for removed application IDs are discarded.

## Tests and acceptance

### Package tests

Linux tests cover absolute paths, hicolor and pixmaps lookup, nearest-size and
SVG selection, invalid theme names, missing files, unsupported XPM, the 2 MiB
limit, cache reuse, and source-mtime/size invalidation.

Windows tests cover catalog field tolerance, shortcut icon selection, UWP
manifest/resource selection, malformed records, cache keys, and source changes.
A Windows CI test extracts a real executable icon and validates a non-empty PNG.
A synthetic UWP package fixture verifies manifest and scale selection; it is not
presented as acceptance of an actually installed UWP application.

### Real-window acceptance

Extend the isolated Linux X11 harness with a Desktop Entry using a known 64×64
PNG. Search so the fixture row is first, capture the owned window, and inspect
the icon region with ImageMagick. Assert the known icon pixels are present and
that the existing nonblank/content and launch checks still pass. Keep the Xvfb
and window-manager limits explicit.

### Completion checks

Run core/launcher tests, strict launcher clippy, release builds, the desktop
workflow on Windows and Ubuntu, and full macOS CI. Update
`docs/cross-platform.md`, `docs/compatibility.md`, `docs/remaining-tasks.md`,
and dated evidence with actual results. Do not claim universal icon extraction,
a real installed-UWP matrix, XPM support, or pixel-identical system rendering.
