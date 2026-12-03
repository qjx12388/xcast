# R3 clipboard enhancements, tag UI, calculator placeholders, custom themes and local backup/restore — 2026-12-02

This slice extends [R3](../../roadmap.md#r3--clipboard-snippets-quicklinks-and-portable-settings) in `xcast-core`, `xcast-desktop`, and `xcast-launcher` while keeping local features usable without an account and leaving `Cargo.lock` unchanged.

## Delivered capabilities and privacy/security boundaries

1. **Clipboard history filters, editing, sequential queue, AI handoff and bulk deletion (`CORE-05`, `CORE-37`, [`clipboard.rs`](../../../crates/xcast-core/src/clipboard.rs), [`desktop clipboard.rs`](../../../crates/xcast-desktop/src/clipboard.rs), [`main.rs`](../../../crates/xcast-desktop/src/main.rs)):**
   - Core store adds `ClipboardFilter` (`All`, `Text`, `Images`, `Links`, `Files`, `Pinned`), `ClipboardItem::title` + type classification/title helpers (`is_image`, `is_file`, `is_link`, `is_text`, `matches_filter`, `display_title`), idempotent `title TEXT` SQLite column migration, `Store::clipboard_history_filtered`, `Store::update_clipboard_item` (clearing stale HTML on text edits and keeping hashes consistent), and `Store::delete_unpinned_clipboard_history`.
   - Desktop Clipboard History UI adds filter chips, custom title renaming and text editing (`HostForm::ClipboardEdit`), plain-text `Paste as Plain Text` / `Copy as Plain Text`, FIFO multi-item paste queue (`QueueToggle`, `PasteNextQueued`, `ClearQueue` with `[Q#]` badges), searchable `⌘K` Action Panel + footer `Actions` button, right-hand detail preview pane, `Ask AI About Clipboard Item` (validated text up to 40,000 bytes or bounded UTF-8 file attachments), and two-step confirmed **Delete unpinned** (preserving pinned items).
   - **Open:** clipboard image OCR / QR decoding and arbitrary non-text/non-PNG pasteboard representation switching remain unimplemented.

2. **Snippet/Quicklink tag UI and `{calc}` / `{calculator}` placeholders (`CORE-06`, `CORE-07`, `CORE-35`, `CORE-36`, [`content.rs`](../../../crates/xcast-core/src/content.rs), [`arguments.rs`](../../../crates/xcast-core/src/arguments.rs), [`main.rs`](../../../crates/xcast-desktop/src/main.rs)):**
   - Core adds `parse_tags_csv` (max 32 unique nonblank tags up to 128 bytes each), `Store::all_content_tags`, and `Store::set_content_tags` backed by existing versioned `ContentDocument` / `content_tags` storage (rejecting tags on notes).
   - Core template engine extends `context_token`, `render_gap`, and `ai_gap` to evaluate `{calc ...}` and `{calculator ...}` (inline or quoted `expression="..."`, math and unit expressions via `search::calculator_entry`, plus pipe modifiers, rejecting empty/invalid expressions).
   - Desktop UI adds an optional `Tags` field to `Create/Edit Snippet`, Root Search `Edit Tags…` (`HostForm::ContentTags`) for Quicklinks and Snippets, visual `#tag` badges without modifying stored `Entry.subtitle`, and the 2-level **Filter by Tag** (`xcast:browse-tags`) browser.
   - **Open:** rich formatted snippet storage/editing, Quicklink library presets, browser active-tab autofill, and portable `xcast-launcher` tag UI remain open.

3. **Custom themes and presets (`CORE-33`, `CORE-16`, [`theme.rs`](../../../crates/xcast-desktop/src/theme.rs), [`main.rs`](../../../crates/xcast-desktop/src/main.rs), [`launcher main.rs`](../../../crates/xcast-launcher/src/main.rs)):**
   - Shared `theme.rs` adds `CustomTheme` with a zero-dependency CSS parser (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb(...)`, `rgba(...)`), WCAG relative-luminance contrast validation (`>= 3.0` for `text` on both `background` and `surface`, opaque `>= 80%` base slots), four built-in contrast-safe presets (`Midnight Indigo`, `Nord Frost`, `Warm Paper`, `Solarized Dark`), active persistence (`custom-theme.json`), and 64 KiB validated JSON import/export loaded by both `xcast-desktop` and `xcast-launcher`.
   - Desktop adds **Themes** (`xcast:themes` in Root Search and Settings) with live preset switching, a custom color editor (`HostForm::CustomTheme`), JSON import/export, and reset to default Light/Dark/System appearance.

4. **Selective local backup and restore (`CORE-34`, `CORE-16`, [`backup.rs`](../../../crates/xcast-core/src/backup.rs), [`lib.rs`](../../../crates/xcast-core/src/lib.rs), [`main.rs`](../../../crates/xcast-desktop/src/main.rs)):**
   - Core adds strict `#[serde(deny_unknown_fields)]` v1 `BackupDocument`, `BackupSelection` (`snippets`, `quicklinks`, `notes`, `launcher_preferences`, `favorites`), atomic `0o600` file export (`write_backup_file`), 16 MiB validated import (`read_backup_file`), and transactional `Store::restore_backup` deferring snippet keyword collisions and resolving command alias conflicts safely.
   - **Privacy boundary:** local backups never read, export, or restore secrets, API keys, cloud/OAuth tokens, clipboard history, AI conversation history, or extension credentials.
   - Desktop adds **Export Local Backup** (`xcast:backup-export`) and **Import Local Backup** (`xcast:backup-import`) with per-category checkboxes and an explicit pre-restore count review screen (`xcastBackupImportReview`) before mutating SQLite.

5. **Localization (`messages.json`):**
   - Appended 130 `[zh-CN, zh-TW, ja]` entries (1,160 total unique keys) to [`messages.json`](../../../crates/xcast-desktop/locales/messages.json) with placeholder parity verified.

## Verification (run after final code and localization edits)

| Check | Command | Result |
| --- | --- | --- |
| Lockfile invariant | `git diff Cargo.lock` | Empty (exit 0) |
| Localization JSON | Python duplicate-key + schema validation on `crates/xcast-desktop/locales/messages.json` | Exit 0 (`1,160` unique keys) |
| Full `xcast-core` suite | `cargo test --locked -p xcast-core --all-features --quiet` | 267 unit + 9 integration (276) passed, 0 failed |
| Full `xcast-desktop` suite | `cargo test --locked -p xcast-desktop --features gpui/runtime_shaders --quiet` | 358 passed, 0 failed |
| Full `xcast-launcher` suite | `cargo test --locked -p xcast-launcher --features gpui/runtime_shaders --quiet` | 36 lib + 67 bin (103) passed, 0 failed |
| Clippy & compile check | `cargo clippy --locked --no-deps -p xcast-core --all-features --tests --quiet` & `cargo check --locked -p xcast-desktop -p xcast-launcher --features gpui/runtime_shaders --tests` | Exit 0; 0 new warnings in added/edited files |

Notes on verification scope:
- Local GPUI builds on this host use `--features gpui/runtime_shaders` because Xcode (`27B47`) has `MetalToolchain` status `uninstalled`.
- Unit tests verify core storage, CSS/contrast validation, backup serialization/conflict handling, and plain-text extraction; live macOS GUI clicks, multi-app paste keystroke automation, and Windows runtime execution were not run in this session.
