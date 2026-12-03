# 2026-12-02 — R4 Offline Dates/Calculator History & R5 macOS Window Workflows

**Features covered:** `CALC-03`, `CALC-04` (preview calculator history), `CORE-09`, `CORE-25`, `CORE-26`.

## Delivered scope

### 1. Offline date, workday, and timezone calculator (`CALC-03`)
- Added [`crates/xcast-core/src/calculator_dates.rs`](../../../crates/xcast-core/src/calculator_dates.rs) and hooked it into [`search::calculator_entry`](../../../crates/xcast-core/src/search.rs) after comma normalization and before dimensional/unit parsing so natural-language expressions (`3pm EST in PST`, `2026-12-31 - 2026-12-02`) do not misparse as unit arithmetic.
- Implemented deterministic offline calculation (`calculate` / `calculate_at`):
  - Relative dates and times (`today`, `tomorrow`, `yesterday`, `now`, `days`/`weeks`/`months`/`years`/`hours`/`minutes`/`seconds ago` or `from now`, `in N workdays`) with month-end clamping and leap-year handling.
  - Weekday lookups (`next monday`, `last friday`), calendar differences (days and Mon–Fri workdays), and calendar properties (`week number of ...`, `day of year ...`, `days in ...`).
  - DST-aware timezone conversions (`resolve_tz` supporting IANA zones with `/`, common abbreviations, and 70+ world cities) and Unix epoch timestamp conversions (`10`-digit seconds and `13`-digit milliseconds).
  - Account-free and local only; weekday-only workday math excludes regional public holidays.

### 2. Preview Launcher Calculator History (`CALC-04`)
- Updated [`crates/xcast-launcher/src/actions.rs`](../../../crates/xcast-launcher/src/actions.rs) and [`crates/xcast-launcher/src/main.rs`](../../../crates/xcast-launcher/src/main.rs) with `xcast:calculator-history` (`Calculator History`):
  - Automatically records copied `EntryKind::Calculator` results to local SQLite (`Store::record_calculation`), excluding private sync.
  - Supports live filtering (`filter_calculator_history`), Enter copy, `Ctrl+D` item deletion, `Ctrl+Shift+D` history clear, searchable `Ctrl+K` Action Panel (`Copy Result`, `Delete Calculation`, `Clear Calculator History`), and `Esc` root restoration.

### 3. Native macOS window management, gaps, undo, switcher & layouts (`CORE-09`, `CORE-25`, `CORE-26`)
- Extended [`crates/xcast-desktop/src/window_management.swift`](../../../crates/xcast-desktop/src/window_management.swift):
  - Converts Cocoa `NSScreen.visibleFrame` into global top-left Quartz/AX `"frame"` coordinates on `"desktops"` (accounting for menu bar, Dock, and negative secondary display origins), tested by `"geometry-check"` (`passed == 6`).
  - Extracted shared `targetWindow` lookup and added `"focus"` operation (un-minimize if minimized, `AXRaiseAction`, and `NSRunningApplication.activate`).
  - Exposed validated `pub(crate) fn window_management_request` (including `"focus"` `pid:number` validation) in [`crates/xcast-desktop/src/extension.rs`](../../../crates/xcast-desktop/src/extension.rs).
- Added [`crates/xcast-desktop/src/window_workflows.rs`](../../../crates/xcast-desktop/src/window_workflows.rs) and wired [`crates/xcast-desktop/src/main.rs`](../../../crates/xcast-desktop/src/main.rs):
  - 21 positioning commands (`WindowPreset::ALL`: Left/Right/Top/Bottom Half, four quarters, First/Center/Last Third, First/Last Two Thirds, Maximize, Almost Maximize, Center, Reasonable Size, Make Larger/Smaller, Next/Previous Display).
  - Bounded per-window undo stack (`WindowUndoHistory`: up to 10 snapshots/window across 64 windows) + `xcast:win-restore`, skipping missing/unchanged desktops during restore.
  - Outer screen margins and inner tile gaps (`0..=64` px) stored locally in `window-gaps.json` (`0o600` atomic write) via `xcast:win-gaps` (`Configure Window Gaps`).
  - Live searchable Window Switcher (`xcast:window-switcher`) showing open active-Space windows with app icons, display index, pixel dimensions, Enter-to-focus, and `⌘K` actions (`Left Half`, `Right Half`, `Maximize`, `Center`, `Move to Next Display`, `Refresh Window List`).
  - Multi-app Window Layouts (`xcast:window-layouts` + `CaptureWindowLayout` form, max 50 layouts in `window-layouts.json`) storing normalized display rectangles and replaying with `display_index % active.len()` monitor-disconnect fallback and collision-free matching across multiple windows of the same app.

### 4. Localizations (`zh-CN`, `zh-TW`, `ja`)
- Added 122 translation keys to [`crates/xcast-desktop/locales/messages.json`](../../../crates/xcast-desktop/locales/messages.json) (1,282 unique keys total; duplicate-key and placeholder parity checks passed).

## Security & permission boundary
- Native window inspection, positioning, resizing, and focusing execute in the macOS Accessibility helper (`xcast-window-management`) which explicitly enforces `AXIsProcessTrusted()` and excludes XCast's own host PID and helper PID.
- Gap settings and captured window layouts are persisted locally inside XCast's user data directory (`window-gaps.json`, `window-layouts.json`) with owner-only `0o600` permissions; no account or cloud connection is required.

## Verification ledger (2026-12-02)
- `git diff Cargo.lock Cargo.toml` -> empty (`0` changes).
- `cargo test --locked -p xcast-core --all-features --quiet` -> **271 unit + 9 integration (280 total) passed; 0 failed** (includes 4 new `calculator_dates` unit tests).
- `cargo test --locked -p xcast-launcher --features gpui/runtime_shaders --quiet` -> **36 lib + 68 bin (104 total) passed; 0 failed** (includes `calculator_history_records_filters_deletes_and_clears`).
- `cargo test --locked -p xcast-desktop --features gpui/runtime_shaders --quiet` -> **365 passed; 0 failed** (includes `window_management_validates_bounds_before_using_accessibility`, `window_management_reports_visible_desktops` checking `"frame"` + `"geometry-check"` == 6, and 7 `window_workflows::tests` unit tests).
- `cargo clippy --locked --no-deps -p xcast-core --all-features --tests --quiet` -> exit `0`.
- `cargo clippy --locked --no-deps -p xcast-desktop -p xcast-launcher --features gpui/runtime_shaders --tests` filtered for new/edited files -> `0` warnings.
- `cargo check --locked -p xcast-desktop -p xcast-launcher --features gpui/runtime_shaders --tests` -> exit `0`.
- Python validation on `crates/xcast-desktop/locales/messages.json` -> exit `0` (`1,282` unique keys, `0` duplicates, `[zh-CN, zh-TW, ja]` non-empty strings, exact `{...}` placeholder parity).

## Open items
- Live interactive macOS Accessibility GUI acceptance moving/focusing/restoring third-party application windows in an active desktop session (helper tests in `extension.rs` verified `desktops`, `geometry-check`, and pre-AX ID/bounds validation).
- Offline calculator public holiday calendars and online calculators (`CALC-05` weather, `CALC-06` flights, `CALC-07` places/routing); preview `xcast-launcher` currency rate integration.
- Rich Notes (`CORE-10`), Focus (`CORE-11`), and Windows/Linux implementations of window positioning/switcher/layouts in `xcast-launcher`.
