# Slice 9 Evidence — P1 Utilities, Opt-In Online Calculator, Rich Snippets, Cross-Platform Window Management & Pop-Out Windows (2026-12-02)

Date: `2026-12-02`
Status: **Implemented & Automated Tests Verified (`partial` R2/R3/R4/R5/R8; live OS/TCC/GUI & external provider runs open)**

## 1. Summary of Changes

### `xcast-core`
- **`translator` (`crates/xcast-core/src/translator.rs`):** 12 supported languages (`TRANSLATION_LANGUAGES` with `Auto Detect`), 16 KiB bounded `build_translation_prompt`, atomic `0o600` `TranslationHistory` (`translation-history.json`, capped at 100 entries), and `translate_with_settings` (`ai` feature).
- **`quicklink_library` (`crates/xcast-core/src/quicklink_library.rs`):** 16 curated presets across Developer, Reference, and Search (`QUICKLINK_PRESETS`), `search_presets`, and idempotent `install_preset` with tags.
- **`auto_quit` (`crates/xcast-core/src/auto_quit.rs`):** `AutoQuitConfig` (`auto-quit.json`), `AutoQuitRule` (idle timeout clamped `1..=1440` minutes), `is_protected_app` exemptions (`Finder`, `XCast`, `loginwindow`, `Dock`, `SystemUIServer`, `explorer.exe`), and pure `AutoQuitTracker::due_to_quit`.
- **Scheduled backups (`crates/xcast-core/src/backup.rs`):** `BackupScheduleFrequency` (`Off`/`Daily`/`Weekly`), `BackupScheduleConfig` (`backup-schedule.json`, retention `1..=30`), and `run_scheduled_backup_if_due` writing atomic `0o600` local JSON backups excluding secrets and clipboard history.
- **Rich snippets & bounded nesting (`crates/xcast-core/src/content.rs`, `arguments.rs`):** `SnippetFormat` (`Plain`/`Markdown`/`Html`), SQLite `snippet_formats` table with triggers, `render_snippet_html` HTML escaping + sanitization (stripping `<script>`, `on*` event attributes, `javascript:` URIs), and `expand_nested_snippets_bounded` (max depth 8, 128 KiB cap, cycle rejection).
- **Shared currency (`crates/xcast-core/src/currency.rs`):** Moved `Currency` / `Rates` / `Cache` / `is_query` / `fetch` from `xcast-desktop` into `xcast-core` for cross-client reuse with thin re-export in `xcast-desktop`.
- **Opt-in online calculator (`crates/xcast-core/src/calculator_online.rs`):** `OnlineCalculatorSettings` (`online-calculator.json`, **disabled by default**: `enabled: false`), parsers for `= weather`, `= forecast`, `= distance`, and `= flight`, `haversine_km`, explicit geometric vs driving route distinction, and SSRF-pinned `evaluate_online_query` (`ai` feature).
- **Shared window layouts & geometry (`crates/xcast-core/src/window_layouts.rs`):** Moved `WindowPreset`, `WindowRect`, `DesktopInfo`, `WindowInfo`, `WindowGaps`, `WindowUndoHistory`, `WindowLayout`, `capture_layout`, `plan_layout_apply`, and `compute_preset_target` into `xcast-core`.

### `xcast-desktop` (macOS)
- **Swift helper (`crates/xcast-desktop/src/native_apple.swift`, `build.rs`, `native_apple.rs`):** Compiled `xcast-native-apple` helper exposing TCC-gated `contacts-search`, `contacts-create`, `calendar-upcoming`, `calendar-create`, `ocr-image`, and `cameras-list`, plus meeting URL extraction and `CameraPreferences`.
- **Screenshots & OCR (`crates/xcast-desktop/src/screenshots.rs`, `main.rs`):** Screenshot folder scanner, paste latest screenshot, clipboard image OCR via `ocr_temp_png_bytes` (`0o600` + RAII `Drop` cleanup).
- **Hyper Key (`crates/xcast-desktop/src/hyper_key.rs`):** Opt-in `HyperKeyConfig` (`hyper-key.json`) using `/usr/bin/hidutil` only on explicit save, with immediate restore-defaults.
- **System Commands (`crates/xcast-desktop/src/system_commands.rs`):** Added Eject All Disks, Media Play/Pause/Next/Previous, Toggle Wi-Fi (`detect_wifi_interface` + `networksetup`), and Toggle Do Not Disturb (`shortcuts run`).
- **UI & Background Ticks (`crates/xcast-desktop/src/p1_views.rs`, `main.rs`, `app_actions.rs`, `window_workflows.rs`):** Wired Translator, Contacts, Calendar, Screenshots OCR, Camera, Auto Quit (30s tick), Hyper Key, Quicklink Library / Quicklink From Tab, Scheduled Backups (300s tick), Online Calculator Settings, Snippet `SnippetFormat` dropdown + HTML clipboard copy + nested expansion, and closed-app launching in `window_workflows::apply_layout`.

### `xcast-launcher` (Windows / Linux / Portable GPUI)
- **`platform_ops.rs`:** Added cross-platform window management (`list_windows_and_desktops`, `focus_window`, `apply_window_preset`, `restore_last_window`, `capture_layout_live`, `apply_layout_live`, pure `parse_wmctrl_windows` / `parse_wmctrl_desktops`) with Win32 (`EnumWindows`/`SetWindowPos`/`ShowWindow`), Linux X11 (`wmctrl`/`xdotool`) + explicit Wayland error fallback, and macOS delegation notice; `KeepAwakeGuard` (Win32 `SetThreadExecutionState`, Linux `systemd-inhibit`, macOS `caffeinate`) reaped on disable/`Drop`; non-destructive `enforce_focus_windows` minimizer; and `running_app_ids_and_frontmost` / `polite_quit_apps` for Auto Quit.
- **`ai.rs`:** Added streaming follow-up queueing (`queued_prompts: VecDeque<String>`, `MAX_QUEUED_FOLLOWUPS = 8`, FIFO auto-dispatch inside `drain()`), Edit & Resend (`history.edit_and_truncate`, per-user-message `"Edit"`, `"Cancel Edit"`, `"Save & Resend"`), `"Pop Out"` button, and unit test.
- **`popout_windows.rs`:** Standalone GPUI windows via `cx.open_window`:
  - `PopoutNotesWindow` (`CORE-10`, `xcast:popout-notes`): search, sort cycle, pin/unpin, two-step delete confirmation, Markdown toolbar (`insert_formatting`), interactive checklists (`parse_checklists`/`toggle_checklist_item`), footer `note_stats`, singleton focus/reuse.
  - `PopoutAiChatWindow` (`AI-01`/`AI-20`, `xcast:popout-ai-chat`): conversation filter/search sidebar, edit-and-truncate user prompts, streaming loop bound to weak handle, 8-turn follow-up queue, Stop/Retry/Tools/Reasoning/Export MD/Profile controls, singleton focus/reuse.
- **`actions.rs` & `main.rs`:** Wired new `PanelAction` / `SubView` / `Action` items, `TranslatorDialog`, shared `Currency`, opt-in `OnlineCalculatorSettings` offline Root Search guard, Quicklink Library, Window Switcher / Layouts / 21 presets / Restore, Keep Awake, Auto Quit (30s tick), Scheduled Backups (300s tick), Focus 5s window minimizer, Snippet `SnippetFormat` & bounded nested expansion, and unit tests.

### Localization
- Merged **197** missing Slice 9 keys into [`crates/xcast-desktop/locales/messages.json`](../../../crates/xcast-desktop/locales/messages.json) (`1,942` total `[zh-CN, zh-TW, ja]` entries) with Python validation (`I18N_VERIFIED_OK`: zero duplicate keys, 100% key coverage across all 7 touched/new source files, 100% `{...}` placeholder parity).

## 2. Security & Privacy Boundaries
- **No account required:** All local utilities, Rich Snippets, Quicklink Library presets, Notes, Focus, Auto Quit, Scheduled Backups, Hyper Key, Screenshots, Window Management, and Offline Calculator work without signing in.
- **Opt-in online calculator:** `OnlineCalculatorSettings.enabled` defaults to `false`; Root Search checks the disabled guard and emits zero network requests unless opted in. Enabled lookups pin public HTTPS addresses (`validate_public_https_url`), disable redirects and proxies, bound responses to 64 KiB, and clearly separate geometric distance from estimated driving duration.
- **macOS TCC & system boundaries:** `xcast-native-apple` invokes macOS Contacts, EventKit, Vision, and AVFoundation subject to OS user consent; Hyper Key `/usr/bin/hidutil` remapping applies only on explicit user save and restores cleanly.
- **Cross-platform window/OS boundaries:** `xcast-launcher` avoids shell interpolation for X11 window IDs (strict hex/decimal validation), fails honestly on Wayland when `wmctrl` is blocked, keeps XCast and protected OS processes exempt from Focus/Auto Quit actions, sanitizes HTML snippets before clipboard export, and bounds nested snippet recursion (depth 8, 128 KiB output cap, cycle & ambiguity rejection).
- **Scheduled backups:** Atomic `0o600` JSON exports exclude secrets, credentials, AI history, and clipboard history.

## 3. Verification Results (Observed)

All checks ran cleanly on macOS after final code & localization edits (`Cargo.toml` and `Cargo.lock` untouched):

| Command | Result |
| --- | --- |
| `git diff --exit-code Cargo.lock Cargo.toml` | Exited `0` |
| `node --test browser/chrome/service-worker.test.mjs` | **6 passed**, 0 failed |
| `cargo check --locked -p xcast-core --quiet` | Exited `0` |
| `cargo test --locked -p xcast-core --all-features --quiet` | **323 passed** (314 unit + 9 integration), 0 failed |
| `cargo test --locked -p xcast-launcher --no-default-features --quiet` | **42 passed**, 0 failed |
| `cargo test --locked -p xcast-launcher --features gpui/runtime_shaders --quiet` | **115 passed** (42 lib + 73 bin), 0 failed |
| `cargo test --locked -p xcast-desktop --features gpui/runtime_shaders --quiet` | **375 passed**, 0 failed |
| `cargo clippy --locked --no-deps -p xcast-core --all-features --tests --quiet` | Exited `0` |
| `cargo clippy --locked --no-deps -p xcast-launcher --features gpui/runtime_shaders --tests --quiet` | Exited `0` |
| `cargo check --locked -p xcast-desktop -p xcast-launcher --features gpui/runtime_shaders --tests --quiet` | Exited `0` |

## 4. Open / Explicit Acceptance Boundaries
- Live macOS GUI/AX/TCC sessions (`Contacts`, `Calendar`, `Vision` OCR, `AVFoundation` camera picker, `hidutil` Hyper Key, Accessibility window move/resize/launch).
- Live Windows (`Win32` `EnumWindows`/`SetWindowPos`/`SetThreadExecutionState`, GPUI Pop-Out windows) and Linux X11/Wayland GUI runtime acceptance (`wmctrl`/`xdotool`/`systemd-inhibit`, explicit Wayland fallbacks).
- Live external HTTPS responses against Open-Meteo, Nominatim/OSRM, Frankfurter, flight status endpoints, and live AI translation/chat provider endpoints.
