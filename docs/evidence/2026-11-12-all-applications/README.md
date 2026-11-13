# Complete launcher application list — 2026-11-12

The application index contained apps that the empty-query ranking discarded
after eight suggestions. Name searches also stopped at 64 results. Empty search
now keeps every application, with favorites/recent items first and unused apps
alphabetically under Applications. Other suggestion kinds retain their existing
limit. English, Simplified Chinese, Traditional Chinese and Japanese include the
Applications and Suggestions labels.

The launcher scans `/Applications`, `/System/Applications`,
`/System/Library/CoreServices/Applications` and `~/Applications`. Deep subfolders
are included; app-bundle contents and directory symlinks are not traversed.
This does not inventory arbitrary app locations elsewhere on disk.

Validation:

- `desktop-tests.log`: all 278 desktop tests passed, including 120 apps with
  more than eight recently used apps, favorites, and more than 64 name matches.
- `release-build.log`: standalone Release bundle built successfully.
- `signature.log`: strict deep signature verification passed (local ad-hoc).
- `result.json` and `acceptance.log`: isolated native acceptance compares an
  independent directory inventory with every application exposed in the list,
  searches 80 deeply nested fixtures, selects the last result, clears the query,
  and checks background installation/removal in both SQLite and the native list.
- `empty-search.png` / `empty-search.json`: full empty-query list; the screenshot
  shows its first viewport while the accessibility snapshot covers all rows.
- `last-result.png` / `last-result.json`: the 80th matching fixture is selected
  and visible at the bottom after scrolling.
- `installed.json`: the daily-use bundle was gracefully restarted with existing
  data. All 159 apps from the conventional directories are present in its native
  list, with no test fixtures remaining. The isolated run exposed all 240 apps
  (159 installed plus 81 fixtures) and passed background addition/removal.

The acceptance harness uses temporary app directories/data and an isolated
Keychain namespace, sends no synthetic keyboard events and launches no indexed
apps. Its polling connections explicitly close: a first run exhausted Python's
file descriptors because a SQLite connection context only ends transactions.
The fixture folders are removed after acceptance.

Reproduce on an unlocked Mac with Accessibility and screen capture authorized:

```sh
cargo test -p xcast-desktop
scripts/bundle-macos.sh --release --standalone
python3 scripts/acceptance/application-index.py --output output/application-index
```

This is acceptance on the current Mac. Physical keyboard/IME, human VoiceOver,
a clean Mac and notarization remain deferred.
