# Native Mac Extension Store browser

The user requested the Mac interface before registry work. This increment adds
the searchable root command **Browse Extension Store**, using the existing
native list/detail renderer. It browses real local registrations, groups commands
by package directory, and displays package metadata, commands and location.
Search matches package title/name/description and registered command titles.

The welcome screen and persistent banner explicitly mark online discovery and
installation as unavailable. Browsing requires no account. Return does not
launch commands, and the Store has no action panel. Local metadata is unverified
plain text; it does not establish publisher identity or package trust. No
extension worker is started and no execution permission boundary changes.

Missing/corrupt/non-regular/oversized manifests keep the registration visible
with unavailable metadata. Manifest I/O runs off the UI thread, uses nonblocking
open, checks the opened file type, and reads at most 256 KiB. A stalled regular
file on a network mount can still delay the background load; there is no load
timeout. Async results check generation/current view and use the current query.

## Verification

- [Desktop tests](desktop-tests.log): **162 passed**, including three Store tests
  for grouping/search/restore/plain-text details, invalid registrations/missing
  manifests, FIFO/oversized manifests and empty/error states.
- [Clippy](desktop-clippy.log): desktop all targets passed with existing warnings.
- [Build and ad-hoc development bundle](bundle.log): passed, including signature
  verification. This is not a distribution-signed or notarized app.
- [Workspace formatting](fmt.log): passed; `git diff --check` passed.
- [Separate review](review.md): initial blocking-I/O finding addressed; final
  review found no definite blocker in this scope.
- [Native acceptance](native-acceptance.log) and [result](native/result.json):
  passed serially on the local unlocked Mac with an isolated temporary database.
  The input source was restored and test processes were stopped afterward.

Native acceptance covers the root command, empty catalog, two packages grouped
from three registered commands, details, keyboard Up/Down, search by command,
no matches, clearing search, mouse selection, invalid metadata, Return/Cmd-K
read-only behavior, Escape/back and reopening. Fixture commands would write an
execution marker; it remained absent. Screenshots and OCR are retained, including
[welcome](native/empty-welcome.png), [package details](native/package-details.png),
[invalid metadata selected by mouse](native/mouse-selection.png),
[search](native/search-command.png), and [no matches](native/no-matches.png).
The images were also visually inspected for content clipping and selection.

Retained initial harness failures describe an overlong Unix socket data path,
OCR reading zero as `O`, and a mouse coordinate selecting the preceding row.
The harness now uses a short temporary data directory, normalizes that specific
OCR ambiguity, and clicks the calibrated row center. An earlier long welcome
title/content was shortened after visual inspection. Final native acceptance
passes on the rebuilt bundle; generated helper binaries/databases are omitted.

Registry/backend, online search, install/update/remove, and S5's full
search → install → root-entry acceptance remain pending. Phase B's unfinished
work stays [deferred](../../phase-b-deferred-2026-11-08.md). Full workspace/bridge
tests, production signing, GitHub Actions and OS-version coverage were not
repeated for this desktop-only increment. Delivery is local only.
