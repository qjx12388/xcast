# XCast local patch

Source: crates.io `global-hotkey` 0.9.0, archive SHA-256 `adda8c76a5139df3bae0eb0413c2cd746f66594e0bb66231a4daa0be3172da70`. The upstream MIT and Apache-2.0 licenses are included.

The sole source change passes `kEventHotKeyExclusive` to macOS `RegisterEventHotKey`. Without it Carbon can report success even when another process already holds the combination exclusively; XCast then cannot choose its fallback. `scripts/acceptance/launcher-shortcut.py` tests registration, restart, and an actual conflict with a separate process.

Remove this patch when a released upstream version provides equivalent exclusive registration and the acceptance test passes with that version. Review the patch when upgrading the dependency.
