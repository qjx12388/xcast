# 2026-12-02 — R5 Rich Pinnable Notes & Sleep-Aware Focus Sessions

**Features covered:** `CORE-10`, `CORE-11`, `CORE-41`.

## Delivered scope

### 1. Core Rich Notes, Checklists & Asset Validation (`CORE-10`)
- Added [`crates/xcast-core/src/notes.rs`](../../../crates/xcast-core/src/notes.rs) and initialized `note_metadata` inside [`Store::open`](../../../crates/xcast-core/src/lib.rs) with cascading cleanup in `Store::delete_entry`.
- Preserved lossless migration of existing plain `EntryKind::Note` rows (`pinned = false`, `sort_order = 0`, `created_at = updated_at` via `LEFT JOIN note_metadata`).
- Added pinned notes ordering, sort modes (`UpdatedDesc`, `CreatedDesc`, `TitleAsc`, `Manual`), manual per-bucket reordering (`Store::reorder_note`), word/character/task stats (`note_stats`), Markdown formatting helpers (`insert_formatting`), fenced-code-aware checklist parsing/toggling (`parse_checklists`, `toggle_checklist_item` preserving indentation and CRLF/LF line endings), and local attachment handling:
  - `import_note_asset`: enforces regular non-empty files `<= 5 MiB`, total asset cap `50 MiB`, magic-header signature checks matched against file extension (`PNG`, `JPEG`, `GIF87a`/`GIF89a`, `WEBP`), atomic `0o600` writes in `note-assets/`, and Markdown-safe alt escaping.
  - `resolve_note_asset_path`: accepts only local paths whose canonicalized target stays inside canonicalized `note-assets/` (rejects `..` traversal and external HTTP/HTTPS image URLs).

### 2. Independent Floating Pinnable Notes Window (`CORE-10`)
- Created [`crates/xcast-desktop/src/notes_window.rs`](../../../crates/xcast-desktop/src/notes_window.rs) and wired `xcast:notes` (`Floating Notes`), `xcast:new-note` (`Create Floating Note`), Root Search `Open in Floating Notes` action, and live SQLite sync revision polling in [`crates/xcast-desktop/src/main.rs`](../../../crates/xcast-desktop/src/main.rs).
- Supports movable/resizable `WindowKind::Normal` `"XCast Notes"` window, macOS `NSFloatingWindowLevel` float-on-top toggle (`set_window_floating`), search filtering, note pinning (`★`/`☆`), manual reordering, `Edit` / `Split` / `Preview` modes, Markdown toolbar + local image picker (`Attach Image/GIF…`), clickable preview checkboxes updating SQLite immediately, and keystroke autosave.

### 3. Sleep-Aware Focus Sessions, App Hiding & Browser Tab Blocking (`CORE-11`, `CORE-41`)
- Created [`crates/xcast-core/src/focus.rs`](../../../crates/xcast-core/src/focus.rs) with 5 curated offline categories (`social`, `news`, `video`, `messaging`, `shopping`), `Block` and `Allow` modes, strict domain normalization/subdomain matching (`domain_matches`), HTTP(S)-only evaluation exempting `localhost` and browser internal URLs, XCast + macOS system exemptions in `Allow` mode, and UTC wall-clock `FocusSession` (`pause`, `resume`, `extend`, sleep-expiry auto-completion in `FocusSession::load_active`, atomic `0o600` `focus-session.json` and 100-entry `focus-history.json`).
- Added `close_tab` (validating nonnegative safe integer `tabId`, using existing `tabs` permission) in [`browser/chrome/service-worker.js`](../../../browser/chrome/service-worker.js) with tests in [`browser/chrome/service-worker.test.mjs`](../../../browser/chrome/service-worker.test.mjs).
- Added AppKit `RunningApp`/`running_apps()` in [`crates/xcast-desktop/src/app_actions.rs`](../../../crates/xcast-desktop/src/app_actions.rs) and [`crates/xcast-desktop/src/focus_enforcer.rs`](../../../crates/xcast-desktop/src/focus_enforcer.rs) (`enforce_apps` using non-destructive `Action::Hide`, and `enforce_browser_tabs` closing matching tabs when browser extension is connected).
- Wired `xcast:focus-start`, `xcast:focus-status`, `xcast:focus-toggle-pause`, `xcast:focus-stop`, Settings entry, Focus-owned optional `keep_awake` (`Drop`/pause/stop/expiry cleanup), and 150ms loop expiry & enforcement in [`crates/xcast-desktop/src/main.rs`](../../../crates/xcast-desktop/src/main.rs).

### 4. Localizations (`zh-CN`, `zh-TW`, `ja`)
- Added 90 translation keys to [`crates/xcast-desktop/locales/messages.json`](../../../crates/xcast-desktop/locales/messages.json) (1,372 unique keys total; duplicate-key and placeholder parity checks passed).

## Security & permission boundary
- Note attachments are restricted to `PNG`/`JPEG`/`GIF`/`WEBP` magic headers `<= 5 MiB` (`50 MiB` total), stored locally with `0o600` permissions, and `resolve_note_asset_path` rejects remote image URLs and any path outside canonicalized `note-assets/`.
- Focus runs completely unprivileged and account-free: it hides distracting apps via macOS AppKit `NSRunningApplication.hide` (no process termination, no `/etc/hosts` or root modifications), blocks websites only via paired Chromium Native Messaging (`get_tabs` / `close_tab`) when connected, and guarantees Keep Awake release on pause, stop, expiry, or `Launcher::drop`.

## Verification ledger (2026-12-02)
- `git diff Cargo.lock Cargo.toml` -> empty (`0` changes).
- `node --test browser/chrome/service-worker.test.mjs` -> **6 passed, 0 failed**.
- `cargo test --locked -p xcast-core --all-features --quiet` -> **276 unit + 9 integration (285 total) passed; 0 failed** (includes 3 `notes` and 2 `focus` unit tests).
- `cargo test --locked -p xcast-launcher --features gpui/runtime_shaders --quiet` -> **36 lib + 68 bin (104 total) passed; 0 failed**.
- `cargo test --locked -p xcast-desktop --features gpui/runtime_shaders --quiet` -> **368 passed; 0 failed** (includes `notes_window` and `focus_enforcer` unit tests).
- `cargo clippy --locked --no-deps -p xcast-core --all-features --tests --quiet` -> exit `0` (`0` warnings in `notes.rs`/`focus.rs`).
- `cargo check --locked -p xcast-desktop -p xcast-launcher --features gpui/runtime_shaders --tests` -> exit `0`.
- Python validation on `crates/xcast-desktop/locales/messages.json` -> exit `0` (`1,372` unique keys, `0` duplicates, placeholder parity verified).

## Open items
- Live interactive GUI session testing floating `NotesWindow` drag/resize/image picker and real Chromium Focus tab closing / Safari AppleEvents site blocking.
- Multi-device E2EE note-asset attachment sync (`SYNC-02` / `R10`) and mobile Notes (`R11`).
- Windows/Linux implementations of Floating Notes window and OS-native Focus enforcement (`R8`), plus Calendar schedule triggers (`R2` / `R7`).
