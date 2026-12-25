# Compatibility status

## Current feature audit — 2026-11-14

### 2026-12-25 — Desktop Icon Resolution, Input Observer, File Search & Drag-Guide Responsiveness (`xcast-desktop`)

- **Batched macOS Icon Resolution & Scoped Freshness Sweeps (`crates/xcast-desktop/src/{file_icon.rs,main.rs}`):**
  - Batched cache-miss icon extraction into chunks of 8 paths per `/usr/bin/osascript -l JavaScript` invocation (`file_icon::resolve_batch`), hoisting `NSFileManager`, `NSWorkspace`, and generic `.app` TIFF data once per batch and switching `hasVisiblePixels` to CoreImage `CIAreaMaximumAlpha` (with `colorAtXY` fallback). Cache hits return immediately without spawning `osascript`, and `v3` `Contents/Resources` invalidation semantics remain unchanged.
  - Scoped periodic `IconsCheckOnly` sweeps to visible `Mode::Search` / `Mode::FileSearch` entries while keeping full sweeps on `CatalogChanged`.
- **Input Observer Early-Returns & File Search Loading State (`crates/xcast-desktop/src/main.rs`):**
  - Added unchanged-query early-returns per mode in the main `input_entity` observer (tracking IME composition changes in `EmojiSearch` and dropping its duplicate `cx.notify()`) so cursor moves, clicks, and selection updates no longer re-run `filter_search()`, rebuild host-filtered `ExtensionView` JSON trees, or wipe active currency status messages.
  - Added `file_search_loading` in `Mode::FileSearch` so `request_files()` renders `"Loading folder…"`, `"Loading recent files…"`, or `"Searching files…"` instead of flashing `"No results"` during debounce and background Spotlight scans.
- **Drag-Guide Overlay & Compact Height Throttling (`crates/xcast-desktop/src/{window_guides_native.m,main.rs}`):**
  - Dirty-checked `(hasCurrentLayout, wasVisible, col, row, safe_frame, active_zone, freePlacement)` before calling `setNeedsDisplay:YES`, and gated `orderWindow:NSWindowBelow` on visibility, screen frame, or window level changes during window drags.
  - Tracked `compact_height_applied` so `Launcher::render` only invokes `window_lifecycle::set_launcher_height` when `compact_mode` or collapsed state changes instead of scanning `NSApp.windows` on every frame.
- **Local-First & Security Boundaries:** All changes stay 100% local and account-free with `Cargo.toml`/`Cargo.lock` untouched and extension isolation unchanged.

### 2026-12-25 — macOS `/System/Library/CoreServices` App Indexing (`xcast-core`, `xcast-desktop`, `xcast-launcher`)

- **Top-Level CoreServices Application Discovery & Agent Filter (`crates/xcast-core/src/paths.rs`, `crates/xcast-desktop/src/app_catalog.rs`, `crates/xcast-launcher/src/catalog.rs`):**
  - Added `/System/Library/CoreServices` as a **non-recursive** root alongside recursive `/Applications`, `/System/Applications`, `/System/Library/CoreServices/Applications`, and `~/Applications` so user-launchable `.app` bundles such as `Finder.app` appear in Root Search without recursing into internal `.bundle`/`RemoteManagement`/`TimeMachine` helper subdirectories or double-scanning `/System/Library/CoreServices/Applications`.
  - Added shared `xcast_core::is_launchable_macos_core_service_bundle` (bounded `512 KiB` `Info.plist` reader, XML parser with nested-dict/array/self-closing tag isolation, and macOS `/usr/bin/plutil` conversion for binary `bplist` files) to exclude `LSUIElement`/`LSBackgroundOnly` UI agents and bundles missing `CFBundleExecutable` or `CFBundleIconFile`/`CFBundleIconName`.
  - Scoped stale-entry cleanup in `app_catalog::refresh_roots` by root mode (`parent() == Some(root)` for non-recursive roots) and automatically pruned previously indexed CoreServices agents that no longer pass the filter.
  - **Local-First & Security Boundaries:** 100% local and account-free; `Cargo.toml` and `Cargo.lock` remain untouched; `app_uninstall.rs` continues restricting uninstallation to `/Applications` and `~/Applications`.

### 2026-12-20 — Main Window 3×5 (15-Zone) Drag Guide Lines (`xcast-desktop`, macOS)

- **Click-Through Native 3×5 Guide Overlay (`crates/xcast-desktop/src/{window_guides.rs,window_guides_native.m,window_lifecycle.rs,build.rs,input.rs,main.rs}`):**
  - Displays a non-activating, click-through (`ignoresMouseEvents = YES`), borderless overlay (`"XCast Window Guides"`) directly behind the summoned `"XCast"` main window covering the active display's `visibleFrame` while dragging.
  - Divides the uniform `24 px`-inset safe area (`safe_frame`) into 3 columns (`Left`, `Center`, `Right`) × 5 rows (`Top`, `Upper-Middle`, `Center`, `Lower-Middle`, `Bottom`) — 15 equal zones — with minimal Raycast-style dual-pass dashed boundary/divider lines, `8 pt` intersection cross-marks, a subtle active-cell hairline, and solid accent edge/row/center alignment lines (no active zone fill or dashed landing preview box).
  - Snaps `"XCast"` smoothly on mouse release into the active 1-of-15 position (outer columns/rows flush to the `24 px` `visibleFrame` margin; middle column and center row centered; Upper-Middle/Lower-Middle midway between Top/Bottom and Center), with live `⇧ Shift` (or `⌥ Option` when macOS Option-drag tiling is disabled) bypass for pixel-free placement.
  - Tracks multi-display drags across screens, uses a `30 ms` `NSRunLoopCommonModes` timer alongside local `LeftMouseUp`/`FlagsChanged` monitors to reliably end tracking inside AppKit's window-drag loop, cancels/hides immediately on hide/resign-key/resign-active/miniaturize/close, and suppresses false triggers during programmatic `set_launcher_height`, `window.resize`, and snap animations.
  - Exposes safe deferred `performWindowDragWithEvent:` drag handles across the full header (including the mode heading bar and empty search bar) and full footer (`launcher-mode-heading-drag`, `launcher-header-drag`, `launcher-footer-drag`) while keeping non-empty `TextInput` selection and all header/footer buttons responsive.
  - **Local-First, Dependencies & Platform Boundaries:** 100% local and account-free; `Cargo.toml` and `Cargo.lock` remain untouched; untrusted extension processes retain their existing permission boundary and cannot control the overlay; `restore_main_window_if_no_normal_window_visible` ignores `"XCast Window Guides"`. Cross-platform `xcast-launcher` (Windows/Linux) does not implement this native macOS overlay.

### 2026-12-20 — Cross-Display Window Switching Fixes (`xcast-core`, `xcast-desktop`, `xcast-launcher`)

- **macOS Window Helper Filtering, Multi-Space Active Resolution & Cross-Display Settlement (`crates/xcast-desktop/src/{window_management.swift,extension.rs}`):**
  - Filtered `windows()` / `active` to non-hidden regular apps (`!app.isHidden`) and manageable `AXWindow` elements (`isManageableWindowElement`: rejects minimized windows, non-`AXWindow` roles such as Chrome's `AXHelpTag` hover URL status bubble, and `AXUnknown`/`AXHelpTag`/`AXSystemFloatingWindow`/`AXDesktop` subroles).
  - Updated Space resolution (`resolveWindowDesktopID`) to match any active Space ID on the window's screen instead of only `spaceIDs(for:).first`, preserving multi-Space (`canJoinAllSpaces`) windows on secondary displays.
  - Added host-only `preferredActivePid` support on `windows-and-desktops` and `active-and-desktops` (`preferredActiveIndex`: `kAXFocusedWindowAttribute` → `kAXMainWindowAttribute` → first window of PID). Extension-facing `"windows"` and `"active"` operations do not accept `preferredActivePid`, and `"set"` remains strictly separated from host-only `"set-clamped"`.
  - Fixed `apply()` and `settled()` cross-display resizing to shrink only axes exceeding the target size (`preMoveShrinkSize`), reposition before resizing on retries, re-anchor origin if resize drifted it, and wait until both retries finish before accepting clamped settlement (`shouldAcceptClampedSettled`: `retryCount >= 2 && elapsed >= 0.32 && stableCount >= 4 && onTargetDisplay`). Extended `matching-check` from `18` to `43` assertions.
- **Host Active PID Forwarding & Pinned-Tile Monitor Race Guard (`crates/xcast-desktop/src/{window_workflows,window_lifecycle}.rs`):**
  - Forwarded `frontmost_app_pid().or_else(last_external_app_pid)` as `preferredActivePid` on host `windows-and-desktops` / `active-and-desktops` queries.
  - Hardened `enforce_pinned_tiles_once` with `pinned_entry_matches` (`window_id`, `desktop_id`, and `locked_rect`) so an in-flight poll cannot snap a window back to its previous display or update a stale entry after cross-display re-pinning.
- **Picker Display-Switching & Scope Auto-Upgrade (`crates/xcast-core/src/window_layouts.rs`, `crates/xcast-desktop/src/main.rs`, `crates/xcast-launcher/src/main.rs`):**
  - Added `resolve_tile_scope_after_display_switch` so switching Target Display in `Tile App Windows` upgrades `TileScope::ActiveDisplay` to `TileScope::AllDisplays` only when the target display has `0` matching windows and another display has `> 0`.
  - Added missing `move-tiled-next-display` and `move-tiled-to-display` handlers to `xcastPositionWindow` (generalizing `MoveTiledPickerState.return_target: Option<WindowGapsReturn>` so `Esc` restores either `TileAppPicker` or `PositionWindowPicker`).
  - Added `close_action_panel` and invoked it on in-place picker actions across `xcastTileAppWindows`, `xcastPositionWindow`, `xcastMoveTiledDisplay`, `xcastSelectTileWindows`, and `xcastWindowSwitcher`.
- **Local-First & Security Boundaries:** All window management remains 100% local and account-free; untrusted extension processes retain their restricted boundary and cannot pass `preferredActivePid` or `allowAppClamping` (`set-clamped`).
- **Verification:** `cargo test --locked -p xcast-core window_layouts` (`26 passed`), `NO_PROXY=127.0.0.1,localhost cargo test --locked -p xcast-desktop --features gpui/runtime_shaders window_management_reports_visible_desktops` (`1 passed`, `matching-check` `passed: 43`), `window_workflows` (`17 passed`), `xcast-launcher` (`105 passed` bin), `cargo clippy --locked -p xcast-core -p xcast-desktop -p xcast-launcher --features gpui/runtime_shaders --all-targets -- -D warnings` (`0 warnings`), and live isolated Google Chrome repro on `Color LCD` (`space:5`) ↔ `2778X` (`space:257`) confirming `RAW_AX role=AXHelpTag subrole=AXUnknown size=(313.0, 22.0)` is filtered out and `active-and-desktops` / `set-clamped` move the real `2560×1410` `AXWindow` cleanly both ways. Installed `/Applications/XCast.app` was not overwritten.

### 2026-12-18 — Phase 6: Cross-Platform `xcast-launcher` Parity, 4-Language Localization & Signed Release Bundle

- **Portable Pure-Rust Parity (`crates/xcast-launcher/src/{main,popout_windows}.rs`):**
  - Added `xcast:create-daily-note` (`Store::open_or_create_today_daily_note`), `xcast:wrapped-2026` (local summary copy + deterministic SVG/PNG wallpaper export via `export_wrapped_file`), and `xcast:import-mcp-servers` (`discover_local_mcp_import_sources` + validated `upsert_user_server_at`).
  - Added `Auto-Sort Tasks` (`toggle_and_sort_checklist_item`) and `↑`/`↓` checklist reordering (`reorder_list_item`) in `PopoutNotesWindow`.
  - Switched `SubView::CalculatorHistory` filtering directly to Unicode-case-insensitive `Store::search_calculator_history`. Inherits `xcast-core` crypto, travel-time, space-separated currency sums, Chinese date normalization, and dynamic system proxy for trusted AI provider calls.
- **4-Language Localization (`crates/xcast-desktop/locales/messages.json`):**
  - Audited all literal `i18n::text(...)` calls across `xcast-desktop/src` and `xcast-launcher/src` plus Phase 1–6 built-in command titles/subtitles; added `92` `[zh-CN, zh-TW, ja]` entries (`3,983` total keys, valid UTF-8 JSON, `0` schema errors, exact placeholder parity).
- **Dependency Integrity:** `Cargo.toml` and `Cargo.lock` remain untouched. Local features remain 100% account-free; untrusted extension workers, scripts, and external MCP clients keep their existing permission boundaries.

### 2026-12-18 — Phase 5: Wrapped 2026, Screen Awareness, Contacts Mutations, UI Polish & Dynamic System Proxy (`xcast-core`, `xcast-desktop`)

- **Local Wrapped 2026 (`crates/xcast-core/src/wrapped.rs`, `crates/xcast-desktop/src/{p1_views,main}.rs`):**
  - Added 100% local, account-free `compute_wrapped_summary`, `render_wrapped_markdown`, deterministic `1920x1080` XML-escaped SVG wallpaper (`render_wrapped_wallpaper_svg`), pure-Rust `640x360` PNG wallpaper (`render_wrapped_wallpaper_png`), and symlink-safe atomic `export_wrapped_file`.
  - Exposed `xcast:wrapped-2026` (`Wrapped 2026`) with host-gated Copy Summary / Export SVG / Export PNG actions defaulting to `~/Desktop/XCast-Wrapped-2026.{svg,png}`; never reads secret values or clipboard contents.
- **Screen Awareness (`crates/xcast-desktop/src/{native_apple.swift,native_apple.rs,main.rs}`):**
  - Added `pick-screen-element` (Accessibility + optional Screen Recording gated region screenshot via `/usr/sbin/screencapture -x -R`, `0o600`, `<= 2 MiB`, `3 s` timeout) and `xcast:send-element-to-ai` (`Send Screen Element to AI`).
  - Fail-closed password protection inspects the hit element and up to 6 AX ancestors, refusing `AXSecureTextField` with `blockedSecureField: true` and zero text/screenshot capture. Prompt formatting escapes `</screen_element>`, caps output to `6 KiB`, and frames captured text strictly as untrusted data.
- **Contacts Update / Delete & Host-Confirmed AI Tools (`crates/xcast-desktop/src/{native_apple.swift,native_apple.rs,mcp_server_host.rs,ai_chat_window.rs}`):**
  - Added `contacts-update` and `contacts-delete` native Apple subcommands plus `UpdateContactInput`, `contacts_update`, and `contacts_delete` wrappers.
  - Added `confirm_host_mutation_dialog` (strictly fail-closed under tests/`XCAST_HEADLESS`) and registered `contacts_update` / `contacts_delete` AI Chat tools when `allow_contacts` is enabled, requiring native macOS confirmation on every mutation call.
- **UI Polish (`crates/xcast-desktop/src/{markdown,ai_chat_window,notes_window,main}.rs`):**
  - Added modifier-held Favorites shortcut badges (`⌘1`–`⌘9` on macOS, `^1`–`^9` elsewhere) and direct digit launching in empty Root Search.
  - Refined Compact Mode collapsed search-bar card (no bottom divider, subtle `↓ Expand` pill).
  - Added deterministic 6-color tinted glyph tiles for Quicklinks in Root Search.
  - Added `markdown::group_markdown_blocks` and pinned sticky table headers above scrollable bodies (`max_h(280 px)`) for tables exceeding 6 rows in AI Chat, Floating Notes, and Detail views.
  - Added orange (`>= 75%`) and red (`>= 90%`) AI usage warning pills in AI Chat and menu bar badges (`🟠`/`🔴`), plus streaming-safe inline **Rename** in AI Chat (enabled while streaming, never overwritten on message append).
- **Dynamic System Proxy / PAC (`crates/xcast-core/src/{proxy,ai}.rs`):**
  - Added `crates/xcast-core/src/proxy.rs` (`parse_scutil_proxy_output`, `read_env_proxy_snapshot`, `detect_system_proxy`, `is_local_bypass_host`, `host_matches_no_proxy`, bounded no-eval `evaluate_pac_script_for_url`, and `resolve_proxy_for_url`), wired **only** into trusted AI provider HTTP requests in `ai.rs::client_for_url` while keeping loopback/localhost/private IPs direct.
  - **Security boundary unchanged:** `extension_http.rs`, `currency.rs`, `calculator_online.rs`, and SSRF-pinned `web_fetch`/`web_search`/`img_client` paths retain strict `.no_proxy()` and per-hop DNS pinning.

### 2026-12-18 — Phase 4: Core Productivity — MCP, Dictation, Notes, Calculator & Paired Browsers (`xcast-core`, `xcast-desktop`, `browser/chrome`)

- **MCP Import, Opt-In Host Context Tools & Loopback Registration (`crates/xcast-core/src/{mcp,mcp_server}.rs`, `crates/xcast-desktop/src/{mcp_server_host,ai_views,p1_views,main}.rs`):**
  - Added `parse_mcp_servers_json` / `discover_local_mcp_import_sources` and `xcast:import-mcp-servers` (`xcastHost: "mcp-import"`) for one-click import from local desktop client configs (`mcpServers`/`servers`/`mcp_servers`/array, validated via `validate_server`).
  - Added default-`false` opt-in context flags (`share_calendar`, `share_browser_tabs`, `share_ai_commands`, `share_approved_mcp_tools`) and host-provider implementations (`upcoming_calendar`, `list_browser_tabs` via `browser_bridge::request("get_tabs", ...)`, `list_ai_commands`, `list_approved_mcp_tools`). Permanent security exclusions remain unchanged: raw/concealed Clipboard History, Keychain secrets, API keys, OAuth tokens, shell execution, and arbitrary filesystem access are never exposed.
  - Added loopback `POST /mcp/register` gated on `allow_client_registration == true` (default `false`), no `Origin` header, loopback `Host`, valid label, and fail-closed native host confirmation (`mcp_client_register`). Renamed `"oauth-pkce"` action title in `ai_views.rs` to `"Sign In (OAuth)…"`.
- **Dictation Rewrite Level, Em-Dash Guard & Diagnostics (`crates/xcast-core/src/{dictation,ai_commands}.rs`, `crates/xcast-desktop/src/{native_apple.swift,ai_chat_window.rs,p1_views.rs,main.rs}`):**
  - Added `DictationRewriteLevel` (`None`/`Light`/`Strong`) on `DictationSettings` and `Dictation` form dropdown; switched all AI cleanup call sites (`main.rs`, `ai_chat_window.rs`) to `post_process_transcript_with_options` so `None` skips AI calls completely and `Light`/`Strong` run `strip_unwanted_em_dashes` (also reinforced in `builtin:fix-spelling`).
  - Added `build_dictation_issue_diagnostics` and read-only `dictation_report_issue` tool in AI Chat gated on `allow_dictation`. Shortened post-stop `finalSem.wait` in `native_apple.swift` from `1.2 s` to `0.35 s` and enriched `emitStreamError` with `reason`, `locale`, and `onDevice`.
- **Notes Daily Note, Join All Spaces & Checklist Sorting (`crates/xcast-core/src/notes.rs`, `crates/xcast-desktop/src/{notes_window,main}.rs`):**
  - Added `daily_note_title`, `Store::open_or_create_daily_note`, and `xcast:create-daily-note`.
  - Added `NSWindowCollectionBehaviorCanJoinAllSpaces` (`1 << 0`) toggle for floating notes, `auto_sort_checked` toolbar preference (`toggle_and_sort_checklist_item`), and `↑`/`↓` checklist row reordering (`reorder_list_item`) in Preview.
- **Calculator Parity (`crates/xcast-core/src/{currency,calculator_online,calculator_money,calculator_history,calculator_dates}.rs`, `crates/xcast-desktop/src/{main,saas_ui}.rs`):**
  - Added 14-coin crypto conversion (`BTC`, `ETH`, `SOL`, `USDC`, `USDT`, `HYPE`, `ZEC`, `DAI`, `NEAR`, `SUI`, `HBAR`, `TAO`, `CRO`, `QNT`) with 3–4 letter ticker parsing, pure `convert_crypto_amount`, and fixed-query SSRF-pinned CoinGecko fetch (`api.coingecko.com`, `no_proxy()`, `Policy::none()`, `<= 64 KiB`, `5 min` cache) gated strictly behind `OnlineCalculatorSettings.enabled` (offline hint when disabled; user-typed queries are never sent).
  - Added `parse_distance_query_extended` and `format_distance_result_adjusted` supporting inline travel-time arithmetic (`+ 2h`, `- 15m`, `+ 1h 30m`) and unit conversion (`in seconds`/`minutes`/`hours`), keeping existing `parse_distance_query` / `format_distance_result` backward-compatible.
  - Added exact `BigRational` `try_eval_space_separated_currency_sum` for 2+ same-currency standalone tokens (e.g., `$39.42 $2,035.24` → `$2,074.66`; rejects mixed currencies and bare numbers).
  - Added Unicode `.to_lowercase()` `Store::search_calculator_history` and verified/tested non-ASCII case-folding in `saas_ui::filter` (`ÜBER`/`über`, `ÉLÈVE`/`élève`, `МОСКВА`/`москва`).
  - Added Chinese date expression support and repeated-unit normalization (`年年`→`年`, `月月`→`月`, `日日`→`日`, e.g. `3个月后`, `2年后`, `10天后`, `3月月后`, `2026年年12月月02日日`).
- **Paired Browser Nickname & Last Profile (`crates/xcast-desktop/src/{browser_bridge,settings_window}.rs`, `browser/chrome/{popup.html,popup.js,service-worker.js}`):**
  - Added optional `nickname` and `last_profile` fields on `PairedClientInfo`/`PairedClientRecord`, `rename_paired_client` (`0o600` atomic write, control-char stripping, 64-char cap), and profile capture on `pair`/`auth` handshakes.
  - Added inline **Rename** controls and `last_profile` badges in Settings → Browser Bridge, plus optional `Profile / Nickname` storage (`xcastProfileName`) sent on `pair`/`auth` from the Chrome extension.

### 2026-12-18 — Phase 3: In-App Agents Workspace Mode (`xcast-core`, `xcast-desktop`)

- **Agent Task Store & Fail-Closed Workspace Boundaries (`crates/xcast-core/src/{ai_cli_providers,ai_workspace}.rs`):**
  - Added workspace-scoped `run_cli_binary_in_dir` and `run_cli_prompt_in_dir` (canonicalizing and verifying target directory).
  - Added `AgentTask`, `AgentTaskStep`, `AgentApprovalRequest`, `agent-tasks.json` (`0o600` atomic write, symlink & `2 MiB` rejection, `100` task / `200` step caps), and `task_from_chat_handoff`.
  - Added fail-closed `validate_workspace_dir` (blocking relative paths, `/etc`, `/private/etc`, `/System`, `/Library/Keychains`, `~/.ssh`, `~/.aws`, `~/.gnupg`, and XCast's own app-support directory), `validate_workspace_write_path` (blocking `..`, absolute paths, symlinks, `.env*`, `*.pem`, `*.key`, `id_rsa*`, `id_ed25519*`), read-only `collect_workspace_snapshot` (`<= 40` entries, depth `<= 2`, `<= 8 KiB`), and `parse_agent_approval_proposal` (`xcast-command` / `xcast-write` fenced blocks; never auto-executed).
- **Agents Workspace Window & AI Chat Handoff (`crates/xcast-desktop/src/{agents_window,ai_chat_window,main}.rs`):**
  - Added dedicated standalone `Agents Workspace` (`xcast:agents`) window supporting account-free Claude Code CLI, Codex CLI, BYOK profiles, and local Ollama via `xcast_core::ai::run_with_options`, persona cycling, optional folder selection, streaming output, cancel flag, and fail-closed `Approve & Execute` / `Deny` gates for `WriteFile`, bounded `RunShellCommand` (`30 s` timeout, `16 KiB` cap), and `RunCliInWorkspace`.
  - Added **`Continue in Agents`** in Floating AI Chat handing off the active conversation into `Agents Workspace` via `ai_chat_agents_handoff` outbox. Untrusted extension workers have no access to `open_agents_window` or approval execution.

### 2026-12-18 — Phase 2: Root Search Widgets (`xcast-core`, `xcast-desktop`)

- **Shared Widget Model & Persistence (`crates/xcast-core/src/widgets.rs`):**
  - Added `WidgetsConfig` (`widgets.json`, `0o600` atomic write, symlink & `256 KiB` size rejection, default empty slot list so first-run Root Search stays uncluttered with zero unsolicited permission/network triggers), max `4` enabled slots (`16` saved), `1/4|1/2|3/4|Full` widths with 4-column row packing, `starter_slots()` (local `Latest Notes` + `AI Usage`), unified `WidgetSnapshot`/`WidgetContent` across all 7 `@raycast/api@2.18.1` `Widget` templates + `Empty`, and `format_timer_display`.
- **Built-In Account-Free Providers & Stale Fallback (`crates/xcast-desktop/src/widgets_host.rs`):**
  - Added 6 built-in widgets: **Next Meeting** (native Apple Calendar), **Weather** (opt-in SSRF-pinned Open-Meteo when Online Calculator enabled; offline prompt otherwise), **Media Playing** (checks running Music/Spotify only—never launches apps—with inline `⏮`/`⏸`/`▶`/`⏭` controls), **Flight Tracking** (opt-in Online Calculator + configured flight code), **AI Usage** (100% local active provider/model + chat/message counts), and **Latest Notes** (100% local SQLite `Store::list_notes`).
  - Added `merge_refresh_result` preserving previous snapshots marked `Stale` on refresh failure instead of blanking cards.
- **Extension Widget Hosting & Security Boundary (`crates/xcast-desktop/src/extension.rs`, `p1_views.rs`, `main.rs`):**
  - Added `list_extension_widgets` (canonicalized dedup, non-symlink `dist/<name>.js`, min `60 s` / default `900 s` interval), `run_widget_snapshot` (background `invoke_widget` closing cleanly on first non-loading snapshot), and `invoke_widget_action` (explicit click-only interactive path).
  - Added `Manage Widgets` (`xcast:manage-widgets`) and `Configure Widget` form gated on `extension_control.is_none()`, plus a compact Root Search widget strip rendered only on empty Root Search (`query.trim().is_empty()`).

### 2026-12-18 — Phase 1: `@raycast/api@2.18.1` SDK Parity & Actionable HUDs

- **Pinned `@raycast/api@2.18.1` Baseline (`extensions/bridge/{ai-models,constants,manifest,sdk,worker}.mjs`, `scripts/{check-raycast-exports,check-raycast-members,generate-icon-approximations}.*`):**
  - Updated `AI.Model` to `193/193` entries (added `OpenAI_GPT-6.3_Astra`, `Vercel_Muse_Ember_1.1`, `Vercel_GLM-5.4`; retained deprecated remaps unchanged), `Icon` to `563/563` entries (all 85 new icons including exact Raycast spelling `Avocado: 'avacado-16'`, backed by 85 newly generated ISC Lucide aliases or public-domain geometric SVGs in `extensions/bridge/icons/`), and `Color` with deprecated `Color.Brown` dynamic color.
  - Extended `scripts/check-raycast-exports.mjs` and `scripts/check-raycast-members.mjs` to inspect leading-space-indented value-bearing exported namespaces (such as `Widget`) and check property presence via `in` so getters like `OAuth.clientIdMetadataDocument` pass without hardcoding a Raycast URL (`88/88` top-level value exports, `141/141` nested runtime members).
  - Implemented the `Widget` namespace (`EmptyState`, `Charts` + `.Item`, `Gauges` + `.Item` + `.Variant`, `List` + `.Item` + `.Layout`, `Media`, `Stats` + `.Item`, `Status`, `Timer`), `manifest.mjs` widget `preferences` preservation, `worker.mjs` `invoke_widget` entrypoint (`entryPointType: 'widget'`, `launchType: 'background'`), 12-item / 120-point chart thinning & gap preservation, exclusion of unsupported `Action.Push`/`Action.SubmitForm`, and background-refresh guards blocking `showToast`, `showHUD`, `confirmAlert`, `OAuth.PKCEClient.authorize`, `OAuth.HostClient.connect`, `openCommandPreferences`, and `openExtensionPreferences` unless executing an explicit widget action callback. (Root Search widget hosting UI arrives in Phase 2.)
  - **Actionable `showHUD` (`HUDAction` `primaryAction`/`secondaryAction`):** Extended `sdk.mjs::showHUD` to validate actions, emit UUID `id` and action titles, and fire each callback once on `toast_action` (bounded to 16 active HUDs). Updated `crates/xcast-desktop/src/{notification,accessibility,main,extension}.rs` to render HUD action buttons when declared, auto-dismiss actionable HUDs after 8 s (2 s for plain HUDs), dismiss on action trigger (`Enter`, `⌘⇧1`, `⌘⇧2`, click, or AX press), and keep `no-view` workers alive for up to 10 s after `result` (`request_id: "1"`) only when an actionable HUD was emitted.
  - **Local-First & Security Boundaries:** All local features remain usable without an account; widget workers remain untrusted background processes unable to show UI prompts or start interactive OAuth without an explicit user action.

### 2026-12-16 — Auto-Hide Inactive Main Window (`xcast-desktop` & `xcast-launcher`)

- **Inactive Main Window Auto-Hide (`crates/xcast-desktop/src/{window_lifecycle,clipboard,extension,mcp_server_host,main}.rs`, `crates/xcast-launcher/src/{main,ai}.rs`):**
  - **Main Window Only on macOS (`xcast-desktop`):** When the main `"XCast"` window transitions from active to inactive (`observe_window_activation` -> `handle_window_activation`), `window_lifecycle::hide_main_window_if_inactive()` re-checks live AppKit state (`!isHidden`, `!isKeyWindow`, `isVisible`, `!isMiniaturized`) and orders out (`[native orderOut: nil]`) **only** the main `"XCast"` `NSWindow` instead of calling `cx.hide()`, keeping open Settings, Floating Notes, AI Chat, and HUD/Toast popups visible. Existing reopening paths (`Alt+Space` global hotkey, Dock/Spotlight `application.on_reopen`, and `Cmd+Tab` / `applicationDidBecomeActive:` restoration) restore the main window cleanly.
  - **Cross-Platform Auto-Hide (`xcast-launcher`):** Initialized `window_was_active` from `window.is_window_active()` and added `observe_window_activation`: on macOS, orders out only the `"XCast"` main window when other normal-level (`level == 0`) XCast windows are visible (otherwise calls `cx.hide()`) and wires `application.on_reopen` to restore via `activate_launcher`; on Windows/Linux, minimizes only the main window (`window.minimize_window()`).
  - **Transient Focus-Transfer Guards:** Preserves the main window when deactivation is caused by native modal alerts/sheets (`modalWindow`, `attachedSheet`), modeless `NSOpenPanel`/`NSSavePanel` (`isKindOfClass: NSSavePanel` on macOS plus `NativeDialogGuard` across all 8 Open/Save call sites in `xcast-launcher`), Toast action focus on `"XCast Notification"`, File Search Quick Look (`file_preview.is_active()`), extension `Action.ToggleQuickLook` (`QuickLook` `InactiveHideGuard` with 200 ms open-preview polling), Translator selection capture (`translator_capturing_selection`), `Clipboard.paste(closeMainWindow: false)` (`paste_keep_open_to_captured_target`), and external `osascript` confirmation alerts (`extension.rs` & `mcp_server_host.rs`).
  - **Acceptance, Local-First & Security Boundaries:** Updated `scripts/acceptance/file-actions-window.py` to foreground XCast after spawning an unrelated background `qlmanage` process. All local features remain usable without an account; extension/script/MCP workers retain their existing untrusted-process boundaries; `Cargo.toml` and `Cargo.lock` remain unchanged.
  - **Verification:** `NO_PROXY=127.0.0.1,localhost cargo test --locked -p xcast-desktop -p xcast-launcher --features gpui/runtime_shaders` (`xcast-desktop` `578` passed, `0` failed; `xcast-launcher` `54` lib + `104` bin passed, `0` failed), `cargo clippy --locked -p xcast-desktop -p xcast-launcher --features gpui/runtime_shaders --all-targets -- -D warnings` (`0` warnings), and `cargo build --locked -p xcast-desktop -p xcast-launcher --features gpui/runtime_shaders` (`exit 0`). Live macOS GUI check was skipped because the session screen was locked (`CGSSessionScreenIsLocked: True`), and physical Windows/Linux desktop runs remain unrun on this host.
  - **Clipboard Paste `CGPreflightPostEventAccess` Guard, Direct All-Apps Request & Focus Settle (`crates/xcast-desktop/src/{clipboard_native.m,clipboard.rs,main.rs,translator_ui.rs}`, `packaging/macos/Info.plist`):** Added a fail-closed `CGPreflightPostEventAccess()` check in `xcast_clipboard_paste` (triggering `CGRequestPostEventAccess()` directly in GUI mode and returning status `4` with restart / all-app override guidance instead of falsely reporting success when WindowServer drops synthetic `⌘V`, restoring the hidden GUI launcher without stealing focus in headless tests), dynamically resolved macOS 27.3 `kAXTrustedCheckOptionTargetBundleIdentifier` / `kAXTrustedCheckTargetAllApplications` via `dlsym` to check target/all-apps trust and register all-apps authorization requests, added pre-hide `clipboard::preflight_paste_access()` in `paste_clipboard_item`, wired `prompt_or_open_privacy_settings` to invoke `xcast_request_macos_permission` (`AXIsProcessTrustedWithOptions(kAXTrustedCheckOptionPrompt: true)` / `CGRequestPostEventAccess()` / `CGRequestListenEventAccess()` / `CGRequestScreenCaptureAccess()`) and immediately open the matching System Settings pane so macOS 27.3 users are never stranded on a status line when the OS suppresses standalone override modals (preserving explicit "Open Settings" buttons and headless test safety), added `NSAccessibilityUsageDescription` to `packaging/macos/Info.plist`, switched `paste_clipboard_item` to `window_lifecycle::hide_main_window(cx)` with an 80 ms post-hide delay, and increased post-activation settle (40 ms) and keyDown/keyUp spacing (10 ms). Local-only usage and untrusted extension process boundaries are unchanged.

### 2026-12-09 — Same-App Multi-Window Tiling & Individual Display Grid Positioning (`02ce588..c90b7d9`)

- **Shared Pure-Rust Grid Geometry, Same-App Tiling Engine & Batch Undo (`crates/xcast-core/src/window_layouts.rs`):**
  - **Pixel-Exact Integer Edge-Aligned Grid Engine (`compute_grid_cell_rect`, `compute_grid_cell_spec_rect`, `partition_axis_span`):** Partitions display spans along integer edge boundaries with clamped perimeter `outer` and inter-cell `inner` `WindowGaps` (`MAX_GAP_PX = 64`), guaranteeing zero 1 px rounding seams or overlaps between adjacent cells and `>= 1 px` cell lengths across arbitrary and negative multi-monitor coordinates.
  - **Built-In & Custom Tiling Layouts (`AppTileLayout`, `BUILTIN_ALL`):** Supports 20 built-in layouts — **Auto Grid** (`1×1` through `4×3` for 1–12 windows and `ceil(sqrt(n)) × ceil(n / cols)` beyond), **Halves** (`2×1`, `1×2`), **Quarters** (`2×2`), **Thirds** (`3×1`, `1×3`), **Fourths** (`4×1`), **Fifths** (`5×1`), **Sixths** (`3×2`, `2×3`), **Eighths** (`4×2`, `2×4`), **Ninths** (`3×3`), **Tenths** (`5×2`, `2×5`), **Twelfths** (`4×3`, `3×4`), **Master + Stack** (`1/2` and `2/3`), and display-bounded **Cascade** (`36 px` step, `72%` size ratio) — plus arbitrary **Custom `CxR`** grids from `1×1` to `6×6` (`MAX_CUSTOM_GRID_DIM = 6`).
  - **Individual Grid Cell Spec & Parser (`GridCellSpec`, `GridPositionSlot`, `grid_position_slots_for_layout`, `compute_grid_cell_target`, `parse_grid_position`):** Resolves single-cell or spanned targets from named phrases (`top-left quarter`, `left half`), 1-based slot numbers (`eighths 3`, `tenths 10`), `row,col` pairs (`4x2 2,3`), labeled coordinates (`r2c3`, `row 2 col 3`, `c3r2`), or custom grids (`custom 6x2 5`).
  - **Same-App Multi-Window Planning (`plan_app_window_tiling`, `list_tileable_app_groups`, `TileScope`, `AppMatch`):** Supports `ActiveDisplay` (current display only) and `AllDisplays` (gather across active displays) scopes, excludes XCast's own windows (`is_xcast_self_window`), orders eligible windows deterministically (active window first, then top-to-bottom reading order in `48 px` Y-buckets, X ascending, and window ID tiebreaker), wraps windows cleanly across slots (`idx % slots.len()`, reporting `wrapped_count`) when open windows exceed slot count, repositions non-resizable windows without resizing, and skips fullscreen (`skipped_fullscreen`) and unpositionable (`skipped_unpositionable`) windows with explicit summary counts.
  - **Synchronized Batch Undo (`WindowUndoHistory`, `UndoBatch`, `MAX_UNDO_BATCHES = 10`):** Records multi-window tiling operations atomically in reverse order onto per-window stacks (`MAX_UNDO_PER_WINDOW = 10`, `MAX_UNDO_WINDOWS = 64`) so the active window stays most-recent for single-window restore while `pop_batch()` restores the full tiled batch and prunes matching top-of-stack entries from per-window history.
- **macOS `xcast-desktop` & Cross-Platform `xcast-launcher` Commands, Interactive Pickers & Window Switcher Integration (`crates/xcast-desktop/src/{window_workflows,p1_views,main}.rs`, `crates/xcast-launcher/src/{window_tiling,platform_ops,actions,lib,main}.rs`):**
  - **10 Built-In Commands:** Added `Tile App Windows` (`xcast:tile-app-windows`), 7 direct quick-tile commands (`xcast:tile-app-auto`, `xcast:tile-app-halves`, `xcast:tile-app-quarters`, `xcast:tile-app-thirds`, `xcast:tile-app-sixths`, `xcast:tile-app-eighths`, `xcast:tile-app-tenths`), batch undo (`xcast:win-restore-batch`), and `Position Window on Display` (`xcast:position-window`) across both `xcast-desktop` and `xcast-launcher`.
  - **Inline Root Search Args, Interactive Pickers & `Window Switcher` Integration:** `xcast-desktop` exposes optional inline Root Search arguments (`Layout` / `Grid Slot`) with instant execution for valid queries or pre-filled picker fallback, while `xcast-launcher` resolves inline Root Search commands, custom aliases, and bare slot queries (`tile quarters`, `tile 6x2 all displays`, `eighths 3`, `4x2 2,3`). Both clients render split-pane interactive layout and grid-cell pickers with live slot-assignment / ASCII grid / pixel-bounds previews, live custom `CxR` filtering, inline target app / target window / target display / grid family / `ActiveDisplay` ↔ `AllDisplays` scope switching, Window Gaps configuration, and `Window Switcher` integration (`Position on Grid…`, `Tile All App Windows…`, and batch restore, with `Ctrl+G`/`Ctrl+M`/`Ctrl+U` in `Window Switcher`, `Ctrl+E`/`Ctrl+D`/`Ctrl+O`/`Ctrl+U`/`Ctrl+R` in Tile picker, and `Ctrl+W`/`Ctrl+D`/`Ctrl+G`/`Ctrl+U`/`Ctrl+R` in Position picker in `xcast-launcher`).
- **4-Language Localization (`crates/xcast-desktop/locales/messages.json`):**
  - Audited all `i18n::text(...)`, `self.button(...)`, `enter_subview(...)`, `set_mode(...)`, `set_ok(...)`, `actions.rs`, built-in `xcast:*` tiling/positioning commands, and window status/error keys across `crates/xcast-desktop/src` and `crates/xcast-launcher/src`; added `154` `[zh-CN, zh-TW, ja]` entries (`3,817` total keys in `messages.json`, valid UTF-8 JSON, `0` schema errors, `0` missing literal keys, exact `{...}`/`%s` placeholder parity; `NO_PROXY=127.0.0.1,localhost cargo test --locked -p xcast-desktop --features gpui/runtime_shaders -- i18n`: `3` passed, `0` failed).
- **Explicit Local-First, Platform & Permission Boundaries (`AGENTS.md`):**
  - **100% Local, Account-Free & Zero New Dependencies:** All window enumeration, grid geometry, tiling, positioning, and batch undo operations run entirely locally without an XCast account; `Cargo.toml` and `Cargo.lock` remain untouched across `02ce588..c90b7d9`.
  - **macOS Accessibility Permission Recovery & Spaces Safety:** Uses the native macOS Accessibility window helper (`window_management_request`) with automatic System Settings → Privacy & Security → Accessibility recovery (`handle_window_error`). Both `plan_app_window_tiling` and `compute_grid_cell_target` permit active-display moves only and reject moves to/from inactive desktop Spaces, fullscreen Spaces, or across Spaces on the same physical display (sanitizing stale picker `targetDesktopId` values on refresh and gating batch restore `desktopId` moves on active user displays).
  - **Win32 & Linux X11 / Wayland Platform Boundaries:** `xcast-launcher` supports Win32 (`EnumWindows`/`SetWindowPos` for non-elevated desktop windows) and Linux X11 (`wmctrl`/`xdotool`, clearing maximized state best-effort before applying exact tile bounds), and surfaces explicit Wayland unsupported messaging (`Wayland compositor blocks native window management; X11 or XWayland session required`) under pure Wayland sessions. Physical Windows and Linux GUI acceptance testing remains an external host boundary.
  - **Untrusted Extension Process Boundary Unchanged:** All host `Tile App Windows`, `Position Window on Display`, `Select Windows to Tile`, `Move Tiled Windows to Display`, and `Window Switcher` pickers and actions are strictly gated on `extension_control.is_none()` in `xcast-desktop`; untrusted extension workers keep their existing restricted permission boundary and cannot invoke host-only window picker controls (`xcastMoveTiledDisplay`), `raise`, `allowAppClamping` (`set-clamped`), locked tile state, or bypass Accessibility / Spaces guards.
- **Window Selection, Side-by-Side Raise, Locked Proportions & Real-World macOS AX Hardening (`window_layouts.rs`, `window_management.swift`, `window_workflows.rs`, `p1_views.rs`, `window_lifecycle.rs`, `main.rs`):**
  - **Interactive Multi-Window Selection (`plan_specific_windows_tiling`, `select_tile_windows_view`, `Window Switcher`):** Users can pick any ordered subset of windows (same-app or cross-app) via `Select Windows to Tile…` inside `Tile App Windows` (`↩` toggle, `Move Up`/`Move Down` slot priority, `Select All`/`Select None`, `Show Only <App>` ↔ `Show All Apps`, `Done — Choose Layout`) or via `Toggle Tile Selection` (`✓ Tile` badge) + `Tile Selected Windows (N)…` in `Window Switcher`.
  - **Side-by-Side Raise & Locked Tile Proportions (`PinnedTileState`, `xcast:win-unlock-tiles`):** Tiled windows are surfaced side-by-side via exact-`CGWindowID` `kAXRaiseAction` (`"raise"`), their actual settled bounds are locked in `PinnedTileState`, and a passive `750 ms` background monitor (active only while locked, pausing silently when Accessibility is untrusted or the screen is locked) re-enforces bounds on `> 3 px` drift while skipping fullscreen/inactive-Space windows and pruning closed windows. Individual single-window moves detach that window cleanly; `Window: Restore Tiled Windows` clears the lock first; and `Window: Unlock Tiled Windows` (`xcast:win-unlock-tiles`, also in `Tile App Windows` actions) releases locked proportions at any time.
  - **One-Step Move Tiled Windows & Layout to Another Display (`xcast:move-tiled-next-display`, `xcast:move-tiled-prev-display`, `xcast:move-tiled-to-display`):** Added 3 local, account-free commands across both `xcast-desktop` and `xcast-launcher` (plus inline `Display` args, `move tiled ...` Root Search queries, interactive `Move Tiled Windows to Display` split-pane picker `xcastMoveTiledDisplay`, and `Tile App Windows` secondary actions / `Ctrl+M`). Powered by `crates/xcast-core/src/window_layouts.rs` (`list_active_displays`, `resolve_move_target_display`, `plan_move_tiled_windows_to_display`, `parse_display_move_query`, and `PinnedTileState` `layout`/`source_desktop_id` metadata): when an active locked tile session exists, re-plans the exact `AppTileLayout` + `WindowGaps` onto the target display, runs zero-overlap `reflow_clamped_tile_assignments` if the target display hits app minimum sizes, raises moved windows side-by-side, clears `PinnedTileState` before moving and cleanly transfers the lock to the target display on success (restoring prior lock if all moves fail), and records atomic batch Undo back to Display A; when no tile lock is active, proportionally maps all movable non-fullscreen windows on Display A onto the target display with integer edge-aligned coordinates (`0 px` seams / `0 px²` overlap) while preserving fixed sizes for non-resizable windows and rejecting single-display, same-display, and inactive/fullscreen-Space targets.
  - **macOS AX Identity, Chromium/Electron Clamping & Zero-Overlap Reflow (`window_management.swift`, `reflow_clamped_tile_assignments`):** Matches `CGWindow` (`kCGWindowNumber`) to `AXUIElement` via `_AXUIElementGetWindow` (with deterministic bounds+title+claimed-index fallback), checks `AXIsProcessTrusted()` on `windows`/`active`, temporarily disables `AXEnhancedUserInterface` during move/resize, runs multi-pass size/position retries returning actual settled bounds, reconciles `NSScreen.visibleFrame` against onscreen `layer=24` WindowServer `Menubar` frames when `NSScreen.screensHaveSeparateSpaces == false`, allows active cross-display bounds moves (only when both source and target user Spaces are active on different displays), keeps strict `<= 2 px` rollback by default for SDK calls while enabling `allowAppClamping: true` + `reflow_clamped_tile_assignments` zero-overlap min-size reflow for host tiling/presets, orders out the main launcher window before `cx.hide()` so HUD popups never un-hide it, and adds localized `[zh-CN, zh-TW, ja]` entries (`3,891` total keys in `messages.json`).

### 2026-12-09 — Raycast v2.13–v2.15 & SDK 2.15.1 Alignment, Security Hardening, Local MCP Server, Advanced Calculator/Notes/AI Chat & iOS Keyboard Calculator (`9f3411c..eb6e825`)

- **Security Prerequisites (`crates/xcast-desktop/src/{extension_http,browser_bridge,extension}.rs`, `browser/chrome/{manifest.json,popup.html,popup.js,service-worker.js}`, `browser/native-host.mjs`, `crates/xcast-core/src/enterprise_policy.rs`, `crates/xcast-server/src/{enterprise.rs,store_web/app.js}`):**
  - **Default-Deny Extension HTTP SSRF Guard (`extension_http.rs`):** Blocks private, loopback, link-local, CGNAT, and cloud-metadata IPs as well as forbidden local domains (`localhost`, `.local`, etc.) by default, resolves and pins DNS answers per hop (`resolve_to_addrs`, `no_proxy()`, manual redirect loop with `Policy::none()`, `MAX_REDIRECTS = 5`, `MAX_BODY = 2 MiB`), and strips `Authorization`, `Cookie`, and `Proxy-Authorization` across redirect hops. Private-network access requires explicit host opt-in (`XCAST_EXTENSION_ALLOW_PRIVATE_NETWORK`) and can never be enabled by untrusted extension workers.
  - **Authenticated Browser Bridge Pairing & Per-Extension Consent (`browser_bridge.rs`, `browser/chrome/*`, `browser/native-host.mjs`, `extension.rs`):** Added one-time 6-digit browser pairing (`PAIRING_TTL_SECS = 120` / 2 min TTL, `PAIRING_MAX_ATTEMPTS = 5` lockout, max `32` paired clients) storing per-client tokens only as SHA-256 hashes in `0o600` `browser-paired-clients.json` with constant-time comparison and per-client revocation. Added per-extension browser tab/content consent (`browser-extension-consent.json`, max `256 KiB`) with localized native confirmation dialogs (single-pass placeholder substitution) and revocation controls in Settings.
  - **Dual-Layer Blocked Websites (`enterprise_policy.rs`, `xcast-server/src/{enterprise.rs,store_web/app.js}`, `browser_bridge.rs`, `browser/chrome/service-worker.js`):** Added personal (`browser-blocked-websites.json`) and locked read-only Enterprise Policy `blocked_websites` domain/wildcard rules enforced in both the Chrome extension service worker and the host `browser_bridge.rs`, ensuring blocked sites are never exposed to AI Chat `@tab` or Raycast extensions.
- **Raycast SDK `2.15.1` & Ecosystem Parity (`extensions/bridge/{sdk,ai-models,worker,manifest,tools,ai-config-parser}.mjs`, `scripts/check-raycast-{exports,members}.mjs`, `crates/xcast-desktop/src/{extension,extension_community}.rs`):**
  - Fixed `worker.mjs` tool and `resourceProvider` `preferences` pass-through (`configureRuntime` forwards tool `declaration.preferences` and `request.preferences`) and added `{ macOS, Windows }` platform preference defaults (`resolvePlatformDefault` in `sdk.mjs`).
  - Updated pinned `@raycast/api` baseline to `2.15.1` (`190/190` `AI.Model` parity in `ai-models.mjs`, `79/79` top-level declared exports, `100/100` nested members; `@raycast/utils@2.3.3` `27/27`), adding `"AI tool"` functionality support, `{ items }` mention search wrapper normalization in `tools.mjs`, command-less manifests (declaring `tools`, `resourceProvider`, or `ai` without `commands`), non-fatal `widgets` manifest tolerance, `environment.ownerOrAuthorName` (`owner || author`), `Keyboard.Shortcut.Common` v2.0 `{ macOS, Windows }` pairs + `'windows'` modifier support, and safe non-traversal dotted entry names (`isSafeEntryName` rejecting `..`, leading/trailing `.`, slashes, and control characters, with UTF-8 safe bounds).
  - Added zero-dependency bounded `ai.yaml` / `ai.yml` / `ai.json5` parsing (`ai-config-parser.mjs`, `256 KiB` / depth `32` / `8192` nodes / prototype-pollution safe), bundled `skills/<name>/SKILL.md` discovery (`<= 64 KiB`, strict frontmatter matching directory slug, symlink-rejected, always `auto_inject: false` — only injected on explicit `@skill` mention), sanitized `help.md` / `HELP.md` setup guides (`<= 64 KiB`, symlink-rejected, unsafe link schemes stripped), TOCTOU-fingerprinted approval-gated declarative `ai.mcp` servers (blocking dangerous env keys, failing closed if `ai.yaml` changes during review, never auto-launched), and bounded `AI mention search` host API (`MAX_MENTION_SEARCH_ITEMS = 50`, `MAX_MENTION_SEARCH_BYTES = 1 MiB`, never auto-fetching returned URIs).
- **Local XCast MCP Server & MCP Tool Elicitation (`crates/xcast-core/src/{mcp_server,mcp}.rs`, `crates/xcast-desktop/src/{mcp_server_host,ai_chat_window,settings_window,main}.rs`):**
  - Added a pure-std `127.0.0.1` Streamable HTTP MCP server (`DEFAULT_MCP_SERVER_PORT = 8268`, `/mcp`, **default OFF**) with revocable per-client 256-bit bearer tokens stored only as SHA-256 hashes (max `64` clients, `0o600` config), strict `Host` validation, unconditional rejection of all `Origin` headers (zero CORS), and bounded I/O (`16 KiB` headers, `256 KiB` body, `8` concurrent connections, `5 s` timeout).
  - Defaults strictly to read-only tools (`snippets_search`, `quicklinks_search`, `notes_search`, `notes_read`, `calculator_eval`, `apps_list`) and read-only resources (`xcast://snippets`, `xcast://quicklinks`, `xcast://notes`). Mutating tools (`notes_create`, `quicklinks_create`, `snippets_create`) are **off by default** and require fail-closed host-side native macOS confirmation (`osascript` alert, `60 s` timeout, sanitized text, no remember bypass) on every call. Permanently excludes Keychain secrets, API keys, OAuth tokens, concealed/raw clipboard items, shell execution, and arbitrary filesystem access. Includes one-click setup snippets for Claude Code, Codex, Cursor, and Gemini CLI in `Settings → AI`.
  - Added flat-primitive MCP `elicitation/create` support (`MAX_ELICITATION_FIELDS = 16`, `MAX_ELICITATION_ROUNDS_PER_CALL = 4`) rendered as an inline AI Chat form with untrusted-server framing, automatic sensitive-field warnings (`detect_sensitive_elicitation_field`), and `Accept` / `Decline` / fail-closed `Esc` cancel.
- **Calculator, Colors, Notes, Menu Bar, AI Chat, Dictation, Translator, Settings, Launcher & iOS (`xcast-core`, `xcast-desktop`, `xcast-launcher`, `mobile/ios`):**
  - **Unified CSS Color 4 Engine, Calculator v2.15 & Opt-In BYO Stock Quotes (`crates/xcast-core/src/{colors,calculator_colors,calculator_dimensions,calculator_dates,calculator_grammar,calculator_money,calculator_online}.rs`):** Unified CSS Color 4 parsing, conversion, mixing, and WCAG contrast across `Hex`, `RGB`, `HSL`, `HWB`, `Lab`, `LCH`, `OKLab`, `OKLCH`, `HSV`/`HSB`, `CMYK`, `sRGB`, `CSS`, `SwiftUI`, `NSColor`, `UIColor`, and named colors. Added Raycast `v2.15` power units (`mW`–`GW` × compound durations → `Wh`/`kWh`/`J`), flow rates (`l/min`, `l/s`, `ml/s`, `gal/min`), feet/inches quotes (`5'10"`, `35"`), region-aware day-first (`DD/MM`) vs month-first (`MM/DD`) date parsing, and DST-accurate elapsed countdowns. Added opt-in BYO Stock Quotes (`calculator_online.rs`, **default OFF**, requires Online Calculator enabled + user-supplied SSRF-pinned `https://` endpoint with no redirects, masked API key sent strictly via HTTPS auth header and never logged or placed in URLs, supporting `$AAPL` / `25 $AAPL` / `stock NVDA`).
  - **Notes & Screen-Recording Privacy (`crates/xcast-core/src/notes.rs`, `crates/xcast-desktop/src/{markdown,notes_window}.rs`, `crates/xcast-launcher/src/{main,popout_windows}.rs`):** Added inline `==highlight==` Markdown rendering & toolbar insertion, preview-only collapsible `#` headings (`Expand All` / `Collapse All`), and a persistent macOS `NSWindowSharingNone` (`setSharingType`) **Hide While Screen Recording** toggle.
  - **Search Menu Bar Items Frecency (`crates/xcast-core/src/lib.rs`, `crates/xcast-desktop/src/{p1_views,main}.rs`):** Added SQLite `menu_bar_frecency` table (idempotent migration) with time-decayed scoring per `(bundle_id, menu_path)`, plus per-item `Reset Usage` and per-app `Reset All Menu Usage` actions.
  - **AI Chat Mentions, Screenshots, HEIC, Unread & Quick Look (`crates/xcast-core/src/{ai_history,ai_attach}.rs`, `crates/xcast-desktop/src/{ai_chat_window.rs,native_apple.swift,native_apple.rs}`, `crates/xcast-launcher/src/{ai,main,popout_windows}.rs`):** Added `@tab`, `@contact`, `@calendar`, `@skill` (local and extension-bundled), and extension `AI mention search` mentions; recent local screenshots attach drawer; native macOS HEIC/HEICS → PNG transcoding (`transcode-image`); persisted `unread` chat markers & badges; and Quick Look preview for local image attachments.
  - **Dictation, Clipboard, Snippet Importers, Fallback CRUD, Region, Translator, Settings & Reliability (`crates/xcast-core/src/{dictation,snippet_json,translator,lib}.rs`, `crates/xcast-desktop/src/{native_apple.swift,window_management.swift,text_expansion.rs,translator_ui.rs,settings_window.rs,main.rs}`, `crates/xcast-launcher/src/{actions,main}.rs`):** Added standalone **`Dictate to AI`** (`xcast:dictate-to-ai`) with `Always Start New Chat`, custom vocabulary (`<= 50` terms, `<= 20` chars each) forwarded to Apple Speech `contextualStrings` & AI cleanup, and bare `Esc` cancel; async off-thread Clipboard file-existence checks surfacing `File Missing` / `Unavailable` badges (with persistent check channel in `xcast-launcher`); local-first Alfred (`.json`/folder) and macOS Text Replacements (`.plist`, pure-Rust XML plist parser) snippet importers with symlink rejection; inline Root Search Fallback Command CRUD (add/reorder/toggle/remove); **`General → Region`** (`general-settings.json`, `0o600`, ISO 3166-1 alpha-2) for calculator date order/units/currency hints; generalized Translator auto-flip (preserving `zh-en` and explicit `zh-CN ↔ zh-TW`); **Suggested Shortcuts** chips and confirmed extension-level enable/disable toggle preserving aliases/hotkeys; `AXUIElementSetMessagingTimeout` in `native_apple.swift` and `window_management.swift`; passive TCC permission recheck (`AXIsProcessTrusted()` + `CGPreflightListenEventAccess()`) in `text_expansion.rs`; and full `xcast-launcher` feature parity (masked stock API key input, `Esc` priority, symlink rejection).
  - **iOS Companion & Keyboard (`mobile/ios/Sources/XCastMobileCore/{XCastMobileMarkdown,XCastKeyboardEngine}.swift`, `mobile/ios/Sources/XCastMobileUI/{HomeView,XCastKeyboardViewController}.swift`, `mobile/ios/Tests/XCastMobileCoreTests/XCastMobileCoreTests.swift`):** Added Notes `==highlight==` rendering & insertion and a pure-Swift offline **Keyboard Calculator** (basic + scientific keypad, live preview, one-tap insert) that works with `hasFullAccess == false` and automatically locks out, hides, and wipes calculator state (`resetForSecureField()`) whenever `isSecureTextEntry == true`.
- **4-Language Localization (`crates/xcast-desktop/locales/messages.json`):**
  - Audited all `i18n::text(...)`, `self.button(...)`, `set_ok(...)`, `enter_subview(...)`, `BROWSER_CONSENT_*`, `actions.rs`, `ExtensionGroup`, and built-in `xcast:*` command keys across `xcast-desktop` and `xcast-launcher`; added `426` `[zh-CN, zh-TW, ja]` entries (`3,663` total keys in `messages.json`, valid JSON, `0` missing literals, verified `{...}`/`%s` placeholder parity; `NO_PROXY=127.0.0.1,localhost cargo test --locked -p xcast-desktop --features gpui/runtime_shaders -- i18n`: `3` passed, `0` failed).
- **Explicit Security, Account-Free & Scope Boundaries Retained (`AGENTS.md`):**
  - **Local-First & Account-Free:** Every local utility, calculator/color/BYO-stock workflow, notes/clipboard/snippet/dictation feature, local/BYOK/CLI AI Chat, local MCP server, browser bridge, and iOS keyboard calculator operates 100% locally without an XCast account.
  - **Untrusted Process Permission Boundaries:** Raycast extension workers run in a restricted Node.js process (not a full OS sandbox) with `--ignore-scripts` npm installation, default-deny SSRF + per-hop DNS pinning + redirect auth-header stripping, per-extension browser consent + dual-layer blocked-website filtering, `auto_inject: false` for bundled skills, and TOCTOU-pinned explicit approval (never auto-start) for declarative `ai.mcp` servers. Script commands remain explicit user-confirmed local executions. External MCP clients connecting to XCast's local MCP server are untrusted (server default OFF, `127.0.0.1`-only, `Host` checked, all `Origin` headers rejected, read-only default allowlist, per-call fail-closed native host confirmation for opt-in mutations, hard exclusion of Keychain/API keys/OAuth/clipboard/shell/arbitrary filesystem).
  - **Dependency & Build Integrity:** `Cargo.toml`, `Cargo.lock`, and `mobile/ios/Package.swift` remain untouched across `9f3411c..eb6e825`.
  - **Intentionally Skipped / Deferred Raycast Items:** Cloud dictation 2,000-word paywall cap, Work-Email Pro/Teams upgrade funnel, silent org-pushed extension auto-install, spoofing Raycast OAuth client identities/redirects, Browser AI local file uploads, autonomous Browser Use / WebMCP page actuation, unsandboxed `swift:` / `rust:` native extension modules, GPUI `0.2.2`-constrained inline reply comments and OS drag-out, and executing `manifest.widgets` runtime surfaces (manifest key is tolerated non-fatally without rendering widgets).

### 2026-12-06 — Instant Active-Window Selection Bidirectional Chinese ↔ English Translator & Formatted Result Page (`translator`, `native_apple`, `xcast-desktop`, `xcast-launcher`)

- **Zero-Re-Entry Active-Window Selection Capture (`crates/xcast-desktop/src/{native_apple.swift,native_apple.rs,extension.rs,main.rs}`):**
  - Added the `selected-text` native Apple helper subcommand reading selected text directly from the user's active window without asking for manual re-entry: checks passive `AXSelectedTextAttribute`, `AXSelectedTextRangeAttribute` (`kAXStringForRangeParameterizedAttribute` / bounded UTF-16 `kAXValueAttribute` slice), enforces an explicit `AXSecureTextField` fail-closed block so password fields are never captured, and performs an atomic `NSPasteboard` snapshot-and-restore transient `⌘C` fallback (tagging restored items with `org.nspasteboard.RestoredType` / `org.nspasteboard.TransientType`) for Electron/Chromium webviews that omit passive AX text.
  - Invoking `Translator` (`xcast:translate`) immediately captures the active window's selection (`open_translator_with_selection` / `translate_captured_selection`) and routes straight to translation or the explicit direction prompt; `HandleWindowActivation` clears stale cached selections whenever XCast loses focus. When macOS Accessibility permission is not yet granted (`!cap.trusted`), `xcast-native-apple` requests trust registration via `AXIsProcessTrustedWithOptions` (`promptIfUntrusted: true`) and XCast automatically opens **System Settings → Privacy & Security → Accessibility** (`system_settings::open_accessibility_privacy_settings`) without stealing focus back while showing a dedicated `Accessibility Permission Required` guidance state with a primary `Open Accessibility Settings` action (also available on `No Selection`).
- **Dedicated Formatted Markdown Result Page & Bidirectional Chinese ↔ English (`crates/xcast-core/src/translator.rs`, `crates/xcast-desktop/src/{p1_views,main}.rs`, `crates/xcast-launcher/src/main.rs`):**
  - Added `format_markdown_preserving_linebreaks`, `format_blockquote_markdown`, and streaming `translate_with_settings_streaming` preserving paragraphs, headings, bullet/numbered lists, blockquotes, and fenced code blocks while formatting outputs cleanly on a dedicated `"kind": "detail"` `Translation Result` page (`translator_result_view`) with metadata sidebar (`Direction`, `Status` tag, `Provider`, `Source` / `Translation` char counts), original blockquote section, and quick actions (`Copy Translation`, `Paste to Active App`, opposite language switch, `Retranslate`, `Refresh Selected Text`, `Translation History`, `Open Manual Translator`), alongside matching formatted result rendering in `xcast-launcher`.
  - Retained 100% offline/account-free `Chinese ↔ English (Auto)` (`zh-en`) detection (`detect_zh_en` / `resolve_translation_pair`): pure Chinese → English (`zh-CN`/`zh-TW` → `en`), pure English → Simplified or Traditional Chinese matching the active locale, and mixed Chinese+English (or unrecognized text) displays the selected text on the result page and prompts the user via `Translate to English` / `Translate to Chinese` without auto-guessing or sending any network request until chosen. Localized all added strings (`zh-CN`, `zh-TW`, `ja`) in `crates/xcast-desktop/locales/messages.json`.
- **Dedicated Bidirectional Reply Composer Page (`crates/xcast-desktop/src/{p1_views,main}.rs`, `crates/xcast-launcher/src/main.rs`):**
  - Added a `Translation` | `Reply` two-tab header switcher on Translator (`is_host_translator_tab_view`, strictly host-gated on `extension_control.is_none()` so untrusted extension processes cannot spoof host tabs or reply clipboard/paste actions) alongside an independent `TranslatorReplyState` (`HostForm::TranslatorReply`) and matching `Reply` tab in `xcast-launcher`.
  - Users can switch freely between `Translation` and `Reply` without losing either page's draft or output, type Chinese (auto-translated to English) or English (auto-translated to Chinese) — or pick a direction explicitly when mixed/unrecognized — inspect the formatted Markdown reply card rendered below the input (`render_translator_reply_card`), and copy (`Copy Translation` / `⌘↵`), paste (`Paste to Active App`), or switch opposite direction with one click.
- **Unified macOS Permission Recovery & Settings Permissions Dashboard (`crates/xcast-desktop/src/{system_settings,native_apple.swift,native_apple,p1_views,main,settings_window}.rs`):**
  - Added `PrivacyPermission` (`Accessibility`, `InputMonitoring`, `FullDiskAccess`, `Contacts`, `Calendars`, `Reminders`, `Microphone`, `SpeechRecognition`, `ScreenRecording`), typed `PermissionDeniedError` propagation in `native_apple::invoke`, and `handle_permission_error` / `handle_window_error` auto-opening the matching System Settings Privacy & Security pane across Window Management, Menu Items, Contacts, Calendar, Reminders, Dictation, Text Expansion, and Safari Bookmarks (plus explicit `Open Full Disk Access Settings` / `Open Accessibility Settings` actions).
  - Added read-only `permissions-status` in `native_apple.swift` (no interactive TCC popups) and the **macOS Permissions** card in `Settings → Advanced` displaying live grant states and per-permission **Open Settings** buttons.
- **Structure-Aware Segmented Long-Text Translation (`crates/xcast-core/src/translator.rs`, `crates/xcast-desktop/src/{p1_views,translator_ui,main}.rs`, `crates/xcast-launcher/src/main.rs`):**
  - Added `plan_translation_segments` (`TRANSLATE_SEGMENT_MAX_BYTES = 2400`, `TRANSLATE_SEGMENT_MAX_CHARS = 1000`, `MAX_TRANSLATE_TOTAL_BYTES = 128 KiB`, `MAX_TRANSLATE_OUTPUT_BYTES = 256 KiB`), `split_translation_segments`, `validate_translation_request`, and `translate_with_options_streaming_with_progress`: long English and CJK inputs split along paragraph boundaries (preserving Markdown fenced code blocks across blank lines), line boundaries, quote/bracket-aware sentence endings, whitespace, or UTF-8 char boundaries without hitting provider output token limits, rejoin with paragraph (`\n\n`) vs intra-paragraph (`\n`) separators, show live segment progress (`Segment i/N…`, `Segments` metadata/counts) and preserve already-translated partial segments (copyable) if a later segment fails across both `xcast-desktop` and `xcast-launcher` (with live cancellation in both clients), and truncate oversized `TranslationHistory` entries safely at UTF-8 boundaries.
- **Persistent Local Code-Signing Identity (`scripts/bundle-macos.sh`, `scripts/setup-local-codesign.sh`, `docs/macos-release.md`):**
  - Updated non-`--production` builds in `scripts/bundle-macos.sh` to auto-select a unique valid local `"XCast Local Dev"` (or `XCAST_LOCAL_CODESIGN_IDENTITY`) code-signing identity from `/usr/bin/security find-identity -v -p codesigning` when `XCAST_CODESIGN_IDENTITY` is unset, while failing fast on missing/ambiguous explicit identities, falling back cleanly to ad-hoc (`-`) when absent, and keeping `--production` strictly locked to `Developer ID Application: *` + Apple notarization.
  - Added `scripts/setup-local-codesign.sh` (`--name`, `--check`, `--help`) using `/usr/bin/openssl` (macOS LibreSSL) and `/usr/bin/security` to provision and trust a local-only self-signed certificate in the user's login keychain so local rebuilds preserve macOS TCC permissions. This is local-only (not Gatekeeper/notarized distribution) and does not alter the untrusted extension permission boundary.
- **Translator & Reply Workflow Polish (`crates/xcast-core/src/translator.rs`, `crates/xcast-desktop/src/{p1_views,main}.rs`, `crates/xcast-launcher/src/main.rs`):**
  - Added keyboard tab switching (`⌘1` / `⌘2` in `xcast-desktop`, `⌘1`/`⌘2` or `Ctrl+1`/`Ctrl+2` in `xcast-launcher`) with subtle tab shortcut badges and unified the `Translation | Reply` header bar on `HostForm::Translator` (Manual Translator) strictly host-gated (`extension_control.is_none()`).
  - Added `ReplyTone` (`Natural`, `Formal`, `Concise`) presets and an optional **With Context** / **No Context** toggle in Reply mode (`TranslationOptions`, bounded `<reference_message>` context capped at 4 KiB with closing-tag escaping and explicit anti-injection instructions so incoming text is used strictly for names, pronouns, and terminology); `xcast-launcher` retains its explicit manual input boundary on Windows and Linux without hooking global OS text selections.
- **Root Search macOS Privacy & Security Discoverability (`crates/xcast-desktop/src/system_settings.rs`, `crates/xcast-desktop/locales/messages.json`):**
  - Added 4 dedicated Privacy & Security Root Search panes (`Privacy: Accessibility Permissions`, `Privacy: Full Disk Access`, `Privacy: Screen Recording`, `Privacy: Input Monitoring`) reusing `PrivacyPermission::*.url()` (bringing `system_settings::CATALOG` to 32 validated panes with semantic SVG icons and `zh-CN`/`zh-TW`/`ja` localizations) so permission-gated workflows are directly searchable without landing on the general Accessibility display pane.
- **Translator UI Module Extraction (`crates/xcast-desktop/src/translator_ui.rs`, `crates/xcast-desktop/src/main.rs`):**
  - Extracted the cohesive Translator & Reply UI/controller implementation (`TranslatorReplyState`, `render_translator_header_tabs`, `render_translator_reply_card`, selection capture / streaming orchestration, `switch_translator_tab`, and unit tests) from `crates/xcast-desktop/src/main.rs` into `crates/xcast-desktop/src/translator_ui.rs` with zero behavioral changes.

### 2026-12-05 — Visual UX Polish, Multi-Profile Bookmarks & Standalone Bundle Hardening (`main.rs`, `system_settings.rs`, `browser_data.rs`, `extension_community.rs`, `window_lifecycle.rs`)

- **Host-Gated Color Swatches & Semantic Root Search Icons (`crates/xcast-desktop/src/{main,system_settings}.rs`):**
  - Rendered crisp `20×20` (`5 px` radius) live color swatches on `Organize Colors` list rows (when no `icon_path` is set) and a `56 px` color preview banner card displaying the `colorName` & `hex` badge above the split detail pane; both are strictly gated on `extension_control.is_none()` so untrusted extension processes cannot inject host-only `swatchRgba` fields.
  - Replaced the blanket `terminal-16` Root Search command icon with `builtin_command_icon_symbol` and `system_settings::icon_for`, mapping all built-in commands and all 28 macOS System Settings panes (`xcast:settings-*`) to verified bundled SVG assets in `extensions/bridge/icons/` (enforced by unit tests across every registered built-in command ID).
- **Multi-Profile Browser Bookmarks, Standalone Community Extension Tooling & Clean Quit (`crates/xcast-desktop/src/{browser_data,extension_community,window_lifecycle}.rs`):**
  - Expanded local Chromium (`Chrome`, `Arc`, `Brave`, `Edge`, `Vivaldi`) bookmark scanning beyond `Default` to sorted `Profile *` / `Guest Profile` directories (capped at 32) with profile labels and `(browser_base, url)` deduplication, and expanded Firefox scanning across all `places.sqlite` profiles with URL deduplication (100% local, account-free).
  - Hardened Node/`npm`/`npx`/`esbuild` discovery in `extension_community.rs` for standalone `/Applications/XCast.app` launches (minimal launchd `PATH`) by searching bundled `XCast.app/Contents/MacOS/node` plus common macOS toolchain locations and prepending discovered bin directories to `PATH` while strictly enforcing `--ignore-scripts` and `npm_config_ignore_scripts=true` for untrusted extension packages.
  - Updated `cx.on_app_quit` in `window_lifecycle.rs` to clear `schedule_tray` and cancel any active `dictation_stream` child process immediately on quit.

### 2026-12-05 — macOS Application & Extension Uninstall Alignment (`app_uninstall`, `xcast:uninstall-applications`, `SettingsWindow`)

- **macOS Application Uninstaller (`crates/xcast-desktop/src/app_uninstall.rs`, `p1_views.rs`, `main.rs`):**
  - Added the built-in **`Uninstall Applications`** command (`xcast:uninstall-applications`) and the Root Search per-app **`Uninstall Application`** action (`⌃X`, destructive style) aligned with Raycast's Application Uninstaller UX.
  - Scans uninstallable `.app` bundles strictly within `/Applications` and `$HOME/Applications` (canonical parent + non-symlink checks; no symlink traversal out of allowed roots). Protected macOS system locations (`/System/*`, `/Library/Apple/*`), protected `com.apple.*` / System / `dev.xcast.*` bundle IDs, and `XCast.app` itself are rejected fail-closed and omit the Root Search uninstall action.
  - Auto-discovers user-scoped related files across 15 `~/Library/*` categories (`Application Support`, `Caches`, `Preferences`, `Preferences/ByHost`, `Saved Application State`, `Logs`, `Containers`, `Group Containers`, `HTTP Storage`, `WebKit Data`, `Application Scripts`, `Cookies`, `Launch Agents`, `Autosave Information`, `Application Support/CrashReporter`), using `CFBundleIdentifier`, `CFBundleName`/`CFBundleDisplayName`/`CFBundleExecutable`, embedded sub-bundle IDs (`Contents/PlugIns`, `LoginItems`, `XPCServices`, `QuickLook`, `Spotlight`), strict helper-suffix matching (avoiding false positives on sibling apps), bounded 2-level vendor/product lookup (`~/Library/Application Support/<Vendor>/<Product>` and `~/Library/Caches/<Vendor>/<Product>`), and bounded size measurement. Displays a toggleable review checklist (`Included` / `Excluded`, `Select All Items`, `App Bundle Only`, `Show App in Finder`, and reclaimable byte totals).
  - Removal defaults to **Move to Trash** (`NSFileManager.trashItemAtURL` via `extension::trash_item`) so items remain recoverable, and also offers **`Delete Permanently (Bypass Trash)`** / **`Delete Selected Permanently`** with a critical confirmation dialog (`permanently_delete_path`, symlink-safe direct removal with path re-validation). Before removing an app bundle, XCast attempts a graceful `Quit` if running (waiting briefly and aborting if still running) and unloads user `LaunchAgents` (`launchctl bootout gui/<uid>`) best-effort. Note: deleting or trashing `.app` bundles owned by root/other users under `/Applications` requires macOS Finder/admin privileges and fails cleanly otherwise.
- **Settings → Extensions Inline Uninstall (`crates/xcast-desktop/src/settings_window.rs`, `extension_store.rs`):**
  - Added a two-step **`Uninstall Extension…`** → **`Confirm Uninstall & Delete Data`** action in the Extensions inspector (`extension_store::remove_with_data`) that removes installed store extensions or unregisters local extensions **and deletes their saved extension runtime storage** (`~/Library/Application Support/XCast/extensions/<sha256>`), refreshing both Launcher and Settings without requiring the Extension Store view. Local extension source directories outside the managed store remain untouched on disk, and the Extension Store's **`Remove`** action (`extension_store::remove`) continues to preserve saved storage for compatibility.

### 2026-12-05 — Raycast UX & Settings Alignment (`SettingsWindow`, `LauncherPreference.disabled`, Clipboard Toolbar, Stitch Design System)

- **Inline Settings Parity (`crates/xcast-desktop/src/{settings_window,main,launcher_hotkey}.rs`):**
  - **AI Tab:** Replaced Settings-to-Launcher bounces with full inline AI provider configuration: protocol selector (`OpenAI`, `Anthropic`, `Claude CLI`, `Codex CLI`), starter preset pills, profile Name / Base URL / Model inputs, masked API key handling (retaining existing keys unless explicitly cleared), Default Reasoning Effort selector, non-blocking background `Test & Fetch Models` with clickable discovered model chips, Saved Provider Profiles (`Use` / `Edit` / `Delete`), and background CLI AI Provider detection (`claude`, `codex`) with one-click activation inside Settings.
  - **Extensions Tab (`disabled` Command Preference):** Added persistent `disabled: bool` (`launcher_preferences.disabled` with idempotent SQLite migration) across `xcast-core`, `xcast-desktop`, `xcast-launcher`, backups, and `.rayconfig` bundles. Added an **Enabled** toggle (`xcast:settings` protected as always enabled) and dimmed `Disabled` table badges in Extensions Settings, hiding disabled entries from Root Search across both `xcast-desktop` and `xcast-launcher` and suspending their global hotkeys without discarding saved shortcuts.
  - **Advanced & Cloud Sync Tabs:** Added inline **Clipboard Retention** presets (`1d / 100`, `7d / 250`, `30d / 500`, `90d / 1000`), inline **Window Gaps** (`Outer Gap` / `Inner Gap` 0–24 px presets), inline **File Search** indexed directory chips with native folder picker (`Add Folder…`, remove, `Reset to Home`), and native file pickers for portable JSON `.rayconfig` export/import directly inside `SettingsWindow`.
  - **Clipboard History Toolbar (`crates/xcast-desktop/src/main.rs`):** Streamlined `clipboard_toolbar` to a single Raycast/Stitch strip (6 filter pills + `Exclusions…`, `Pause/Capture ⌘E`, `{days}d / {count} ⌘R`, and conditional queue button), keeping all item actions in the `⌘K` Action Panel and preserving all `clipboard-action:*` Accessibility nodes in `accessibility.rs`.
- **Intentional & External Security Boundaries Retained:**
  - Encrypted/binary Raycast `.rayconfig` archives remain explicitly rejected (no proprietary Raycast decryption key material; portable JSON `.rayconfig` and unencrypted Raycast Snippets/Quicklinks JSON remain supported account-free).
  - Windows/Linux `xcast-launcher` keeps Extension Store browsing read-only without executing macOS Node extensions locally; local features stay 100% usable without an account; extension workers, scripts, and MCP servers remain untrusted processes.

### 2026-12-05 — Raycast-Style Tabbed Settings Window (`SettingsWindow`)

- **Dedicated 7-Tab Preferences Window (`crates/xcast-desktop/src/settings_window.rs`, `crates/xcast-desktop/src/main.rs`):**
  - Added a standalone `920 × 640` Raycast-style Settings window opened by `⌘,`, the `XCast Settings` command, and the launcher footer Settings button, with a top icon-tabbed toolbar (`General`, `Extensions`, `AI`, `Cloud Sync`, `Account`, `Advanced`, `About`), `⌘1`–`⌘7` tab switching, `⌘W` window-scoped close, live state sync, and immediate-apply controls (`Launch at Login`, `Show XCast in Dock`, interactive hotkey recorder, `Appearance`, preset theme swatches, `Window Size`, `Pop to Root Search`, `Language`, split-pane Extensions table + inspector for inline Alias & per-command Hotkey recording, Fallback toggles, local AI profile switching & `AI Usage Menu Bar`, Cloud URL/public key & 13 `SyncCategory` toggles, offline-safe Account status & sign-out, Clipboard/Text Expansion/Online Calculator toggles, and `About` + updates check).
  - Preserved `Launcher::open_inline_settings` for headless accessibility scripts (`accessibility.rs` `settings` node) so existing GUI acceptance suites remain compatible without network probes.

### 2026-12-05 — macOS Background / Accessory Mode

- **Dock-Free & Menu-Bar-Free Background Operation (`packaging/macos/Info.plist`, `crates/xcast-desktop/src/{main,window_lifecycle}.rs`):**
  - Added `LSUIElement = true` in `Info.plist` and synchronous `NSApplicationActivationPolicyAccessory` startup application in `xcast-desktop` (overriding GPUI's `did_finish_launching` regular-policy default) so XCast runs in the background without appearing in the macOS Dock or persistent menu bar by default (open via global shortcut or launching the app, quit via `⌘Q`; `AI Usage Menu Bar` remains opt-in).
  - Added persistent `showInDock` (default `false`) in `window-settings.json`, a **Show XCast in Dock** checkbox in **General Settings**, a Root Search / Settings command (`xcast:dock-visibility`), `[zh-CN, zh-TW, ja]` localization keys, and `window-settings.json` Dock opt-in in `scripts/acceptance/system-window.py`.

### 2026-12-05 — Milestone 7: Full Localization Audit, Cross-Stack Verification, Live macOS GUI Sweep & Standalone Release `XCast.app` Rebuild

- **Localization Audit (`crates/xcast-desktop/locales/messages.json`):**
  - Audited all `i18n::text(...)` calls across `crates/xcast-desktop/src` and `crates/xcast-launcher/src` plus all launcher footer `self.button(...)` labels; added the remaining 23 `[zh-CN, zh-TW, ja]` translations (`2,657` total catalog keys, `0` missing keys or button labels, validated JSON & placeholder parity).
- **`PopToRootPolicy` Default & Quick Look Activation Fix (`crates/xcast-desktop/src/{file_actions,main}.rs`):**
  - Live GUI testing (`file-actions-window.py`) surfaced a Milestone 1 regression where `PopToRootPolicy::Immediate` reset `Mode::FileSearch` back to `Mode::Search` whenever external `qlmanage` or Finder windows temporarily took focus. Aligned the default `PopToRootPolicy` to Raycast's `After5Minutes` (`after_5m`) and added `Preview::is_active` gating in `handle_window_activation` so active Quick Look previews never trigger premature pop-to-root or lose async monitor errors.
- **Cross-Stack Automated Verification (Rust, Node.js, Swift, iOS Simulator):**
  - Rust `--no-default-features`: `cargo test --locked -p xcast-core --no-default-features` (`302` unit + `9` reference integration + `4` child-process runs, `0` failed), strict Clippy `--no-default-features --all-targets -- -D warnings` (`0` warnings), and `cargo test --locked -p xcast-launcher --no-default-features` (`46` passed, `0` failed).
  - Full Rust workspace (`--features gpui/runtime_shaders`): `NO_PROXY=127.0.0.1,localhost cargo test --locked --workspace --features gpui/runtime_shaders` (`xcast-core` `366`+`9`+`4`, `xcast-desktop` `413`, `xcast-launcher` `46` lib + `87` bin, `xcast-server` `44`; `0` failed) and strict workspace Clippy `--all-targets -- -D warnings` (`0` warnings).
  - Node.js suites: `browser/chrome`, `browser/native-host`, `scripts/` (`14` passed, `0` failed), `extensions/bridge` (`254` passed, `0` failed), and `extensions/runtime` (`13` passed, `0` failed).
  - Swift & iOS Simulator: `swift test --package-path mobile/ios` (`13` passed, `0` failed in `XCastMobileCoreTests`) and Milestone 6 `xcodebuild test` (`iPhone 17` Simulator: `XCastMobileAppTests` `6` passed, `XCastMobileAppUITests` `2` passed; all 10 app/extension targets built cleanly).
- **Standalone Release `XCast.app`, Live GUI Sweep & Performance Budget (`scripts/bundle-macos.sh --release --standalone --runtime-shaders`):**
  - Strict `codesign --verify --deep --strict` passed on `target/release/bundle/XCast.app` (`target/release/xcast-launcher` and `target/release/xcast-server` also rebuilt in release mode); SHA-256 digests (`shasum -a 256`):
    - `1d6a69f923ae5f98577fe8c3891a3f917c2c394b58723f53ad00b701ec40882f  target/release/bundle/XCast.app/Contents/MacOS/xcast-desktop`
    - `699c58537b8b7f58c7fbecd243e35e105e0bac5927161eb61abe720597ae6fd5  target/release/xcast-launcher`
    - `b00c18bffdb5bd1f8e228445f710d819b38e4c9d560b3742fc27df064057fc82  target/release/xcast-server`
  - Acceptance harnesses against the rebuilt release bundle: `standalone-bundle.py` PASS, `action-panel-window.py --static` PASS, `saas-ui-window.py --static` PASS, `app-actions-window.py` PASS, `file-actions-window.py` PASS (`10/10` on clean re-run after clearing a transient Spotlight indexing wait), and `accessibility-window.py` PASS (`12/12`).
  - Performance budget (`local-performance.py --gui --check-budget --binary target/release/bundle/XCast.app/Contents/MacOS/xcast-desktop --build-profile release`, `budget_passed: true` over 20 samples / 40 searches / 60 warm activations on macOS 27.2.1 arm64 Apple M2 Max): cold startup p95 `426.55 ms` (budget `1500.0 ms`), warm activation p95 `39.72 ms` (budget `250.0 ms`), AX search p95 `179.18 ms` (budget `250.0 ms`), peak RSS `184,544 KiB` (`180.22 MiB`, p95 `182,560 KiB`, budget `512.0 MiB`).
- **Integrity Guards & Open External/Platform Boundaries:**
  - All local features remain usable without a cloud account; extension/script/MCP processes remain strictly sandboxed/untrusted; `Cargo.toml` and `Cargo.lock` remain unchanged (`8a45979`); and release tag `0.1.0` remains withheld (`git tag -l` = `0.0.1`).
  - Remaining platform/external boundaries on this host: native Windows (`tasklist`/`taskkill`/`WM_APPCOMMAND`) and Linux (`X11`/`Wayland`/`playerctl`) GUI acceptance requires physical OS hosts; macOS Developer ID signing & Apple notarization (`--production`) require external Apple credentials; live external multi-tenant OAuth/SSO providers and hardware CoreAudio/Bluetooth device prompts remain external boundaries.

### 2026-12-04 — Milestone 6: iOS Companion App Parity (Offline Calculator, Interactive Notes Checklists & Markdown Preview, AI Command Presets & Share Extension Sheet)

- **Native Swift Offline Calculator (`mobile/ios/Sources/XCastMobileCore/XCastMobileCalculator.swift`, `mobile/ios/Sources/XCastMobileUI/HomeView.swift`):**
  - Added pure-Swift account-free `XCastMobileCalculator` (`Sendable`, no `NSExpression`, `maxDepth = 64`, `Double.isFinite` checks) supporting safe math (`+`, `-`, `*`, `/`, `%`, right-associative `^`, `sqrt`/`abs`/`sin`/`cos`/`tan`/`log`/`ln`/`round`/`floor`/`ceil`, `pi`/`e`, `<pct>% of <num>`, `<num> (+/-) <pct>%`), CSS color conversions (`#RGB`/`#RRGGBB`/`#RRGGBBAA`/`rgb()`/`rgba()`/`hsl()`/`hsla()`), unit conversions (length, mass, temperature, data, time), and natural-language date anchors/properties (`start`/`end of [next/last] month|quarter|year`, `days until <date>`, `day of year`, `quarter`, `week number`, `unix timestamp`).
  - Bare search terms and numbers without operators or `=` (`Standup`, `Docs`, `1Password`, `2026`) return `nil` so normal mobile search stays unaffected; matching queries render an inline Calculator card with one-tap clipboard copy (`UIPasteboard`).
- **Interactive Notes Checklists, Markdown Preview, Editor & E2EE Sync Fix (`mobile/ios/Sources/XCastMobileCore/{XCastMobileMarkdown,XCastMobileModels,XCastSyncClient}.swift`, `mobile/ios/Sources/XCastMobileUI/HomeView.swift`, `mobile/ios/AppTargets/XCastMobileApp/XCastMobileApp.swift`):**
  - Added `XCastMobileMarkdown` (`parseChecklist`, `toggleChecklistItem`, `stats`, `previewSummary`), `XCastMobileStore::{createNote,updateNoteBody,toggleNoteChecklist}`, `MobileNoteDetailView` (`Preview` / `Edit` segmented toggle, tappable `- [ ]` / `* [x]` checklist controls, rendered Markdown, word/char/checklist metrics), and `MobileNewNoteSheet`.
  - Fixed an E2EE sync bug in `XCastSyncClient::syncNow()` where stale server echoes/tombstones previously overwrote newer dirty local edits before the upload loop (`localEntry != nil && localHash != prevHash` now keeps the local edit dirty and advances `syncedRevisions` so toggled notes upload cleanly).
- **AI Command Presets & Share Extension Sheet (`mobile/ios/Sources/XCastMobileCore/XCastMobileModels.swift`, `mobile/ios/Sources/XCastMobileUI/{HomeView,XCastSystemSurfaces}.swift`, `mobile/ios/AppTargets/XCastShareExtension/ShareViewController.swift`):**
  - Added 6 built-in `MobileAICommandSummary.builtInPresets` (`{selection}` template substitution), custom command CRUD on `XCastMobileHomeViewModel`, `ai_rewrite` Handoff prefill (`pendingAIPrompt`), and the `AI Command Presets` section in `MobileAIToolsView` requiring explicit user review before sending BYOK requests.
  - Replaced auto-dismissing Share Extension ingestion with `XCastShareExtensionView` (`Save as Quicklink`, `Save as Note`, or `Prepare AI Command` saved offline via `ingestShareToAICommand` with `.complete` file protection, `0o600` POSIX permissions, secret redaction, and no network call from the extension).
- **Integrity Guards & Verification (`mobile/ios/Tests/XCastMobileCoreTests/XCastMobileCoreTests.swift`, `mobile/ios/AppTargets/XCastMobileAppTests/XCastMobileAppTests.swift`):**
  - Verified after all edits: `swift test --package-path mobile/ios` (`13` tests passed, `0` failures in `XCastMobileCoreTests`), and `xcodebuild test -project mobile/ios/XCastMobile.xcodeproj -scheme XCastMobile -destination 'platform=iOS Simulator,name=iPhone 17' -only-testing:XCastMobileAppTests -only-testing:XCastMobileAppUITests CODE_SIGNING_ALLOWED=NO` (`** TEST SUCCEEDED **`: `6` passed in `XCastMobileAppTests`, `2` passed in `XCastMobileAppUITests`; all 10 app/extension targets compiled). `Cargo.toml` and `Cargo.lock` remain unchanged (`8a45979`), and tag `0.1.0` remains withheld (`git tag -l` = `0.0.1`).

### 2026-12-04 — Milestone 5: Calculator History Pinning, Offline Color & Extended Date Calculations & Portable `.rayconfig` Import/Export

- **Calculator History Pinning, Equation Copy & Unpinned Clear (`crates/xcast-core/src/{calculator_history,lib}.rs`, `crates/xcast-desktop/src/main.rs`, `crates/xcast-launcher/src/{actions,main}.rs`):**
  - Added `pinned INTEGER NOT NULL DEFAULT 0` (with idempotent `PRAGMA table_info` schema migration for existing SQLite databases), `CalculationRecord`, `Store::calculator_history_records`, `Store::pin_calculation`, and `Store::delete_unpinned_calculations`.
  - Updated `Store::record_calculation` to keep pinned calculations exempt from the 100-item unpinned eviction cap (`WHERE pinned = 0`).
  - Added `Copy Question & Answer` / `Copy Equation` (`question = answer`), `Pin Calculation` / `Unpin Calculation` (`"★ "` title prefix), and `Delete Unpinned Calculations` across both `xcast-desktop` and `xcast-launcher` (`Ctrl+Alt+C`, `Ctrl+.`, footer buttons, and action panels).
- **Offline Color Conversions & Extended Date Anchors (`crates/xcast-core/src/{calculator_colors,calculator_dates,search,lib}.rs`):**
  - Added unconditional `calculator_colors` module supporting offline `#RGB`, `#RRGGBB`, `#RRGGBBAA`, `rgb()`, `rgba()`, `hsl()`, and `hsla()` conversions (default Hex->RGB / RGB|HSL->Hex or explicit `to`/`in`/`as` targets `hex`/`rgb`/`hsl`), routed in `calculator_entry` ahead of comma normalization.
  - Extended `calculator_dates` (`eval_calendar_property`, `parse_date_expr`, `parse_date_anchor`) with `start`/`end of [this|current|next|last|previous] month|quarter|year`, `day of year [date]`, and `quarter [date]`, integrating seamlessly with date differences (`days until end of month`, etc.) and keeping all 5 Raycast calculator reference corpora (`9` integration tests) green.
- **Portable JSON `.rayconfig` Import / Export (`crates/xcast-core/src/{rayconfig,snippet_json,quicklink_json,lib}.rs`, `crates/xcast-desktop/src/main.rs`, `crates/xcast-launcher/src/main.rs`):**
  - Added unconditional `xcast_core::rayconfig` (`RayconfigBundle`, `RayconfigNote`, `RayconfigPreference`, `RayconfigImportReport`, `parse_rayconfig_bytes`, `read_rayconfig_file`, `write_rayconfig_file`, `Store::export_rayconfig`, `Store::import_rayconfig`) using bounded 16 MiB I/O and atomic `0o600` temp-file writes, exporting snippets (including tagged snippets), quicklinks (`iconName`, `openWith`), notes (`pinned`), and non-empty command aliases/hotkeys while never exporting secrets, tokens, clipboard history, or AI conversation history.
  - Auto-detects standalone Raycast Snippets JSON arrays and Quicklinks JSON arrays, deduplicates quicklinks/notes on re-import, skips conflicting command aliases cleanly without aborting, and explicitly rejects binary/encrypted `.rayconfig` archives (NUL bytes, gzip/zip signatures, non-UTF-8, non-JSON headers) with actionable guidance.
  - Exposed `Export Raycast Config (.rayconfig)` (`xcast:rayconfig-export`) and `Import Raycast Config (.rayconfig)` (`xcast:rayconfig-import`) in Root Search and Settings across both `xcast-desktop` and `xcast-launcher` (100% local, account-free).
- **Localization, Integrity Guards & Verification (`crates/xcast-desktop/locales/messages.json`):**
  - Added 26 `[zh-CN, zh-TW, ja]` entries (`2,634` total catalog keys in `messages.json`; validated JSON); `Cargo.toml` and `Cargo.lock` remain unchanged (`8a45979`), and release tag `0.1.0` remains withheld (`git tag -l` = `0.0.1`).
  - Verified on macOS after all code edits: `cargo test --locked -p xcast-launcher --no-default-features` (`46` passed, `0` failed), `cargo test --locked -p xcast-core --no-default-features` (`302` unit + `9` integration + `4` child-process runs, `0` failed) & strict `--no-default-features` Clippy (`0` warnings), `NO_PROXY=127.0.0.1,localhost cargo test --locked --workspace --features gpui/runtime_shaders` (`xcast-core` `366`+`9`+`4`, `xcast-desktop` `413`, `xcast-launcher` `46` lib + `87` bin, `xcast-server` `44`; `0` failed), and strict workspace Clippy `--all-targets -- -D warnings` (`0` warnings). Live GUI file-picker acceptance runs remain to be executed alongside the Milestone 7 full GUI sweep.

### 2026-12-04 — Milestone 4: Cross-Platform `xcast-launcher` Full Parity (Process Manager, App Quit, Media Controls, File Browser/Preview & Clipboard Queue)

- **Cross-Platform Process Manager, Running App Actions, Media Controls & Quit All Apps (`crates/xcast-launcher/src/{platform_ops,actions,main}.rs`):**
  - Added `xcast:processes` (`SubView::Processes`), `ProcessEntry`, `parse_ps_output` (`/bin/ps` on Unix), `parse_tasklist_csv` (`tasklist.exe /FO CSV /NH` on Windows), `signal_process` (`/bin/kill -TERM`/`-KILL` on Unix; `taskkill.exe` on Windows), fail-closed `is_protected_process` (`pid <= 1`, self PID, macOS/Linux/Windows core session & compositor daemons, and XCast binaries), and two-step UI confirmation before `SIGKILL` (`ProcessForceQuit`).
  - Added `EntryKind::Application` root actions in `xcast-launcher`: `Copy App Path` (`AppCopyPath`), `Quit Application` (`AppQuit`), and `Force Quit Application` (`AppForceQuit` via `quit_application_by_entry`).
  - Added `media-play-pause`, `media-next`, `media-previous` (`Music`/`Spotify` via `osascript` on macOS, `playerctl` on Linux, Win32 `PostMessageW(WM_APPCOMMAND)` on Windows), and confirmed `quit-all-apps` (`Quit All Applications` exempting XCast and protected system apps).
- **File Search Folder Browsing, Sort Order & Metadata Preview Pane (`crates/xcast-launcher/src/{platform_ops,actions,main}.rs`):**
  - Added `FileSortOrder` (`Relevance`, `ModifiedDesc`, `NameAsc`, `SizeDesc`), `search_files_in_roots_sorted`, `list_directory_entries` (symlink/hidden-safe folder traversal), `Browse Folder` / `Parent Folder` / `Cycle Sort Order` actions, and right-hand split `render_subview_preview_pane` showing file `Kind`, `Size`, `Access`, full path, and symlink-safe 2 KiB UTF-8 text excerpt (`inspect_file_preview`, NUL-guarded).
- **Clipboard History 6-Way Filter Cycle, One-Shot Capture, Preview Pane & FIFO Paste Queue (`crates/xcast-launcher/src/{actions,main}.rs`):**
  - Fixed `next_clipboard_filter` to cycle all 6 filters (`All` -> `Text` -> `Images` -> `Links` -> `Files` -> `Pinned`), wired one-shot `Capture Clipboard` (`Store::capture_clipboard_once`), added FIFO paste queue (`Queue / Unqueue`, `Copy Next Queued`, `Clear Paste Queue`, `[Q#n]` badges), and added the right-hand Clipboard preview pane (kind, source app, char/line metrics, pinned/queue badges, preview excerpt).
- **Localization, Security Boundaries & Verification (`crates/xcast-desktop/locales/messages.json`):**
  - Added 38 `[zh-CN, zh-TW, ja]` entries (`2,608` total catalog keys in `messages.json`); all launcher utilities remain 100% usable locally without an account, `Cargo.toml` and `Cargo.lock` remain unchanged (`8a45979`), and release tag `0.1.0` remains withheld (`git tag -l` = `0.0.1`).
  - Verified on macOS after all code edits: `cargo test --locked -p xcast-launcher --no-default-features` (`46` passed, `0` failed), `cargo test --locked -p xcast-core --no-default-features` (`295` unit + `9` integration + `4` child-process runs, `0` failed), `NO_PROXY=127.0.0.1,localhost cargo test --locked --workspace --features gpui/runtime_shaders` (`xcast-core` `359`+`9`+`4`, `xcast-desktop` `413`, `xcast-launcher` `46` lib + `87` bin, `xcast-server` `44`; `0` failed), and strict workspace Clippy `--all-targets -- -D warnings` (`0` warnings). Note: Windows `tasklist`/`taskkill`/`WM_APPCOMMAND` and Linux `playerctl`/`wmctrl`/`X11` paths are compile-checked / parser-unit-tested on macOS and require physical Windows/Linux hosts for live runtime validation.

### 2026-12-04 — Milestone 3: AI Power Parity (`read_conversation`, Opt-in `web_search`, Direct Root Search AI Commands & macOS AI Usage Menu Bar)

- **Conversation Reader Tool (`AI-11` — `crates/xcast-core/src/{ai_history.rs,ai.rs}`):**
  - Added `History::read_source_by_id` and registered `read_conversation` in `builtin_tool_definitions` / `tool_with_pool` / `is_reserved_builtin_tool` (`max_messages` clamped `1..=40`, `16,384`-byte UTF-8 safe truncation boundary).
  - Strictly scoped to the pre-sanitized `RunOptions.search_pool` (already excluding trashed chats, Private Mode histories, and API keys/credentials) and gated by `allow_tools`; host tools cannot shadow `read_conversation` or `web_search`.
- **Opt-in SSRF-Hardened Web Search & Verified Web Citations (`AI-12` — `crates/xcast-core/src/ai.rs`):**
  - Added `WebSearchHit`, `parse_duckduckgo_html_results` (entity decoding, `/l/?uddg=...` redirect unwrapping, strict `http(s)://` validation rejecting `javascript:`/`data:`/`file://` and duplicates, max `8` hits), `web_search_read_only` (reusing `validate_public_https_url` private/loopback/link-local/CGNAT blocking, DNS pinning via `ClientBuilder::resolve`, `no_proxy()`, `Policy::none()` redirect refusal, 5s/10s timeouts, 256 KiB cap), and `extract_verified_web_citations` filtering reply URLs against successful `web_search`/`fetch_url` `ToolCallRecord` outputs.
  - `web_search` is omitted from tool schemas and rejected by `tool_with_pool` unless both `allow_tools` and `allow_web_fetch` (`false` by default) are explicitly granted.
- **Direct Root Search AI Commands (`AI-02` — `crates/xcast-core/src/ai_commands.rs`, `crates/xcast-desktop/src/main.rs`, `crates/xcast-launcher/src/{main,ai}.rs`):**
  - Added shared `AiCommand::root_entry` (`xcast:ai-cmd:<id>`) and exposed built-in presets and user/team custom commands directly in Root Search (`Launcher::refresh` / `ai_commands_cache`) across both `xcast-desktop` and `xcast-launcher`.
  - Selecting a Root Search AI command opens `open_saved_ai_command` (desktop) or `AiState` (launcher) prefilled with `prompt`, `reasoning_effort`, `allow_tools`, and optional `selected_text` for explicit review before sending, without requiring a cloud account or auto-sending.
- **Opt-in macOS AI Usage Menu Bar (`AI-10` — `crates/xcast-desktop/src/main.rs`):**
  - Added `xcast:ai-menubar-usage` (`AI Usage Menu Bar` in Preferences and Root Search, persisting opt-in state `false` by default with mode `0o600` in `ai-usage-menubar.json`), `format_ai_usage_menubar`, `sync_ai_usage_menubar`, and `TrayIconBuilder` + `MenuEvent::receiver()` dispatch (`Open AI Chat`, `Quick AI`, `Saved AI Commands`, `Refresh AI Usage`, `Hide AI Usage Menu Bar`) reading local active provider/model and non-trashed conversation/message counts offline with zero background network polling.
- **Localization, Security Boundaries & Verification (`crates/xcast-desktop/locales/messages.json`):**
  - Added 8 `[zh-CN, zh-TW, ja]` entries (`2,570` total keys in `messages.json`); all local AI commands/history/menu bar stats work 100% offline/BYOK without a cloud account, `Cargo.toml` and `Cargo.lock` remain unchanged (`8a45979`), and release tag `0.1.0` remains withheld (`git tag -l` = `0.0.1`).
  - Verified on macOS after all edits: `cargo test --locked -p xcast-core --no-default-features` (`295` unit + `9` integration + `4` child-process runs; `0` failed) & strict Clippy (`0` warnings); `NO_PROXY=127.0.0.1,localhost cargo test --locked --workspace --features gpui/runtime_shaders` (`xcast-core` `359`+`9`+`4`, `xcast-desktop` `413`, `xcast-launcher` `44` lib + `86` bin, `xcast-server` `44`; `0` failed) & strict workspace Clippy `--all-targets -- -D warnings` (`0` warnings). Live DuckDuckGo network queries and live macOS tray click interactions were not run offline/UI-interactively.

### 2026-12-04 — Milestone 2: macOS Search Menu Items, Offline Dictionary, Process Manager, Audio Switcher, Quit All Apps, Natural-Language Calendar & File Search Inspector/Share

- **Search Menu Items (`xcast:menu-items`) & Offline Dictionary (`xcast:define-word`) (`crates/xcast-desktop/{build.rs,src/{native_apple.swift,native_apple.rs,clipboard.rs,p1_views.rs,main.rs}}`):**
  - Extended `xcast-native-apple` with `ApplicationServices`, `CoreServices`, and `CoreAudio` frameworks.
  - Added Accessibility-gated `menu-list` / `menu-press` (explicitly checking `AXIsProcessTrusted()`, skipping the Apple menu, capping depth 6 / 500 items, validating external PID via `clipboard::last_target_pid()`, and verifying expected menu title before `AXUIElementPerformAction`) and `xcastMenuItems` searchable list view.
  - Added offline Dictionary lookups via `DCSCopyTextDefinition` (`define-word`, 32 KiB cap) and `HostForm::DefineWord` (`Copy Definition`, `dict://` Dictionary.app launch) without requiring an account or network access.
- **Process Manager (`xcast:processes`), Audio Device Switcher (`xcast:audio-devices`) & System Actions (`crates/xcast-desktop/src/{processes.rs,app_actions.rs,system_commands.rs,p1_views.rs,main.rs}`):**
  - Added `processes.rs` parsing `/bin/ps` (300-row cap, sorted by CPU then RSS) with `SIGTERM` / confirmed `SIGKILL` (`/bin/kill`) while fail-closed protecting `pid <= 1`, self PID, and core macOS daemons (`kernel_task`, `launchd`, `WindowServer`, `loginwindow`, `Finder`, `Dock`, `SystemUIServer`, `mds`, `mds_stores`, `coreaudiod`, `configd`, `opendirectoryd`, `securityd`, `trustd`).
  - Added CoreAudio `audio-devices-list` / `audio-device-set` (`output`/`input` streams and active default indicator) behind `xcast:audio-devices`.
  - Added `xcast:sys-quit-all-apps` (confirmed destructive action running AppKit `NSRunningApplication.terminate` safely on the main UI thread while exempting XCast, Finder, and Dock) and `xcast:sys-toggle-bluetooth` (invoking `/opt/homebrew/bin/blueutil` or `/usr/local/bin/blueutil` when installed, or honestly falling back to macOS Bluetooth Settings).
- **Offline Natural-Language Calendar (`crates/xcast-core/src/{lib,calendar_parse}.rs`, `crates/xcast-desktop/src/{p1_views,main}.rs`):**
  - Added unconditional `xcast_core::calendar_parse::parse_natural_event` (zero extra dependencies, `--no-default-features` compatible) parsing relative/ISO/weekday/month dates, times/ranges, durations, and local timezone offsets into RFC 3339 timestamps, wired into `HostForm::CreateEvent` (`Parse Quick Add` + auto-parse on submit).
- **File Search Split Metadata Inspector & Native Share (`crates/xcast-desktop/src/{file_actions.rs,p1_views.rs,main.rs}`):**
  - Added background-loaded `Mode::FileSearch` split detail pane (`.w(gpui::relative(0.45))`) via `file_actions::inspect_preview` (`O_NOFOLLOW` regular-file 4 KiB UTF-8 non-binary preview + Name, Kind, Size, Modified, Permissions, Path, Symlink Target) and `Share File…` (`AirDrop`, `Mail`, `Messages` via `NSSharingService` after `file_search_actions` indices `0..=2`).
- **Localization, Security Boundaries & Verification (`crates/xcast-desktop/locales/messages.json`):**
  - Added 72 `[zh-CN, zh-TW, ja]` translations (`2,562` total catalog keys in `messages.json`); all local features remain usable without an account, extension/script/MCP processes remain untrusted, `Cargo.toml` and `Cargo.lock` remain unchanged (`8a45979`), and release tag `0.1.0` remains withheld (`git tag -l` = `0.0.1`).
  - Verified on macOS after all edits: `cargo test --locked -p xcast-core --no-default-features` (`295` unit + `9` integration + `4` child-process runs; `0` failed) & strict Clippy (`0` warnings); `NO_PROXY=127.0.0.1,localhost cargo test --locked --workspace --features gpui/runtime_shaders` (`xcast-core` `356`+`9`+`4`, `xcast-desktop` `412`, `xcast-launcher` `44` lib + `85` bin, `xcast-server` `44`; `0` failed) & strict workspace Clippy `--all-targets -- -D warnings` (`0` warnings). Live macOS GUI acceptance/TCC/Accessibility/CoreAudio hardware runs remain unrun for Milestone 2.

### 2026-12-04 — Milestone 1: Root Search Fallback Commands, Two-Pane Calculator Card, Pop-to-Root Timeouts, Start at Login & Clipboard First-Run UX

- **App Icon Resolution (`3b41afc` — `crates/xcast-desktop/src/file_icon.rs`):**
  - Resolved `CFBundleIconName` Asset Catalog app icons cleanly and skipped transparent stub `.icns` assets (fixing `Books.app` icon display).
- **Root Search Fallback Commands & Browser Launch (`crates/xcast-core/src/{lib,fallback_commands}.rs`, `crates/xcast-desktop/src/main.rs`, `crates/xcast-launcher/src/{actions,main}.rs`):**
  - Added unconditional `FallbackConfig` (`fallback-commands.json`, works with `--no-default-features`) shipping 5 default presets (`Search Google`, `Search GitHub`, `Search Wikipedia`, `Search DuckDuckGo`, `Search YouTube`), percent-encoded `{query}` rendering, strict `http(s)://` + control/whitespace checks, custom command add/remove/toggle CRUD, management UI (`xcast:fallback-commands` across both `xcast-desktop` and `xcast-launcher` Preferences), `"Use \"{query}\" with"` Root Search fallback rows when non-empty and not starting with `=` or matching a Calculator result, and `"Open in Browser"` launch validation.
- **Two-Pane Inline Calculator Card (`crates/xcast-desktop/src/main.rs`, `crates/xcast-launcher/src/main.rs`):**
  - Upgraded inline Root Search `EntryKind::Calculator` rendering to Raycast's split `Expression` | `Result` card (`96px` card in `xcast-desktop`, `64px` uniform-list card in `xcast-launcher`) alongside Enter/`Copy Result` primary action handling.
- **Window Behavior Timeouts & macOS Start at Login (`crates/xcast-desktop/src/main.rs`):**
  - Added 5-option `PopToRootPolicy` (`Immediately`, `After 30 Seconds`, `After 1 Minute`, `After 5 Minutes`, `Never` persisted in `window-settings.json`) driven by synchronous `observe_window_activation` focus checks with a `has_modal_or_sheet_window()` guard so modal dialogs/sheets preserve state, plus macOS LaunchAgent `Start at Login` (`~/Library/LaunchAgents/cc.corrin.xcast.desktop.plist`, `xcast:launch-at-login`).
- **Clipboard History First-Run CTA, One-Shot Capture & Localization (`crates/xcast-core/src/{clipboard,ai}.rs`, `crates/xcast-desktop/src/clipboard.rs`, `crates/xcast-desktop/locales/messages.json`):**
  - Added an actionable empty state when background clipboard capture is off offering `Enable Capture (⌘E)` and one-shot `Capture Current Clipboard` (`clipboard::capture_once` -> `Store::capture_clipboard_once`, enforcing non-empty checks, `1 MiB` limit, pasteboard privacy markers, and `excluded_apps` while allowing explicit manual capture with automatic monitoring disabled), fixed `Connection: close` mock HTTP framing in `xcast-core::ai` tests, and added 47 `[zh-CN, zh-TW, ja]` translations (`2,490` total keys in `messages.json`).
- **Verification & Invariants:**
  - All local features remain usable without an account, and extension/script/MCP workers retain their existing untrusted-process boundaries; `Cargo.toml` and `Cargo.lock` remain unchanged (`8a45979`), and release tag `0.1.0` remains withheld (`git tag -l` = `0.0.1`).
  - Verified on macOS after all code edits: `cargo test --locked -p xcast-core --no-default-features` (`293` unit + `9` integration + `4` child-process runs; `0` failed) & strict Clippy (`0` warnings); `NO_PROXY=127.0.0.1,localhost cargo test --locked --workspace --features gpui/runtime_shaders` (`xcast-core` `354`+`9`+`4`, `xcast-desktop` `407`, `xcast-launcher` `44` lib + `85` bin, `xcast-server` `44`; `0` failed) & strict workspace Clippy `--all-targets -- -D warnings` (`0` warnings). Live macOS GUI acceptance harnesses and physical Windows/Linux desktop runs remain unrun for Milestone 1.

### 2026-12-04 — Raycast User Interaction & Usage Convention Alignment

- **macOS `xcast-desktop` (`015fd6b` — `crates/xcast-desktop/src/{input,main}.rs`):**
  - Added two-stage Root Search `Esc` layering (`RootEscapeAction::ClearQuery` clears non-empty query back to root results before `RootEscapeAction::HideWindow` hides on empty input) and active global launcher hotkey toggle (`launcher_hotkey_should_hide(window.is_window_active())`, preserving background `Mode::Arguments` reactivation).
  - Added `Tab` (and clickable search-bar `Ask AI ⇥` pill) in non-empty Root Search to prefill local **Quick AI** (`open_local_ai_commands`) without auto-sending or requiring an account (preserving inline `:emoji` `Tab` completion first).
  - Bound standard macOS Control-key editing keys (`ctrl-a/e/b/f/h/d/k/u/w`) scoped to `TextInput` (`bind_macos_emacs_keys`), wired `Ctrl+N`/`Ctrl+P` (`list_nav_direction`) across Root/File/Clipboard/Emoji/Extension views, Action Panel, dropdown popups, and Argument options, and added direct secondary action shortcuts in `Mode::Search` & `Mode::FileSearch` (`⌘↵`, `⌘⇧C`, `⌘⇧F`, `⌘Y`, `⌘⌥C`, `⌘T`, `⌘D`, `⌃X`, plus `copy_url`/`copy_content` and `⌘↵` edit on Quicklinks/Snippets while keeping indices `0..=2` intact).
- **Cross-Platform `xcast-launcher` (`62305a8` — `crates/xcast-launcher/src/{actions,main}.rs`):**
  - Added active global launcher hotkey toggle (`launcher_hotkey_should_hide`), hierarchical Cloud dialog `Esc` stepping back from `CloudDialogMode` sub-modes to `Overview`, clean `cx.hide()` on empty root `Esc` on macOS, and `Tab` / clickable `Ask AI · Tab` pill in non-empty Root Search to pre-fill local AI without auto-sending.
  - Added `actions::match_shortcut` with search-input text-edit guards (`Ctrl/Cmd + A/C/X/V/Z` preserved) and `Ctrl+Enter` secondary fallback across Root Search, Emoji Picker, and all SubViews, plus macOS `Ctrl+N`/`Ctrl+P` list & Action Panel navigation without disturbing `Cmd+N` (macOS) or `Ctrl+N` (Windows/Linux) Note creation.
  - Added `Ctrl+,` / `Cmd+,` and `xcast:settings` (`SubView::Preferences` reusing local/opt-in settings without changing `xcast-core` storage), rendered bordered keycap badges (`shortcut_keycaps` / `shortcut_badges`), and streamlined the root bottom Action Bar to `[XCast Ctrl+,] ... [Primary Action ↵] | [Actions Ctrl+K]`.
- **Localization, Docs & Verification (`crates/xcast-desktop/locales/messages.json`, `docs/{compatibility,cross-platform}.md`):**
  - Added 16 `[zh-CN, zh-TW, ja]` catalog entries (`2,443` total keys in `messages.json`) and updated `docs/cross-platform.md`; all local utilities and local AI remain usable without an account, and extension/script/MCP workers retain their existing untrusted-process execution boundaries.
  - Verified on macOS (`--features gpui/runtime_shaders`, `Cargo.toml` & `Cargo.lock` unchanged at `8a45979`, `git tag -l` = `0.0.1`): `cargo test --locked -p xcast-core --no-default-features` (`288` unit + `9` integration + `4` child-proc) & clippy `-D warnings` (`0`), `NO_PROXY=127.0.0.1,localhost cargo test --locked --workspace --features gpui/runtime_shaders` (`xcast-core` `349`+`9`+`4`, `xcast-desktop` `403`, `xcast-launcher` `44` lib + `84` bin, `xcast-server` `44`; `0` failed) & strict clippy (`0` warnings), debug builds (`xcast-desktop`, `xcast-launcher`), `python3.14 scripts/acceptance/action-panel-window.py --static`, `python3 scripts/acceptance/saas-ui-window.py --static`, and live `XCAST_ACCEPTANCE_BINARY=target/debug/xcast-desktop python3 scripts/acceptance/app-actions-window.py` (`passed: true`). Native Windows/Linux X11 desktop UI suites and full remaining live macOS GUI acceptance scripts remain unrun on this host after these edits.

### 2026-12-04 — Track 1–4 Engineering Parity: SCIM 2.0 Discovery & SAML IdP Metadata XML Import, Launcher Hosted AI/Store Browser, iOS 2FA/Team Sharing/AI History & 9-Harness Live macOS GUI Sweep

- **Track 1 (`2d70bc7`, `c4ad3f6` — `xcast-server`, `xcast-core`, `xcast-desktop`, `xcast-launcher`, `xcast-server/src/store_web/app.js`, `scripts/acceptance/r9-r10-r12-server-live.py`):**
  - Added RFC 7644/7643 SCIM 2.0 discovery endpoints (`GET /v1/scim/v2/ServiceProviderConfig`, `GET /v1/scim/v2/ResourceTypes` + `/{id}`, `GET /v1/scim/v2/Schemas` + `/{id}`) returning `application/scim+json` with `Cache-Control: no-store`, advertising real server capabilities (`patch.supported: true`, `bulk.supported: true` with `maxOperations: 100` / `maxPayloadSize: 1048576`, `filter.supported: true` with `maxResults: 200`, `oauthbearertoken`), supporting unauthenticated static GET per RFC 7644 §4 with zero tenant secrets, and validating bearer token + team IP allowlist fail-closed when `Authorization` is provided.
  - Added pure-Rust XXE-safe SAML IdP Metadata XML parsing (`parse_idp_metadata_xml`, `256 KiB` cap, rejecting `<!DOCTYPE`/`<!ENTITY`/`<!ELEMENT`/`<!ATTLIST`/`<!NOTATION`, built-in-only entity unescaping, `HTTP-Redirect` > `HTTP-POST` selection, HTTPS/loopback SSO URL validation, and `parse_x509_der` SPKI certificate verification) with `POST /v1/teams/{team}/sso/import-metadata` (`512 KiB` body cap, `owner`/`admin`/`security_admin` + IP/policy checks, `FOR UPDATE` preservation of omitted overrides, pending state cleanup, hash-chained `sso.import_metadata` audit event) and optional `idp_metadata_xml` in `PUT /v1/teams/{team}/sso`.
  - Wired `import_saml_idp_metadata` across `xcast-core` (`--no-default-features` unchanged), `xcast-desktop` (`enterprise <TEAM_UUID> sso-import-metadata [FILE_PATH|-]` CLI, GUI form/action, and 11 new localized `[zh-CN, zh-TW, ja]` entries bringing `crates/xcast-desktop/locales/messages.json` to 2,427 keys), `xcast-launcher` (`xcast:enterprise-admin` UI + CLI), and the localized web console (`store_web/app.js` via strict DOM/`textContent`, zero `innerHTML`), verified live against PostgreSQL 17 in `scripts/acceptance/r9-r10-r12-server-live.py`.
- **Track 2 (`a534ed9`, `dfcf94a`, `dcf5d53` — `xcast-core`, `xcast-launcher`, `docs/cross-platform.md`):**
  - Added Hosted Team AI & Billing (`list_hosted_ai_models`, `get_team_entitlements`, `get_team_billing` with `/billing` fallback, `get_team_ai_ledger`, `send_hosted_team_ai_chat` with fresh UUID v4 `Idempotency-Key`, 1..=100 message / `50 KiB` bounds, `256 KiB` SSE line / `2 MiB` response caps, and enterprise AI policy checks) and public unauthenticated Extension Store catalog & safety (`fetch_store_index`, `fetch_store_safety` with `4 MiB` cap and optional pinned Ed25519 signature verification, `fetch_store_publisher`, `evaluate_store_safety`) under `xcast-core::cloud_sync` (`#[cfg(feature = "ai")]`).
  - Added non-blocking `xcast-launcher` UI & CLI support for `xcast:hosted-ai` (`SubView::CloudHostedAi`, `hosted-ai models|billing|ledger|chat`, keeping local/BYOK/CLI AI 100% account-free) and read-only `xcast:extension-store` (`SubView::ExtensionStore`, `store list|safety`, usable without signing in, displaying immutable SHA-256/OCI digests, `[DISABLED VERSION]` / `[SUSPENDED PACKAGE]` safety flags, and an explicit untrusted-process / no-local-runtime boundary banner), updated the `xcast:cloud-sync` subtitle, and refreshed stale capability claims in `docs/cross-platform.md`.
- **Track 3 (`ecedde8`, `d04beb5`, `6e5d1d3` — `mobile/ios/`):**
  - Added TOTP 2FA setup/confirm/disable (`POST /v1/account/2fa/setup`, `POST /v1/account/2fa/confirm`, `DELETE /v1/account/2fa` with in-memory-only `MobileTOTPSetupInfo` cleared on hide/disable/logout), Team Sharing browse/import & invitation acceptance (`GET /v1/teams`, `GET /v2/teams/{team}/shared` with v1 fallback, `GET /v1/teams/{team}/invitations`, `POST /v1/invitations/accept` with safe Quicklink/Snippet/Note validation), and bounded persistent local account-free AI conversation history (`ai_conversations.json`, atomic `0o600` + iOS complete file protection, max 50 conversations × 100 messages, credential/API-key/Authorization scrubbing, multi-turn `history`) across `XCastMobileCore`, `XCastMobileUI`, and `XCastMobileApp`, verified via `swift test` and iOS Simulator `xcodebuild test` (`XCastMobileAppTests` & `XCastMobileAppUITests`).
- **Track 4 (`1950643`, `b2eaaa8` — `crates/xcast-desktop/src/{input,main,accessibility}.rs`, `scripts/acceptance/`):**
  - Extended `scripts/acceptance/saas-ui-window.py` (`--static`, `--case saml`, `--case enterprise`, `--case all`) with native GUI acceptance for SP-initiated SAML 2.0 browser SSO (`saml/start` -> loopback callback -> `saml/exchange`) and Enterprise Admin UI routes (Policy GET/PUT, Org SSO, SAML SP Metadata XML, SAML IdP Metadata XML import `POST /v1/teams/{team}/sso/import-metadata`, Verified Domains, Audit Log + Prune, SCIM Tokens).
  - Fixed genuine desktop regressions surfaced by the sweep: `TextInput::reset_inline_emoji` unconditional notify + `xcastStore` selection reset on arrow keys (preserving selected Store item ID across async reloads) and synchronous AX `set` commit on active form fields in `accessibility.rs` eliminating the `set` -> `focus` race (observed on Docker Runtime URL), plus non-weakening readiness/focus hardening in `file-actions-window.py`, `extension-store-window.py`, and `docker-extension.py`.
  - Passed all 9/9 sequential live macOS GUI harnesses on debug standalone `target/debug/bundle/XCast.app` (`codesign --verify --deep --strict` OK): `saas-ui-window.py --static`, `saas-ui-window.py --case all` (`PASS: native SaaS UI routes and OCR`), `app-actions-window.py` (`passed: true`), `file-actions-window.py` (`10/10`), `cursor-snippets.py` (`5/5`), `accessibility-window.py` (`12/12`), `window-management.py` (default & `--sdk`), `extension-store-window.py` (`26/26`), and `docker-extension.py` (`10/10` against live `extensions/runtime/server.mjs` `docker-demo`).
- **Release Standalone Verification & Performance Budget:**
  - Release standalone `target/release/bundle/XCast.app` (`--release --standalone --runtime-shaders`) passed `codesign --verify --deep --strict`, `scripts/acceptance/standalone-bundle.py` (`standalone copied bundle: signature, isolated extension and GUI process PASS`), and `scripts/acceptance/local-performance.py --gui --check-budget --binary target/release/bundle/XCast.app/Contents/MacOS/xcast-desktop --build-profile release` (`budget_passed: true` over 20 samples / 40 searches / 60 warm activations on macOS 27.2.1 arm64 Apple M2 Max): cold startup p95 `416.60 ms` (budget `1500.0 ms`), warm activation p95 `59.45 ms` (budget `250.0 ms`), AX search p95 `168.17 ms` (budget `250.0 ms`), peak RSS `161,136 KiB` (`157.36 MiB`, p95 `160,048 KiB`, budget `512.0 MiB`).
  - Release SHA-256 digests (`shasum -a 256`):
    - `69a5d98886eaf1c00137060196a8ce9031740e439bbf4d71e9997ca306f3fac7  target/release/bundle/XCast.app/Contents/MacOS/xcast-desktop`
    - `135355bfd739fb20885f175063f626e4b720690524c8205839f19c833b81d23b  target/release/xcast-launcher`
    - `07f5ea24a5a9a10a016d4de7b9c42ccfcb0d588beedec82542fa8b708954857e  target/release/xcast-server`
- **Untrusted Process Boundary & Held Release Gates:**
  - Extension workers, local scripts, and MCP servers remain untrusted processes bounded by explicit stdio/HTTP transports and Node `--permission` / Docker runtime controls (not an OS sandbox; Windows/Linux `xcast-launcher` Extension Store browsing is read-only without a local extension execution runtime); local features remain 100% usable without an account; `Cargo.toml` and `Cargo.lock` remain unchanged (`8a45979`); release tag `0.1.0` remains withheld; external blockers remain GitHub Actions billing/quota limits, Developer ID / Apple Team ID / Authenticode signing, optional Xcode `MetalToolchain`, physical Windows/Linux/iOS hardware, and live external IdP/SCIM fleet verification.

### 2026-12-03 — Track 1–4 Engineering Parity: SP-Initiated SAML 2.0 SSO, Enterprise Admin UI/CLI, Live macOS GUI Acceptance & Launcher Quicklink Parity

- **Track 1 (`a97768d` — `xcast-server`, `xcast-core`, `xcast-desktop`, `xcast-launcher`, `mobile/ios/`):**
  - Added SP-initiated SAML 2.0 browser SSO & SP metadata (`015_enterprise_saml_states.sql`, `GET /v1/sso/{team}/saml/metadata`, `POST /v1/sso/{team}/saml/start`, `POST /v1/sso/{team}/acs` returning `303 See Other` with `InResponseTo` check when `RelayState` is present while preserving direct `200 OK` JSON when absent, and `POST /v1/sso/{team}/saml/exchange`).
  - Wired SAML browser login across `xcast-core` (`login_with_saml_loopback`), `xcast-desktop` (`authorize_server_saml`, `login_with_saml`, `saml-login` GUI/CLI), `xcast-launcher` (`CloudDialogMode::SamlSso`, `Action::CloudSubmitSamlLogin`, `saml-login` CLI), and `mobile/ios/` (`startSAMLLogin`/`completeSAMLLogin`/`signInWithSAML` via `ASWebAuthenticationSession`), verified live against PG17 + mock SAML IdP in `r9-r10-r12-server-live.py` and `client-oidc-sync-live.py` (while keeping local features account-free and `xcast-core --no-default-features` unchanged).
- **Track 2 (`6083ecd` — `xcast-core`, `xcast-desktop`, `xcast-launcher`, `xcast-server/src/store_web/app.js`):**
  - Added full Enterprise Admin UI & CLI covering SSO config + SAML SP metadata, verified domains, SCIM tokens, policy/CIDRs, and audit log pruning across `xcast-core` (6 DTOs, 13 HTTP methods), `xcast-desktop` (`saas::enterprise` CLI, `saas_ui` views/forms, plus 93 localized `[zh-CN, zh-TW, ja]` entries bringing `crates/xcast-desktop/locales/messages.json` to 2,416 keys), `xcast-launcher` (`xcast:enterprise-admin` UI + `enterprise <TEAM_UUID>` CLI), and the localized web console (`enterprise` tab in `store_web/app.js` using strict DOM/`textContent` rendering without `innerHTML`).
- **Track 3 (`d8ca66b` & `06c2b2d` — `scripts/acceptance/`):**
  - Fixed foreground editor activation in `text-expansion-fixture.swift` / `text-expansion.py` (`15/15` cases passed on debug standalone `XCast.app`), verified live PG17 `sync-security-window.py` (`6/6` native controls passed with isolated Keychain service cleanup), verified `saas-ui-window.py --case all` (`PASS: native SaaS UI routes and OCR`), and fixed `performance-ax.swift` (`06c2b2d`) to settle hide focus transitions (`!kAXFrontmostAttribute`) and explicitly unhide (`kAXHiddenAttribute = false` + `running.unhide()`) before warm activation.
- **Track 4 (`f4e2620` — `crates/xcast-launcher/src/{lib,main}.rs`):**
  - Added cross-platform Quicklink local-path support (`~` expansion via `expand_quicklink_local_path`, Unix `/...`, Windows `C:\...`/`C:/...`), strict `validate_quicklink_target` and `validate_open_with` checks (rejecting NUL/control chars/`file://`/leading `-`), cross-platform `open_quicklink_with` (macOS `/usr/bin/open [-a app]`, Linux `gio launch`/direct spawn/`xdg-open`, Windows direct spawn/`shell_open`), and accurate UI disclosure text.
- **Release Standalone Verification & Performance Budget:**
  - Release standalone `target/release/bundle/XCast.app` (`--release --standalone --runtime-shaders`) passed `codesign --verify --deep --strict`, `scripts/acceptance/standalone-bundle.py` (`standalone copied bundle: signature, isolated extension and GUI process PASS`), and `scripts/acceptance/local-performance.py --gui --check-budget --binary target/release/bundle/XCast.app/Contents/MacOS/xcast-desktop --build-profile release` (`budget_passed: true` over 20 samples / 40 searches / 60 warm activations on macOS 27.2.1 arm64 Apple M2 Max): cold startup p95 `402.11 ms` (budget `1500.0 ms`), warm activation p95 `39.14 ms` (budget `250.0 ms`), AX search p95 `166.74 ms` (budget `250.0 ms`), peak RSS `160,544 KiB` (`156.78 MiB`, budget `512.0 MiB`).
  - Release SHA-256 digests (`shasum -a 256`):
    - `27bc81af84c494d970d5f44d62f610eee58821c79b6fd44ebe7059d6bad3373a  target/release/bundle/XCast.app/Contents/MacOS/xcast-desktop`
    - `b4141dc13a7d6191d64c8c6d869e4ec316ae951341f07ddb0ef3584c0b52bc15  target/release/xcast-launcher`
    - `32e261ef4039b4ef95608e3cc8d1402e091abc6dbc542be8dc78abdbb12e5ba2  target/release/xcast-server`
- **Untrusted Process Boundary & Held Release Gates:**
  - Extension workers, local scripts, and MCP servers remain untrusted processes bounded by explicit stdio/HTTP transports and Node `--permission` controls; local features remain 100% usable without an account; `Cargo.toml` and `Cargo.lock` remain unchanged (`8a45979`); release tag `0.1.0` remains withheld; external blockers remain GitHub Actions billing/quota limits, Developer ID / Apple Team ID / Authenticode signing, optional Xcode `MetalToolchain`, physical Windows/Linux/iOS hardware, and live external IdP/SCIM fleet verification.

### 2026-12-03 — Track 1–4 Engineering Parity: Launcher Cloud UI/Audio, iOS Rotation/AI-MCP, SAML XML-DSig/SCIM Bulk & GUI Acceptance Hardening

- **Track 1 (`71ec018` — `xcast-launcher`, `xcast-core`, `xcast-desktop/locales/messages.json`):**
  - Added full HTTP client APIs (`crates/xcast-core/src/cloud_sync.rs`, `cloud_sharing.rs`) and non-blocking `xcast-launcher` UI/CLI parity for Device Sessions (`xcast:sessions`, `sessions list|rename|revoke|revoke-others`), TOTP 2FA setup/confirm/disable (`2fa setup|confirm|disable`, recovery codes), v1/v2 Team Sharing & Invitations (`xcast:team-sharing`), and Enterprise Audit Logs (`xcast:audit-logs`), keeping local features usable without an account and `xcast-core --no-default-features` unchanged.
  - Added 120 `[zh-CN, zh-TW, ja]` localization entries in `crates/xcast-desktop/locales/messages.json` (2,323 total catalog entries) and Windows Core Audio COM master-volume control (`IMMDeviceEnumerator` -> `IAudioEndpointVolume` via `windows-sys`) with shared `step_volume_scalar` logic (Windows COM runtime execution on physical Windows audio hardware remains unverified here).
- **Track 2 (`d16b848` — `mobile/ios/`, `scripts/acceptance/client-oidc-sync-live.py`):**
  - Upgraded `XCastSyncClient` with atomic E2EE recovery-key rotation across all 13 `SYNC_COLLECTIONS` (crash-safe pending-key verification + `POST /v1/sync-encryption/rotate`), remote wipe (`DELETE /v1/sync`), Device Sessions management, and opt-in extended AI/MCP collection sync (`ai_commands`, `ai_agents`, `ai_projects`, `mcp_configs`, stripping headers and skipping `stdio` servers).
  - Added live `XCastRemoteMCPClient` (HTTPS/loopback JSON + SSE JSON-RPC `initialize`/`tools/list`/`tools/call`, 2 MiB response cap) and `XCastMobileAIClient` (account-free BYOK + hosted `/v1/teams/{id}/ai/chat` SSE with `Idempotency-Key`), wired into `HomeView` (`xcast.aiToolsButton`) and `CloudSyncSettingsView`.
  - Verified live Swift ↔ PostgreSQL 17 `xcast-server` ↔ `xcast-desktop`/`xcast-launcher` OIDC PKCE (`RS256`/`EdDSA`), E2EE rotation/wipe, and MCP/AI interop (`CLIENT_OIDC_SYNC_LIVE_OK items=7 ios_interop=1 rotated_and_wiped=1`), alongside `swift test` and iOS Simulator `xcodebuild test`.
- **Track 3 (`b317d41` — `xcast-server/src/{saml,enterprise,scim,oidc,main}.rs`, `014_enterprise_saml_scim_ext.sql`):**
  - Added pure-Rust SAML 2.0 XML Response & XML-DSig verification (`RSA-SHA256` & `Ed25519`, X.509 DER/PEM SPKI pinning, `exc-c14n`, XXE/DOCTYPE blocking, anti-XSW unique-ID & element checks) on `PUT/GET /v1/teams/{team}/sso` and `POST /v1/sso/{team}/acs` (`application/x-www-form-urlencoded` `SAMLResponse` + JSON `saml_response`, preserving the HMAC assertion bridge).
  - Added RFC 7643 SCIM Enterprise User extension (`urn:ietf:params:scim:schemas:extension:enterprise:2.0:User` stored in `team_members.scim_enterprise`) across `/v1/scim/v2/Users` and RFC 7644 `POST /v1/scim/v2/Bulk` (`1 MiB` limit, `1..=100` operations, `bulkId:` resolution across paths/payloads/filters, and `failOnErrors` early termination), verified with `xcast-server` unit tests (`39 passed`), `--self-test` (`R9_R10_R12_SELF_TEST_OK migrations=14`), and live Docker PostgreSQL 17 acceptance (`R9_R10_R12_LIVE_OK audit_events=29`).
- **Track 4 (`3af88fc` & Release Standalone Verification — `scripts/acceptance/`):**
  - Hardened `private-sync-window.py` (`ui.panel_action`), `sync-security-window.py` (`ui.panel_action` + `NO_PROXY=127.0.0.1,localhost`), `clipboard-paste-window.py` (`run_search` focus click/verify before typing & immediate post-callback frontmost check), and `text-expansion.py` (`start_editor` focus/click retry).
  - Debug standalone `XCast.app` (`scripts/bundle-macos.sh --standalone --runtime-shaders`) passed `codesign --verify --deep --strict`, `saas-ui-window.py --case all`, `action-panel-window.py`, `clipboard-paste-window.py`, and full native PG17 `private-sync-window.py` (`retryIntervalSeconds=60.718`); `text-expansion.py` failed on the active macOS desktop while `iTerm2` remained frontmost (`isolated editor did not become the foreground application`, preceded on an earlier run by `;max` 8,193-char timeout).
  - Release standalone `target/release/bundle/XCast.app` (`--release --standalone --runtime-shaders`, `codesign --verify --deep --strict`) passed `scripts/acceptance/standalone-bundle.py` alongside release `xcast-launcher` and `xcast-server`; release SHA-256 digests (`shasum -a 256`):
    - `c5e8fb4e614f5474c749841df2c4dc56db7e7a0a6e5bc7c576c1e9a3a0d8919a  target/release/bundle/XCast.app/Contents/MacOS/xcast-desktop`
    - `401f22d5d6e71bd5918830e8e34e86dfca21788923b7fd5d154dd6bbb4751d1b  target/release/xcast-launcher`
    - `1ebc321f38fe3c90438d56478aedc656a5d8ff8345c4a3424fb34ae0c2808081  target/release/xcast-server`
  - **Untrusted Process Boundary & Held Release Gates:** Extension workers, local scripts, and MCP servers remain untrusted processes bounded by explicit stdio/HTTP transports and Node `--permission` controls; local features remain 100% usable without an account; `Cargo.toml` / `Cargo.lock` remain unchanged; release tag `0.1.0` remains withheld; GitHub Actions billing/quota limits, physical Windows/Linux/iOS hardware, Developer ID / Apple Team ID signing, optional Xcode `MetalToolchain`, and live external IdP/SCIM fleet verification remain external blockers.

### 2026-12-03 — Launcher Cloud UI, Parity Upgrades, iOS E2EE Sync Client & GUI OIDC Acceptance

- **Cloud Recovery-Key Rotation, Remote Wipe & In-App Launcher Cloud UI (`crates/xcast-core/src/cloud_sync.rs`, `crates/xcast-launcher/src/{actions,main}.rs`):**
  - Added `rotate_recovery_key` (crash-recovery `.pending.sec` journal, all 10 `SYNC_COLLECTIONS`, 64 MiB limit, `POST /v1/sync-encryption/rotate`, `rotate_encryption_key_pin`) and `wipe_cloud_sync` (`DELETE /v1/sync`, `reset_sync_state`, removing extended sync state and key files while retaining local SQLite entries).
  - Added in-app `CloudAccountDialog` (`CloudDialogMode`), `PanelAction::SyncCloudAccount` / `Action::SyncCloudAccount`, `"xcast:cloud-sync"` / `"sync-action:account"`, background `cloud_op_rx` polling, and `encryption rotate|wipe` CLI subcommands, verified against live PG17 in `scripts/acceptance/client-oidc-sync-live.py` (`CLIENT_OIDC_SYNC_LIVE_OK items=6 rotated_and_wiped=1`, including fail-closed pin-mismatch rejection after rotation).
- **Launcher Parity: Lazy `{clipboard}`, Linux `secret-tool` Keyring & Cross-Platform Team Sharing (`crates/xcast-launcher/src/{snippet,ai,main}.rs`, `crates/xcast-core/src/{ai_key,cloud_sharing,lib}.rs`):**
  - Added lazy `{clipboard}` placeholder expansion (`read_checked_clipboard`, rejecting empty and `> 1 MiB` values before `clock()` without evaluating unused clipboard closures) in `snippet::render`, `snippet::render_quicklink`, `ai::render_command_preview`, and `ai::expand_command_snippet` (cross-platform GPUI clipboard reads do not inspect OS concealed pasteboard markers on Windows/Linux).
  - Added Linux Freedesktop Secret Service integration via `secret-tool` (`save_platform_secret_with_tool`, `load_platform_secret_with_tool`, `delete_platform_secret_with_tool` with stdin base64, 5s timeout, and `xcast-keyring-v1` marker files enforcing fail-closed errors if the keyring entry is missing), automatically falling back to `0o600` `O_NOFOLLOW` files on headless hosts; verified via unit tests (live Linux desktop D-Bus session remains unverified here).
  - Lifted v2 Team Sharing (`crates/xcast-core/src/cloud_sharing.rs` under `#[cfg(feature = "ai")]`, `xcast-launcher sharing` CLI `publish|list|import|remove|sync`), handling both flat and v2-wrapped `ContentDocument` payloads and verified live between `xcast-desktop` and `xcast-launcher` in `scripts/acceptance/client-oidc-sync-live.py`.
- **iOS Companion Live E2EE Sync & OIDC PKCE Client (`mobile/ios/Sources/XCastMobileCore/`, `mobile/ios/Sources/XCastMobileUI/`, `mobile/ios/Tests/`):**
  - Added `XCastSyncClient` actor with `KeychainSecretStore` (`kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`) + `InMemorySecretStore`, no-redirect `URLSessionTransport`, strict origin validator, password+TOTP login, OIDC PKCE (`startOIDCLogin`/`completeOIDCLogin` + `ASWebAuthenticationSession` with `xcast://oauth`), fail-closed enterprise policy enforcement, and `enableEncryption`/`importRecoveryKey`/`exportRecoveryKey`/`encryptionStatus`/`syncNow`/`logout` across `quicklinks`, `snippets`, and `notes`, exposed in `CloudSyncSettingsView` and `HomeView` (`xcast.cloudSyncButton`) while keeping local features account-free.
  - Verified with `swift test --package-path mobile/ios` and iOS Simulator `xcodebuild test` (`XCastMobileAppTests`, `XCastMobileAppUITests`).
- **Native macOS GUI OIDC SSO Acceptance & Standalone Release Rebuild (`scripts/acceptance/saas-ui-window.py`, `scripts/bundle-macos.sh`, `scripts/acceptance/standalone-bundle.py`):**
  - Extended `scripts/acceptance/saas-ui-window.py` with live OIDC PKCE `sso` testing (`/v1/enterprise/policy`, `/v1/sso/{TEAM_ID}/oidc/{start,callback}`, `NO_PROXY=127.0.0.1,localhost`), passing `--case all` (`PASS: native SaaS UI routes and OCR`) on debug standalone `XCast.app`.
  - Rebuilt and signed release standalone `target/release/bundle/XCast.app` (`--release --standalone --runtime-shaders`, passing `codesign --verify --deep --strict` and `scripts/acceptance/standalone-bundle.py`) plus release `xcast-launcher` and `xcast-server`; release SHA-256 digests (`shasum -a 256`): `xcast-desktop` `d23b10437777375c13bf20bf23ca39274ea07acacc7e35e838cc25aecf9f6ca7`, `xcast-launcher` `a01eb884e4191457de49a286fcc0584b1cce6618b911e63588de5434f30dd161`, `xcast-server` `46b610c9e901dfc0d99298e150eee1ff1d969a2ac10478d3221598babb7807be`, `XCast.app/Contents/MacOS/xcast-desktop` `aacfa66379ebbb1ef362ccdeb1b1f103d65b640608860a1d9009027b01d17f6e`.
  - Release tagging (`0.1.0`) remains held pending further feature refinement; external gates include GitHub Actions quota/billing limits, physical Windows/Linux desktop UI & active Linux `secret-tool` D-Bus testing, physical iOS device testing, and external IdP/SCIM fleet verification.

### 2026-12-03 — Native OIDC SSO Desktop Flow, Cross-Platform Launcher E2EE Sync & CI Live PG17

- **Native OIDC PKCE Redirects & Desktop SSO (`crates/xcast-server/src/oidc.rs`, `crates/xcast-desktop/src/{oauth,saas,saas_ui,main}.rs`):**
  - `validate_redirect_uri_with_loopback` permits RFC 8252 native literal loopback callbacks (`http://127.0.0.1:<port>/callback`, `http://[::1]:<port>/callback`, non-zero port, no query/credentials/fragment) and XCast app callbacks (`xcast://oauth`, `dev.xcast.xcast:/oauth`) without relaxing SSRF DNS/IP pinning (`validate_oidc_url_with_loopback`) for server-side `oidc_token_endpoint` / `oidc_jwks_uri` fetches.
  - Added browser PKCE `S256` OIDC SSO login in `xcast-desktop` GUI (`Sign in with SSO (OIDC)` -> `account_sso_login`) and CLI (`xcast-desktop sso-login <TEAM_UUID>`), enforcing exact `state` validation and fail-closed `GET /v1/enterprise/policy` checks before saving the server-bound Keychain session.
- **Cross-Platform E2EE Cloud Sync & SSO Client (`crates/xcast-core/src/{cloud_sync,ai_key,lib}.rs`, `crates/xcast-launcher/src/{actions,main}.rs`):**
  - Added `xcast-core::cloud_sync` (`#[cfg(feature = "ai")]`, keeping `xcast-core --no-default-features` unchanged) sharing wire-compatible ChaCha20-Poly1305 E2EE crypto (`Key::remote_id`, `verifier`, `verify`), server-bound session storage, fail-closed managed enterprise policy enforcement, exclusive sync lock (`flock` on Unix, exclusive share-mode file lock on Windows), and bidirectional sync across 10 collections (`quicklinks`, `snippets`, `notes`, `settings`, `ai_commands`, `ai_agents`, `ai_projects`, `mcp_configs`, `window_layouts`, `dictation_styles`).
  - Wired `xcast-launcher` CLI commands (`cloud`, `login`, `sso-login`, `logout`, `sync`, `encryption`) and non-blocking `Sync Now` + 60-second background auto-sync toggles inside `Sync Categories`.
  - **Storage & Platform Boundaries:** Windows protects `saas-session.sec` and `sync-key-<sha256_prefix>.sec` using per-user Windows DPAPI (`CryptProtectData` / `CryptUnprotectData`); Unix hosts without macOS Keychain store secrets in `0o600` files opened with `O_NOFOLLOW` rather than `libsecret`/`kwallet`. All local features remain usable without an account; untrusted extension/script subprocesses retain their existing isolation boundaries.
- **Cross-Client Live PG17 E2E Acceptance & CI (`.github/workflows/ci.yml`, `scripts/acceptance/client-oidc-sync-live.py`):**
  - Added `scripts/acceptance/client-oidc-sync-live.py` verifying live `xcast-desktop` (`RS256`) <-> `xcast-server` (PG17) <-> `xcast-launcher` (`EdDSA`) OIDC PKCE logins, recovery-key export/import, and bidirectional E2EE sync (`Quicklink`, `Snippet`, `Note`) with zero plaintext in PostgreSQL `sync_items` (`CLIENT_OIDC_SYNC_LIVE_OK items=5`).
  - Added `server-live` job (`ubuntu-24.04` + `postgres:17-alpine` service) to `.github/workflows/ci.yml` running `xcast-server` unit tests, Clippy, build, and `scripts/acceptance/r9-r10-r12-server-live.py` (`--self-test` and live PG17).
  - Release tagging (`0.1.0`) remains held pending further feature refinement; physical Windows/Linux live-server desktop UI verification and external third-party IdP/SCIM fleet testing remain external gates.

### 2026-12-03 — Enterprise Server OIDC PKCE/JWKS & SCIM 2.0 Users/Groups

- **Native OIDC PKCE + JWKS SSO (`crates/xcast-server/src/oidc.rs`, `012_enterprise_oidc_states.sql`, `enterprise.rs`):**
  - Added `POST /v1/sso/{team}/oidc/start` and `GET|POST /v1/sso/{team}/oidc/callback` implementing `S256` PKCE (`RFC 7636`), `Cache-Control: no-store` / `Pragma: no-cache`, atomic `DELETE ... RETURNING` one-time `sso_oidc_states` consumption, `enterprise_sso_nonces` replay prevention, verified-domain enforcement, atomic `team_members` upsert rejecting disabled members (`403`), and `sso.oidc_login` audit events without adding Cargo dependencies.
  - Added pure-Rust JWKS verification supporting `RS256` (constant-time EMSA-PKCS1-v1_5 SHA-256 over Montgomery modular exponentiation) and `EdDSA` (`Ed25519` `verify_strict`), rejecting `alg: none`, `HS*`, `crit`, and embedded `jwk`/`jku`/`x5u`/`x5c` headers while validating `kid`, `iss`, `aud`/`azp`, `nonce`, `exp`, `nbf`, `iat`, `sub`, and `email_verified`.
  - Added SSRF protections blocking private, loopback, link-local, CGNAT, mapped-IPv4, 6to4, Teredo, ORCHID, and documentation IP ranges with DNS/IP pinning (`resolve_to_addrs`), redirects disabled, `no_proxy`, `256 KiB` body cap, `10s` timeout, and explicit opt-in `XCAST_ALLOW_INSECURE_OIDC_LOOPBACK=1` for literal loopback test endpoints; `GET /v1/teams/{team}/sso` never exposes `oidc_client_secret`, and `PUT` uses `ClientSecretUpdate` (`Preserve`/`Clear`/`Set`) while clearing stale `sso_oidc_states`.
- **SCIM 2.0 Users Filter/Get & Groups CRUD/PATCH (`crates/xcast-server/src/scim.rs`, `013_enterprise_scim_groups.sql`, `enterprise.rs`):**
  - Added `GET /v1/scim/v2/Users/{id}`, parameterized `filter` (`QueryBuilder` with strict attribute/operator allowlists, `<= 512 B` / `<= 16` clauses) & `startIndex`/`count` pagination on `GET /v1/scim/v2/Users` (RFC 7644 `application/scim+json` envelopes and `Cache-Control: no-store` / `Pragma: no-cache`), and full team-scoped `/v1/scim/v2/Groups` + `/v1/scim/v2/Groups/{id}` CRUD and RFC 7644 `PATCH` (`add`/`remove`/`replace`, `MAX_PATCH_OPERATIONS = 256`, `409 uniqueness`, `FOR KEY SHARE` member validation, team-scoped `scim_group_members` cleanup in `scim_delete_user`, and tamper-evident `scim.group_*` audit logging).
- **Verification (`Cargo.toml` / `Cargo.lock` untouched):**
  - `cargo build --locked -p xcast-server`: exit `0`.
  - `cargo test --locked --workspace --features gpui/runtime_shaders`: **PASS** (`xcast-core` 338 unit + 9 integration, `xcast-desktop` 397, `xcast-launcher` 42 lib + 78 bin, `xcast-server` 33; 0 failed, 0 ignored).
  - `cargo clippy --locked --no-deps --workspace --features gpui/runtime_shaders --all-targets -- -D warnings`: **PASS** (exit `0`).
  - `scripts/acceptance/r9-r10-r12-server-live.py --self-test` (`R9_R10_R12_SELF_TEST_OK migrations=13`) and live Docker PostgreSQL 17 acceptance run (`R9_R10_R12_LIVE_OK audit_events=21`, covering SAML ACS, SCIM 2.0 Users filter/get & Groups CRUD/PATCH + cleanup, OIDC PKCE `RS256` & `EdDSA` with `openssl` JWT signing, secret preservation, replay rejection, unverified domain `403`, disabled member `403`, and verified audit hash chain): **PASS**.
- **Explicit Boundaries & Remaining External Gates:**
  - All local XCast features remain usable without an account; untrusted extension/script subprocesses remain bounded by their existing Node `--permission` / OS sandbox controls.
  - SAML ACS (`/v1/sso/{team}/acs`) still uses the signed HMAC assertion bridge without XML/XML-DSig parsing; SCIM `/Bulk` and RFC 7643 enterprise user extension attributes are not implemented; live external third-party IdP/SCIM fleet validation remains an external gate.

### 2026-12-03 — Cross-Platform CI Merge (`main`) & 6/6 Live macOS GUI Acceptance Pass

- **PR #1 Merged into `main` (`4be1c4e`) with 100% Green Live GitHub Actions:**
  - `CI` (`pull_request` run `47083068304`, `push` run `47083055349`) and `Windows and Linux desktop` (`pull_request` run `47083068108`, `push` run `47083055430`) all passed across `ubuntu-24.04` and `windows-latest`, including Linux X11 AI/emoji/cross-platform/single-instance suites and Windows installer upgrade recovery.
- **Follow-up Fixes on `fix/macos-acceptance-harnesses` (`Cargo.toml` / `Cargo.lock` untouched):**
  - `1a453d9` (`crates/xcast-desktop/src/main.rs`, `crates/xcast-desktop/src/ai_views.rs`): restored Team SaaS AI form routing (`xcast:saas-ai` / `xcast:saas-ai-new` -> `saas_ui::ai_form_models` -> `POST /v1/teams/{team}/ai/chat`) while keeping local account-free BYOK AI (`xcast:ai-commands`, `xcast:quick-ai`, `xcast:ai-chat`) and Settings `Conversations` (`xcast:ai-conversations`) distinct.
  - `e363bdc`..`d8ca762` (`scripts/acceptance/{text-expansion,clipboard-paste-window,action-panel-window,saas-ui-window,private-sync-window,docker-extension}.py`): modernized all 6 legacy macOS GUI acceptance harnesses for R12 and macOS 27.2.1 without weakening assertions.
- **Rust Verification & Signed Standalone Bundles (`1a453d9`):**
  - `cargo test --locked -p xcast-desktop --features gpui/runtime_shaders`: **PASS** (`397 passed; 0 failed; 0 ignored`).
  - `cargo clippy --locked --no-deps --workspace --features gpui/runtime_shaders --all-targets -- -D warnings`: **PASS** (exit `0`, 0 warnings).
  - Standalone debug & release `XCast.app` (`scripts/bundle-macos.sh --standalone --runtime-shaders` and `--release --standalone --runtime-shaders`): both passed `codesign --verify --deep --strict` (exit `0`).
- **6/6 (100%) Live macOS GUI Acceptance Pass (strictly serial, Apple M2 Max / macOS 27.2.1):**
  - `scripts/acceptance/text-expansion.py`: **PASS** (`15/15` checks, including CoreFoundation localized `{date}`/`{time}`, `66.19s`).
  - `scripts/acceptance/clipboard-paste-window.py`: **PASS** (`closeMainWindow=false` & `true`, `61.26s`).
  - `python3.14 scripts/acceptance/action-panel-window.py`: **PASS** (keyboard, mouse 3/3, submenu, scroll, action search, form/choice/empty/diagnostics & footer icon pixel checks, `98.80s`).
  - `scripts/acceptance/saas-ui-window.py --case all`: **PASS** (all 15 routes & OCR across `account`, `teams`, `billing` via `/v1/teams/{team}/entitlements`, and `ai` via `1a453d9`, `91.71s`).
  - `scripts/acceptance/private-sync-window.py`: **PASS** in both `--scheduler-only` (`131.09s`, `retryIntervalSeconds=60.605`, 23 reqs) and full native (`149.47s`, `retryIntervalSeconds=60.859`, 23 reqs) modes against live `target/release/xcast-server` + disposable Docker PostgreSQL 17.
  - `scripts/acceptance/docker-extension.py`: **PASS** (`10/10` checks including permission cancel, disconnect/reconnect, and `DELETE 200` cleanup against live `node extensions/runtime/server.mjs`, `30.28s`).
- **Remaining External Gates:** optional Xcode `MetalToolchain` for AOT Metal shaders (runtime shaders remain supported), macOS Developer ID signing & notarization, physical iOS device / TestFlight testing, and live external IdP / SCIM / MDM fleet validation.

### 2026-12-03 — Live macOS GUI, Standalone Bundle, Headless Desktop↔Server E2E & Runtime Verification

- **Landed E2E, Desktop, Standalone Bundle & Search Fixes (`bbb3505`..`a701965`, `Cargo.toml` / `Cargo.lock` untouched):**
  - `bbb3505` (`crates/xcast-desktop/src/sync.rs`): allowed previously synced secondary devices to import rotated E2EE recovery keys via `store.rotate_encryption_key_pin` after verifying server `config.key_id` and AEAD verifier (keeping non-import operations strictly fail-closed on pin mismatch).
  - `9eb571d` (`crates/xcast-desktop/src/saas.rs`): unified CLI `login` to fetch & validate `GET /v1/enterprise/policy` fail-closed before storing a session (best-effort `DELETE /v1/tokens/current` on rejection), accept optional `XCAST_TOTP_CODE` for 2FA, and clear cached enterprise policy on `logout` or unmanaged login.
  - `a3a7b37` (`extensions/runtime/server.mjs`, `extensions/runtime/server.test.mjs`): canonicalized symlinked extension/data paths via `fs.realpath` for Node `--permission` without weakening isolation, avoided creating `/data` on host root when `XCAST_EXTENSION_DATA_DIR` is unset, and rejected blank `XCAST_EXTENSION_DATA_DIR`.
  - `bb7ca76` (`crates/xcast-desktop/src/main.rs`): allowed non-interactive (`fields.is_empty()`) text expansion outside `Mode::Search` without clobbering active views while keeping interactive argument prompts guarded.
  - `3dafeb8` (`scripts/bundle-macos.sh`): bundled, `otool`/`lipo`-verified, and signed `xcast-native-apple` inside standalone `XCast.app` alongside the other 4 Swift helpers.
  - `a701965` (`crates/xcast-core/src/search.rs`): scoped whole-title Jaro-Winkler fallback to single-token queries (`tokens.len() == 1`), eliminating shared-prefix multi-token false positives (`SaaS Account` vs `SaaS AI` / `SaaS Teams`).
- **Combined Automated Checks & Standalone Release Digests (HEAD `a701965`):**
  - Tests: `cargo test --locked -p xcast-core --all-features` (`338` unit + `9` integration + `4` child-proc passed), `cargo test --locked -p xcast-core --no-default-features` (`288` unit + `9` integration + `4` child-proc passed), `cargo test --locked -p xcast-desktop --features gpui/runtime_shaders` (`396 passed`), and `cd extensions/runtime && node --test` (`13 passed`).
  - Lints: `cargo clippy --locked --no-deps --workspace --features gpui/runtime_shaders --all-targets -- -D warnings` and `cargo clippy --locked --no-deps -p xcast-core --no-default-features --all-targets -- -D warnings` both exited `0` (`0 warnings`).
  - Standalone macOS bundles (`scripts/bundle-macos.sh --release --standalone --runtime-shaders` & `--standalone --runtime-shaders`): both release and debug `XCast.app` bundles (with all 5 Swift helpers including `xcast-native-apple` and bundled `node`) passed `codesign --verify --deep --strict` (exit `0`).
  - Updated release SHA-256 digests (`shasum -a 256`):
    - `96879f382433cb879e4249480c4d5342f065f855be16fd450f63f1463872e55c  target/release/xcast-desktop`
    - `6db59f7b86c6d556867650eeb12ef90c4985d4168f3ac1f47653ffe0c93cb955  target/release/xcast-launcher`
    - `adf9f4f529a0f6363770bacf6fb6acf014910b81d4a3b5eb5188aec50846a194  target/release/xcast-server`
    - `74b58ef963a2f1a570ca35dd1ab70badbdb1ff702a5d7192466a49bb23f110c6  target/release/bundle/XCast.app/Contents/MacOS/xcast-desktop`
- **Live Headless Desktop CLI ↔ `xcast-server` (Docker PG17) + `extensions/runtime` E2E (`13/13` post-fix PASS):**
  - Verified full auth (`register`, `verify-email`, `login`, `account`, `sessions list`), teams, billing, entitlements, and SSE streaming `ai` against live `xcast-server` + disposable PostgreSQL 17 (all 11 migrations applied), two-device E2EE sync (`enc:...` IDs, zero plaintext in Postgres), and team sharing CLI (`publish`, `list`, `import`, `remove`, `sync`).
  - Verified rotated secondary-device `encryption import`: wrong/old recovery keys fail closed (`rc=1`) with offline local edits preserved, while importing the rotated key succeeds (`rc=0`) and syncs bidirectionally without data loss.
  - Verified R12 CLI controls: managed-org (`sync_allowed=false`) `login` writes `enterprise-policy-cache.json` and immediately blocks `sync`, disallowed IP (`403` on `/v1/enterprise/policy`) fails `login` closed without storing a Keychain session or cache, 2FA-enabled accounts require and succeed with `XCAST_TOTP_CODE`, audit logs record SHA-256 hash-chained events, and `logout` clears cached policy so local offline `add-note`/`search` remain account-free.
  - Verified live Node v22 `extensions/runtime/server.mjs` (`docker-demo`, `github-search`, `npm-registry`, plus symlinked `/tmp/...` extension/data dirs under `--permission`): `POST /v1/tools` succeeds (`200`) inside symlinked dirs while denying outside reads/writes/imports (`422`), and `xcast-desktop docker-extensions configure/refresh/list` plus local `extension-add`/`extension-tool`/`extension-run` pass.
- **Live macOS GUI Acceptance & R2–R12 Verification (Apple M2 Max / macOS 27.2.1):**
  - **Passed:** `XCAST_ACCEPTANCE_APP=target/release/bundle/XCast.app python3 scripts/acceptance/standalone-bundle.py` (with signed `xcast-native-apple`), `accessibility-window.py` (`12/12`), `window-management.py` (default & `--sdk`), and `7/7` live R2–R12 AX commands (`Window Layouts`, `Focus`, `Translator`, `Enterprise Policy`, `Private Sync` -> `Sync Categories`, `Floating Notes` 2nd window, `AI Chat` 3rd window).
  - **Verified fixed in live GUI & legacy harness notes:**
    - `text-expansion.py`: `14/15` passed (`bb7ca76` verified fixed on check 11 Unicode `;é猫 ` plus checks 12–14 pause/edit/re-enable; check 15 regex expects legacy ISO `{date}`/`{time}` instead of localized macOS system date/time rendered by `crates/xcast-core/src/date_formats.rs`).
    - `saas-ui-window.py`: `a701965` verified fixed (`SaaS Account` search has zero `SaaS AI`/`SaaS Teams` false matches) and passed `POST /v1/login`, `GET /v1/enterprise/policy`, and register; stopped at legacy `forgot-password` (`tabs=2`) because R12 added a 3rd optional `2FA Code` field to the form.
    - `docker-extension.py`: `6/9` passed against live `extensions/runtime` (`docker-demo`: `0600` settings, discovery, view, permission controls, denied clipboard action, `DELETE 200` teardown); stopped at check 7 modal `osascript` permission-dialog Escape delivery timing.
    - Pre-existing legacy harness gaps on macOS 27.2.1: cold Vision/ANE OCR 8s timeout (`action-panel-window.py`, `private-sync-window.py`), bare Mach-O `input-fixture` single-shot `frontmost_pid()` check (`clipboard-paste-window.py`), and `private-sync-window.py --scheduler-only` Keychain URL origin mismatch / unclosed `sqlite3.connect` FD exhaustion.

### 2026-12-02 — Live Docker PostgreSQL 17, Zero-Warning Polish, iOS XCTest/XCUITest & Live macOS App Verification

- **Live Docker PostgreSQL 17 Server Acceptance (`24020e3`):**
  - Pulled `postgres:17-alpine` via local Kiri Docker (`DOCKER_HOST=unix:///Users/corrin/.kiri/run/docker.sock`) using an ephemeral anonymous `--config` temp dir (leaving `~/.docker/config.json` untouched) and executed `scripts/acceptance/r9-r10-r12-server-live.py` live against PostgreSQL 17 (`R9_R10_R12_LIVE_OK audit_events=10`): all 11 SQL migrations, R9 AI metering/top-up/refunds, R10 sync/teams/key rotation, R12 SSO/TOTP/domain capture/SCIM/IP allowlists, `xcast-server enterprise reset-lockout` CLI break-glass reset, and audit SHA-256 hash chain/prune passed.
  - Updated `scripts/acceptance/r9-r10-r12-server-live.py` (`topup-live-0001` valid idempotency key length and `X-Real-Ip` allowlist positive `200` / negative `403` probes); verified `--self-test` (`R9_R10_R12_SELF_TEST_OK migrations=11`), `cargo test --locked -p xcast-server` (21 passed), and `cargo clippy --locked --no-deps -p xcast-server --all-targets -- -D warnings` (exit `0`).
- **Zero-Warning Rust Workspace Polish (`0070839`, `6acd150`):**
  - Resolved all Clippy and compiler warnings across `xcast-core` and `xcast-desktop`; `cargo clippy --locked --no-deps --workspace --features gpui/runtime_shaders --all-targets -- -D warnings` exits `0` cleanly (confirmed at `6acd150`), and at `0070839` both `cargo clippy --locked --workspace --features gpui/runtime_shaders -- -D warnings` and `cargo clippy --locked --no-deps -p xcast-core --no-default-features --all-targets -- -D warnings` also exited `0`.
  - All Rust tests pass (`xcast-desktop --features gpui/runtime_shaders`: 388 passed after `6acd150`; at `0070839`: `xcast-core --all-features` 337 unit + 9 integration, `xcast-core --no-default-features` 287 unit + 9 integration, `xcast-launcher --features gpui/runtime_shaders` 42 lib + 77 bin, `xcast-server` 21 passed).
  - Updated warning-clean release binary SHA-256 digests (`shasum -a 256`, `Cargo.toml` / `Cargo.lock` untouched):
    - `f36291242a49155fcd16adca92d3b99052a2cc2da6d3a390afc03bae2951af76  target/release/xcast-desktop`
    - `a9ddf66b3d5a163d2dabde199f4ba062a3a387403d83c63e35afe9a7e30622d2  target/release/xcast-launcher`
    - `5bd59f4a969a056512e5cb2ea9cf59e6b23a23cbe27e575134ee52b77b398e59  target/release/xcast-server`
- **iOS Handoff Persistence Fix & Automated Simulator `XCTest` / `XCUITest` (`351bcde`):**
  - Fixed `.onOpenURL` handoff status being overwritten by `reload()` / query changes in `XCastMobileHomeViewModel` / `XCastMobileHomeView` and bound dynamic VoiceOver `.accessibilityLabel(viewModel.statusMessage)` (`xcast.statusMessage`).
  - Added hosted `XCastMobileAppTests` (3 passed) and `XCastMobileAppUITests` (1 passed, verifying launch UI + `xcast://handoff?action=ai_rewrite&text=Polish%20offline%20note` status persistence); `swift test --package-path mobile/ios` (4 passed) and `xcodebuild test` (`XCastMobile` on iOS 27.2 iPhone 18 Pro Simulator `6981776A-3EA9-443E-8C2D-05BC7827B131`) both passed (`** TEST SUCCEEDED **`).
- **Real macOS `XCast.app` Build, Signing, GUI Optimization & Live Acceptance (`52df179`, `6acd150`, `492f8cb`):**
  - Added `--runtime-shaders` to `scripts/bundle-macos.sh` (default behavior unchanged; builds without Xcode's optional `MetalToolchain`), built release & debug `XCast.app`, and verified `codesign --verify --deep --strict` and `plutil -lint` (`OK`).
  - Fixed `scripts/acceptance/performance-ax.swift` (`492f8cb`) to query live `kAXHiddenAttribute` / `kAXFrontmostAttribute` instead of stale `NSRunningApplication` properties without a spinning run loop, and fixed root-search 10k-entry rendering in `xcast-desktop` (`6acd150`: `VISIBLE_ENTRY_WINDOW = 200` row + AX windowing, batched `request_entry_icons` updates, `OnceLock` cache in `resolve_quicklink_icon`).
  - Live macOS GUI 10,000-entry performance (`python3 scripts/acceptance/local-performance.py --gui --binary target/release/bundle/XCast.app/Contents/MacOS/xcast-desktop --samples 5 --check-budget`, `binary_sha256: 30b5db5ae9c5ea319c7b878502c903b0b3998a34d8d93e8718903e8d94b09e21`, built with `--runtime-shaders`, Apple M2 Max / macOS 27.2.1):
    - Cold startup (`fresh_gui_process_to_ax_input_ms`): min `373.28 ms`, median `388.21 ms`, p95 `410.47 ms` (budget `1500.0 ms`, down from `2,851.26 ms`).
    - Warm activation (`warm_activation_ms`, 15 samples): min `30.83 ms`, median `37.12 ms`, p95 `60.77 ms` (budget `250.0 ms`).
    - AX search (`ax_set_to_expected_result_ms`, 10 samples): min `66.34 ms`, median `156.04 ms`, p95 `174.88 ms` (budget `250.0 ms`).
    - Memory & CPU (`rss_kib` / `cpu_ms`): median `157,152 KiB` (`153.47 MiB`), p95/max `159,040 KiB` (`155.31 MiB` vs `512.0 MiB` budget, down from `601.78 MiB`), median `440 ms` CPU -> **`budget_passed: true`**.
  - Verified against updated `XCast.app`: `local-offline.py` (CLI + `--gui` under `/usr/bin/sandbox-exec` denying IP networking, account-free: PASS), `quicklink-json-cli.py` (12 CLI integration checks passed), and `local-performance.py` 10k CLI (`empty_store_cli_startup_ms: 20.61 ms`, `search_cli_process_ms` min `38.96 ms`, median `40.53 ms`, p95 `42.84 ms`, max `43.26 ms`).
  - Prior to `6acd150`, direct CLI CRUD/export/calculator smoke tests and a 3-expression direct AX GUI calculator probe passed against `XCast.app`, while full 400+ case `unit-conversion-macos.py` completed the first 18 cases before timing out on `input` focus during screenshot capture (direct AX evaluated the same expression in 0.4s); those smoke/screenshot runs were not re-run after `6acd150`.
- **Remaining External Gates:**
  - GitHub Actions billing limit (remote GitHub Actions CI runs blocked by repository Actions billing limit).
  - Physical iOS device signing / TestFlight / third-party host-app keyboard testing.
  - Live external IdP/SCIM/MDM fleet (live third-party SSO/SCIM providers and enterprise MDM profile distribution).
  - Optional Xcode `MetalToolchain` component for AOT Metal shader builds (`--runtime-shaders` verified locally instead) and full unattended 400+ case `unit-conversion-macos.py` screenshot run.

### 2026-12-02 — Post-Roadmap Security Hardening & Multi-Target iOS App Project

- **R9–R12 Security & Durability Hardening (`xcast-core`, `xcast-server`, `xcast-desktop`, `r9-r10-r12-server-live.py`):**
  - `xcast-core`: test-gated `XCAST_MANAGED_POLICY_FILE`, intersected multi-org policies via `EnterprisePolicy::merge_all`, enforced semver/SHA-256 extension checks, pure-Rust AI URL/CLI/official-host pinning, clock-rollback and symlink/hardlink protections, and policy checks inside `ai::models()` / `generate_image()`.
  - `xcast-server`: atomic non-destructive TOTP rotation (`pending_secret_base32`), `require_sso` policy honoring, canonical audit hash chains with advisory-locked retention checkpoints, `ConnectInfo`-based IP extraction + rightmost trusted `X-Forwarded-For` + fail-closed allowlists across sync/SaaS/SCIM/sharing, owner RBAC on IdP/domain/SCIM token management, verified-domain enforcement for SSO/SCIM, DNS TXT domain verification (`XCAST_ALLOW_TOKEN_DOMAIN_VERIFY=1` for local live harness), strict RFC 7644 SCIM patch validation, read-only `auditor` enforcement, and token/ownership concurrency fixes.
  - `xcast-desktop`: enforced managed extension/version/SHA-256 and AI policies across `extension.rs` (`run_inner`, `ai_ask`), `remote_extensions.rs`, `saas.rs` (`chat`, `chat_stream`), and `sync.rs`, cleared stale policy caches cleanly on logout/unmanaged login, preserved oversized (`> 1.5 MiB`) AI chats during sync, stopped silencing corrupt `sync-extended-state.json`, and recovered pending key rotations cleanly.
  - `scripts/acceptance/r9-r10-r12-server-live.py`: expanded with Track 4 security checks covering sync key rotation + token re-auth/session introspection, `auditor` RBAC read/write boundaries, non-destructive `pending_secret_base32` TOTP rotation, verified-domain SCIM provisioning + strict RFC 7644 `PATCH` `Operations` validation + token revocation, and advisory-locked audit pruning + SHA-256 chain checkpoints; verified against `xcast-server` handlers/schemas and confirmed locally with `python3 -m py_compile scripts/acceptance/r9-r10-r12-server-live.py` (exit `0`) and `python3 scripts/acceptance/r9-r10-r12-server-live.py --self-test` (`R9_R10_R12_SELF_TEST_OK migrations=11`, exit `0`).
- **Multi-Target iOS Xcode Project & iOS 27.2 Simulator Smoke Test (`mobile/ios/XCastMobile.xcodeproj`):**
  - Added `AppTargets/` (`XCastMobileApp`, `XCastKeyboardExtension` with `RequestsOpenAccess = false`, `XCastShareExtension`, `XCastWidgetsExtension`) and workspace scheme `XCastMobile`, verified with `swift test --package-path mobile/ios` (4 passed) and `xcodebuild -project mobile/ios/XCastMobile.xcodeproj -scheme XCastMobile -sdk iphonesimulator -configuration Debug -destination 'generic/platform=iOS Simulator' CODE_SIGNING_ALLOWED=NO build` (Xcode 27.2 `27B52`, `** BUILD SUCCEEDED **`).
  - Executed iOS 27.2 Simulator launch and deep-link (`xcast://handoff?action=dictation&text=hello%20xcast`) smoke tests on **iPhone 18 Pro** (`6981776A-3EA9-443E-8C2D-05BC7827B131`) and **iPad Pro 11-inch (M5)** (`F102FB83-D1D7-4B8F-9092-5D1707CD0FA6`): installed `XCastMobileApp.app`, launched `com.xcast.mobile` (PIDs `19551` and `21467` confirmed alive after 3s via `launchctl list` with 0 crash logs in `~/Library/Logs/DiagnosticReports`), and triggered `xcrun simctl openurl` (processes remained running after 2s with 0 crash logs; iPhone home and iPad split-view UIs rendered behind the first-time `Open in "XCastMobileApp"?` URL confirmation prompt).
- **Local CI & Release Build Parity (`Cargo.toml` / `Cargo.lock` untouched):**
  - **Node/JS Tests (Node `v22.17.1` / npm `10.9.2`, 281 passed, 0 failed, 0 skipped):** `extensions/bridge` (`npm test` -> `node --test`, 254 passed), `extensions/runtime` (12 passed), `extensions/examples/github-search` (2 passed), `extensions/examples/linear-issues` (3 passed), `extensions/examples/npm-registry` (3 passed), and `browser/chrome` (7 passed); `extensions/examples/docker-demo` has no test scripts/files.
  - **Workspace Clippy (`rustc 1.99.1`):** `cargo clippy --locked --workspace --features gpui/runtime_shaders` exited `0` with 0 errors (`xcast-server` 0 warnings, `xcast-launcher` 0 warnings, `xcast-core` 37 warnings, `xcast-desktop` 304 warnings; `cargo clippy --locked -p xcast-launcher --features gpui/runtime_shaders` also exited `0`).
  - **Release Builds & SHA-256 Digests (`cargo build --locked --release`, `shasum -a 256`):**
    - `xcast-server` (exit `0`, 0 warnings): `659e77a743f340cad2841eb994a4036658016f779e32efe13459bbe5ba206c35  target/release/xcast-server`
    - `xcast-launcher --features gpui/runtime_shaders` (exit `0`, 0 warnings): `cb8084e4e0025d8817854e48426dcefef3c8fe96f0060c16196b84b28e04e5f8  target/release/xcast-launcher`
    - `xcast-desktop --features gpui/runtime_shaders` (exit `0`, 198 compiler warnings): `44a32073e70dde81fc5291e624f18de9fee34c789c2e96227032bfe67cb41773  target/release/xcast-desktop`
- **Remaining External Gates:**
  - Live PostgreSQL / Docker `osxkeychain` (`r9-r10-r12-server-live.py` live server/DB acceptance blocked locally by missing `docker-credential-osxkeychain` and local PostgreSQL).
  - GitHub Actions billing limit (remote GitHub Actions CI runs blocked by repository Actions billing limit).
  - Physical iOS device signing / TestFlight (and third-party host-app keyboard testing).
  - Live desktop GUI / TCC / IdP (interactive desktop GUI/OS/TCC acceptance and live external IdP/SCIM integrations).

### 2026-12-02 — Slice 14 R12: Enterprise Identity, Policy Enforcement & Audit Controls (`TEAM-02`)

Slice 14 completes implementation of roadmap package **R12** (`TEAM-02`) across `xcast-core`, `xcast-server`, `xcast-desktop`, and `xcast-launcher` while keeping `Cargo.toml`/`Cargo.lock` untouched and ensuring personal/unmanaged devices operate unrestricted without an account ([evidence](evidence/2026-12-02-slice14-r12-enterprise-iam-policy-audit/README.md)):

- **Shared Policy & AI/Extension/Sync Boundaries (`xcast-core`, `xcast-desktop`, `xcast-launcher`):** Added `xcast_core::enterprise_policy` (`OrgRole`, `IpCidr`, `EnterprisePolicy`, `PolicySource::{Mdm, ServerCache}`, `ManagedPolicyEnvelope`). Both `xcast-core::ai::run_with_options`, `xcast-desktop::extension::run_inner`, and `xcast-desktop::sync::synchronize_with_categories` enforce active MDM or cached org policy before contacting AI providers, spawning sandboxed extension workers, or syncing data, failing closed on stale cached policies while returning `Ok(None)` on unmanaged personal devices. Added `xcast:enterprise-policy` inspector (`saas_ui::local_managed_policy`, launcher `SubView::EnterprisePolicy`).
- **Enterprise IAM, SSO, Domain Capture, SCIM 2.0, TOTP 2FA & Audit (`xcast-server`):** Added `011_r12_enterprise_iam_policy.sql` and `enterprise.rs` providing pure-Rust RFC 6238 TOTP 2FA with single-use hashed recovery codes (`/v1/account/2fa/*`), SAML/OIDC SSO config & HMAC-SHA256 ACS with replay protection (`/v1/teams/{team}/sso`, `/v1/sso/{team}/acs`), verified domain capture excluding consumer domains (`/v1/teams/{team}/domains`), SCIM 2.0 tokens & `/v1/scim/v2/Users` suspension/deprovisioning immediately revoking `api_tokens`, extended RBAC (`security_admin`, `auditor`), IPv4/IPv6 CIDR allowlists (`XCAST_TRUST_PROXY=1`), break-glass owner/CLI lockout reset (`xcast-server enterprise reset-lockout TEAM_UUID`), and SHA-256 hash-chained `enterprise_audit_log` (`/v1/teams/{team}/audit-logs`, `/prune`).
- **Open External Gates:** Live PostgreSQL multi-org migration runs, live external IdP/SCIM integrations, MDM profile distribution on managed OS fleets, and live interactive GUI acceptance remain external environment gates.

### 2026-12-02 — Slice 13 R11: iOS/iPadOS Core, Swift 6 Client & System Surfaces (`MOB-01`–`MOB-03`)

Slice 13 implements the shared Rust mobile core (`xcast-core::mobile`) and standalone Swift 6 `XCastMobile` package (`mobile/ios/`, deployment target `iOS 18.0+`) covering `MOB-01`–`MOB-03` while leaving `Cargo.toml`/`Cargo.lock` untouched and keeping all local mobile workflows 100% account-free ([evidence](evidence/2026-12-02-slice13-r11-ios-ipados-client-surfaces/README.md)):

- **Mobile Home, Unified Search & Boundary Disclosures (`MOB-01`):** Added `xcast_core::mobile` + `XCastMobileStore` + `XCastMobileHomeView` (adaptive iPad `NavigationSplitView` / iPhone `NavigationStack`, hardware keyboard shortcuts `⌘R`/`⌘⇧P`, VoiceOver labels, pinned Notes/Snippets/Quicklinks, AI chat/agent/project views, and `https://`-only Remote MCP validation rejecting `stdio` and desktop AI Extensions cleanly).
- **Interoperable E2EE Wire Crypto:** Implemented `XCastSyncCrypto` (`CryptoKit` ChaCha20-Poly1305 AEAD & HMAC-SHA256) verified byte-for-byte against `crates/xcast-desktop/src/crypto.rs` (`cross_platform_ios_crypto_vector_matches_spec`).
- **System Keyboard Extension & App Handoff (`MOB-02`):** Implemented `KeyboardSurfacePolicy` / `KeyboardTextEngine` / `XCastKeyboardViewController` with swipe candidate decoding, prefix suggestions, offline snippet expansion, automatic disablement of snippets/AI/dictation/suggestions/learning when `isSecureTextEntry == true`, offline local operation when `hasFullAccess == false`, and validated `xcast://handoff` URLs for dictation/AI rewrite.
- **Share Extension, Widgets, Control Center & App Intents (`MOB-03`):** Implemented `XCastShareExtensionProcessor` (rejecting `file://`/`javascript:` URLs), `XCastHomeWidget`, iOS 18 `XCastQuickSearchControl` (`ControlWidget`), and `AppIntents` / `XCastAppShortcuts` (Quick Search, New Note, Ask AI, Dictation, Action Button) sharing `group.com.xcast.shared`.
- **Open Gates:** Physical iPhone/iPad runs, third-party host-app keyboard testing, signed Xcode multi-target app/extension packaging, and TestFlight release verification remain external device/Xcode acceptance gates; `R12` remains after this slice.

### 2026-12-02 — Slice 12 R10: Category-Selectable E2EE Cloud Sync, Device/Key Lifecycle & Expanded Team Sharing

Slice 12 implements **R10** (`SYNC-01`–`SYNC-03`, `TEAM-01`, `TEAM-03`) across `xcast-core`, `xcast-server`, `xcast-desktop`, and `xcast-launcher` while keeping local features and BYOK AI 100% account-free and leaving `Cargo.toml`/`Cargo.lock` unchanged ([evidence](evidence/2026-12-02-slice12-r10-cloud-sync-device-lifecycle-team-sharing/README.md)):

- **Category-Selectable E2EE Sync & Redaction (`SYNC-01`, `SYNC-02`):** Added `xcast_core::sync_config` (`SYNC_COLLECTIONS` covering `settings`, `quicklinks`, `snippets`, `notes`, `note_assets`, `ai_commands`, `ai_agents`, `ai_projects`, `ai_chats`, `mcp_configs`, `themes`, `window_layouts`, `dictation_styles`), `SyncCategorySettings` (`sync-categories.json` with core 4 enabled by default and newer 9 opt-in), and `DEVICE_LOCAL_EXCLUSIONS` keeping hotkeys/window bounds, usage counts, API keys/Keychain/MCP OAuth tokens, clipboard history, and local scripts device-local. `xcast-desktop::sync` encrypts all enabled collections under ChaCha20-Poly1305 AEAD, enforces `5 MiB` + SHA-256/filename safety on `note_assets`, strips `env`/`headers` secrets from `mcp_configs` on upload while preserving local credentials on download, and validates `schema_version <= 1`. `xcast-launcher` adds `xcast:sync-categories` (`SubView::SyncCategories`) for offline category management.
- **Key Rotation, Device Management, Remote Wipe & Account Switch (`SYNC-02`, `SYNC-03`):** Added `Store::rotate_encryption_key_pin` and `Store::reset_sync_state` in `xcast-core`; added migration `010_r10_sync_and_teams.sql`, per-collection payload limits, `PATCH /v1/sessions/{id}` (`rename_session`), `POST /v1/sync-encryption/rotate` (atomic full-snapshot re-encryption verifying `old_key_id` and item revisions), and `DELETE /v1/sync` (`wipe_sync`) in `xcast-server`; wired **Sync Categories…**, **Rotate Recovery Key…**, **Wipe Cloud Sync Data…**, and **Reset Local Sync Binding** in `xcast-desktop`.
- **Expanded Team Sharing, Invitations & Ownership (`TEAM-01`, `TEAM-03`):** Added `team_invitations` and `team_shared_assets` (`ai_command`, `ai_agent`, `dictation_style`, `private_extension` with strict allow-list validation, secret field rejection, and `https://`/`/v1/store/` URL checks) in `xcast-server`, token-hashed email invitations (`POST/GET/DELETE /v1/teams/{team}/invitations`, `POST /v1/invitations/accept`), `POST /v1/teams/{team}/transfer-ownership`, free-plan shared-asset cap (`10`) + Pro-gated `privateExtensions`, and desktop UI views for publishing/importing shared AI assets, inviting/revoking members, and transferring team ownership. Shared Skills remains excluded as Raycast "Coming Soon".
- **Open Gates:** Live PostgreSQL multi-device/mixed-version soak testing, live macOS Keychain interactive rotation prompts, and live multi-OS GUI acceptance remain open; `R11` and `R12` remain after this slice.

### 2026-12-02 — Slice 11 R9: Independent Extensions, Portable Script Commands, Curated Integrations & Hosted AI Metering

Slice 11 implements **R9** (`EXT-01`–`EXT-04`, `AI-05`/`AI-22` extension AI bridge, and `AI-10`) while keeping all local features and BYOK AI 100% usable without an account ([evidence](evidence/2026-12-02-slice11-r9-extensions-scripts-integrations-ai-metering/README.md)):

- **Portable Script Commands (`EXT-03`):** Added `xcast_core::script_commands` (`parse_script`, `register_folder`, `rescan_all_folders`, `remove_folder`, `load_script`, `run_portable_script`, `run_portable_script_with_storage`) and wired `xcast:scripts`, `SubView::Scripts`, `ScriptDialog`, and `EntryKind::ScriptCommand` launching into `xcast-launcher`. macOS `xcast-desktop` keeps `/usr/bin/sandbox-exec` (Seatbelt) and accepts `@raycast.platform = all`; `xcast-launcher` uses env sanitization, `0o700` per-script storage, explicit `@raycast.needsConfirmation` prompting, 1 MiB output caps, and timeout/cancellation `kill`.
- **Docker SDK Runtime Tools, Menu-Bar Lifecycle & Extension AI Tools (`EXT-01`, `EXT-02`, `EXT-04`, `AI-05`, `AI-22`):** `extensions/runtime/server.mjs` exposes `tools` on `GET /v1/extensions` and implements `POST /v1/tools` under Node `--permission` with unconditional denial of headless `host_call` and `tool_confirmation`. `xcast-desktop` (`remote_extensions.rs`, `main.rs`) adds `Client::invoke_tool`, `start_remote_menu_session` with interval refresh & zero session leaks, and opt-in `Ext Tools` (`allow_extension_tools = false` default) in Floating AI Chat. `extensions/sdk/index.d.ts` documents `MenuBarExtra`, `ToolDefinition`, `CommandInterval`, `XCastPermission`, and `XCastOAuthProvider`.
- **Curated First-Party Integrations (`EXT-01`, `EXT-02`):** Enhanced account-free `github-search` with `search-repos` AI tool; added account-free `npm-registry` (`search` view, 5m `status` menu bar, `lookup-package` AI tool) and preference-keyed `linear-issues` (`search` view, `search-issues` AI tool with redacted errors and `https://linear.app/` URL validation).
- **Optional Hosted AI Metering (`AI-10`):** Added SQL migration `009_ai_metering.sql`, `xcast-server` `Idempotency-Key` request dedup, quota -> prepaid credits -> monthly spending-cap charging, atomic upstream-failure/non-SSE refund, `/v1/teams/{team}/ai/{topup,spending-limit,ledger}`, enriched entitlements, and `xcast-desktop` SaaS UI (`AI credits`, `Monthly AI spend`, `AI spending limit`, ledger viewer).
- **Localization & Automated Checks:** Merged 35 `[zh-CN, zh-TW, ja]` entries into `messages.json` (`2,072` total, verified across 79 files). Passed with `Cargo.toml`/`Cargo.lock` untouched: Node (`extensions/runtime` + 3 examples + `browser/chrome`, 27 passed), `xcast-core --all-features` (333 passed), `xcast-server` (12 passed), `xcast-launcher --no-default-features` (42 passed), `xcast-launcher --features gpui/runtime_shaders` (117 passed), and `xcast-desktop --features gpui/runtime_shaders` (379 passed). Live Docker Desktop daemon runs, live PostgreSQL migrations/integration, and live multi-OS GUI acceptance remain open gates.

### 2026-12-02 — Slice 10 R7 Completion: Multimodal Input, Host Tools & Citations, CLI Providers, Dictation, MCP OAuth PKCE & Multi-Client Browser Bridge

Slice 10 completes remaining local/desktop **R7** scope across `xcast-core`, `browser/chrome`, `xcast-desktop`, and `xcast-launcher` while keeping local features account-free ([evidence](evidence/2026-12-02-slice10-r7-multimodal-dictation-browser-cli/README.md)):

- **Multimodal PDF/Image Context & Generated Visuals (`AI-04`, `AI-21`):** `xcast-core::ai_attach` adds magic-byte image attachments (`PNG`/`JPEG`/`WebP`/`GIF`, `5 MiB`/file, max `4`/turn, `10 MiB` total) and pure-Rust `FlateDecode` PDF text extraction (`2 MiB`/stream and `16 MiB` total zip-bomb limits), with verified regular-file `PDFKit` fallback on macOS (`xcast-native-apple pdf-text`), interactive `/usr/sbin/screencapture -i -x` capture (`screen-capture`), Anthropic/OpenAI multimodal payload conversion, and OpenAI-compatible `generate_image` / `save_generated_image` (`xcast:generate-image`).
- **Host Tool Dispatch, Verified Citations & Memory Candidates (`AI-09`, `AI-16`, `AI-22`, `AI-23`):** Added opt-in `HostToolSpec`/`HostToolExecutor` on `RunOptions`, opt-in desktop tool toggles (`Browser`, `Contacts`, `Voice Tools` defaulting `false`), deterministic `extract_verified_citations` (`Verified` vs `Unverified` source checking), and secret-filtering `extract_memory_candidates` with one-click `Save Memory` / `Dismiss` controls across `xcast-desktop` and `xcast-launcher` (`AiState` & `PopoutAiChatWindow`).
- **Official CLI Subscription Adapters (`AI-24`):** Added non-shell `claude-cli` and `codex-cli` adapters (`ai_cli_providers.rs`), local `--version` discovery (`xcast:cli-providers`), validated `--model` flags, and preset profiles (`cli://claude`, `cli://codex`) without cookie/credential scraping.
- **Dictation (`AI-08`), MCP OAuth PKCE (`AI-15`) & Multi-Client Browser Bridge (`AI-09`):** Added `xcast-core::dictation` (`Default`/`Clean`/`Email`/`Note`/`CodeComment` styles, offline & AI cleanup, `0o600` 100-entry history, `xcast:dictate`) + macOS `Speech`/`AVAudioEngine` `dictate-once`, `mcp.rs` `S256` PKCE + `0o600` token store + auto Bearer injection, Chrome extension `open_tab`/`focus_tab`/`search_history`/`search_bookmarks`, and `browser_bridge.rs` multi-client registry with active selection and disconnect failover.
- **Localization & Automated Checks:** Merged 95 `[zh-CN, zh-TW, ja]` entries into `messages.json` (`2,037` total, placeholder-verified). All automated checks passed with `Cargo.toml`/`Cargo.lock` untouched: `browser/chrome` (7 passed), `xcast-core --all-features` (331 passed), `xcast-launcher --no-default-features` (42 passed), `xcast-launcher --features gpui/runtime_shaders` (116 passed), `xcast-desktop --features gpui/runtime_shaders` (377 passed), `clippy`, and `cargo check`. Live OS microphone/screencapture/TCC/GUI sessions and live external CLI/OAuth/image endpoints remain open acceptance gates.

### 2026-12-02 — Slice 9 P1 utilities, online calculator, rich snippets, cross-platform window management & pop-out windows (partial R2/R3/R4/R5/R8)

Slice 9 expands R2, R3, R4, R5, and R8 parity across `xcast-core`, `xcast-desktop`, and `xcast-launcher` while keeping all local features account-free ([evidence](evidence/2026-12-02-slice9-p1-utilities-online-calc-windows/README.md)):

- **Shared `xcast-core` engines:** Added `translator` (12 languages, 16 KiB prompt cap, `0o600` 100-entry history), `quicklink_library` (16 presets with idempotent installation), `auto_quit` (`auto-quit.json`, protected OS/XCast exemptions, `1..=1440` min idle tracker), scheduled backups (`BackupScheduleConfig`, atomic `0o600` JSON exports with `1..=30` retention), `SnippetFormat` (`Plain`/`Markdown`/`Html`, SQLite storage, sanitized `render_snippet_html`, bounded depth-8/128 KiB nested `{snippet}` expansion), shared `currency`, opt-in `calculator_online` (`OnlineCalculatorSettings.enabled = false` default; weather/forecast, geometric vs OSRM route distance, flight endpoints via SSRF-pinned HTTPS), and shared `window_layouts` (`WindowPreset`, `WindowLayout`, `WindowGaps`, `WindowUndoHistory`).
- **macOS `xcast-desktop`:** Compiled `xcast-native-apple` Swift 6 helper for TCC-gated Contacts search/create, Calendar upcoming/create, Vision OCR on screenshots/clipboard PNGs (`0o600` temp file with RAII cleanup), and AVFoundation camera listing/preferences; added `/usr/bin/hidutil` Hyper Key config (`xcast:hyper-key`), Auto Quit (`xcast:auto-quit`, 30s tick), Translator (`xcast:translate`), Quicklink Library/from tab, Scheduled Backups (`xcast:backup-schedule`, 300s tick), Online Calculator opt-in UI (`xcast:online-calculator`), Snippet HTML copy/nesting, closed-app launching in window layouts, and system media/eject/Wi-Fi/DND commands.
- **Cross-platform `xcast-launcher`:** Added Win32 (`EnumWindows`/`SetWindowPos`) and Linux X11 (`wmctrl`/`xdotool`, honest Wayland fallback) window switcher/layouts/21 presets/restore, `KeepAwakeGuard` (Win32 `SetThreadExecutionState`, Linux `systemd-inhibit`, macOS `caffeinate`), Focus 5s non-destructive distraction window minimizer, Auto Quit 30s tracker, shared `Currency` + opt-in offline-guarded `OnlineCalculatorSettings`, `TranslatorDialog`, Rich Snippet format toggle + nested expansion, AI streaming follow-up queue (max 8) + Edit & Resend, and standalone GPUI Pop-Out Notes (`PopoutNotesWindow`) & Pop-Out AI Chat (`PopoutAiChatWindow`) windows via `cx.open_window`.
- **Localization & Automated Checks:** Merged 197 `[zh-CN, zh-TW, ja]` keys into `crates/xcast-desktop/locales/messages.json` (`1,942` total, placeholder-verified). All automated checks passed with `Cargo.toml`/`Cargo.lock` untouched: `node --test browser/chrome/service-worker.test.mjs` (6 passed), `xcast-core --all-features` (314 unit + 9 integration = 323 passed), `xcast-launcher --no-default-features` (42 passed), `xcast-launcher --features gpui/runtime_shaders` (42 lib + 73 bin = 115 passed), `xcast-desktop --features gpui/runtime_shaders` (375 passed), plus `cargo clippy` and `cargo check` exits 0. Live macOS TCC/AX/GUI sessions, live Windows/Linux GUI runtime sessions, and live external online-calculator/translator endpoints remain open acceptance gates.

The [feature-by-feature audit](raycast-feature-audit-2026-11-14.md) compares
Raycast macOS/Windows 2.12 and iOS/iPadOS 1.5.4 with XCast's source and recorded
evidence. The [R1–R12 roadmap](roadmap.md) defines current priorities and closure
gates. These supersede older parity/completion summaries below, preserving their
dated evidence. The initial audit used documentation and source review; later
bounded native checks are linked per workflow. Windows reference availability
conflicts and unverified workflows are explicit.

### 2026-11-15 — Reciprocal, division and power arithmetic (in progress R4)

The integrated dimensional follow-up supersedes the prior fixture exclusions for its measured cases: all 47 original power cases, all 29 [typed power arithmetic](evidence/2026-11-15-r4-typed-power-arithmetic/README.md) cases, all 26 [reciprocal follow-up](evidence/2026-11-15-r4-reciprocal-followup/README.md) and 57 original reciprocal cases, all 91 composition controls, all 21 power-composition cases including outer addition, and all 19 combined-length cases match both routes. The [division](evidence/2026-11-15-r4-division-followup/README.md) reference compares 19/20 review cases and 5/10 extra controls; six grouped or mixed-operation cases remain excluded. The [speed-power](evidence/2026-11-15-r4-speed-power-reference/README.md) slice selects 13 native controls rather than the full corpus. Two signed-exponent boundary panics were fixed with no-panic tests. Broader compound powers, repeated division and dimensional composition remain open. These finite en-US engine observations do not establish overall parity. macOS passed 262 core unit and nine integration tests, core and desktop release builds (desktop SHA-256 `c717d1edaf4348caffd1ec98e879d4537eae825af5e58e05fef61eef91980170`); Linux ARM64 passed 260 core unit, nine integration, 36 launcher library and 62 launcher binary tests and its release build (SHA-256 `ee615990e558aced6b23a0655730a12c83762a91126306866f7d95df8dd255bb`). macOS GUI acceptance passed 348 positive, 59 absence and two app-routing checks with exit 0 and no retries, producing 348 PNG and 410 JSON artifacts ([validation](evidence/2026-11-15-r4-typed-power-arithmetic/validation/validation.json)). Clipboard was not accessed and native Windows remains open.

### 2026-11-15 — Composition and non-meter powers (in progress R4)

The bounded follow-up integrates [composition](evidence/2026-11-15-r4-composition-followup/README.md), [non-meter powers](evidence/2026-11-15-r4-nonmeter-powers/README.md), [hour powers](evidence/2026-11-15-r4-hour-powers/README.md) and [combined length powers](evidence/2026-11-15-r4-combined-length-powers/README.md). Both routes match 91 composition controls, the earlier area corpus 62/62 and cancellation controls 20/20, 49 selected non-meter power matrix cases and 56 controls, and 73 hour-power cases. Combined length powers match 17/19, and the earlier precision fixture now matches 6/6, including `m⁹`. Five original non-meter power exclusions and the three hour-precedence exclusions are removed. Eight original power gaps, two outer-addition composition cases, three reciprocal forms, the two excluded combined-length cases, and broader exponent and boundary behavior remain open. These bounded en-US engine comparisons do not establish full parity. macOS passed 255 core unit and nine integration tests, the core build and desktop release build (SHA-256 `fe305667bbad91bb3ce8a27484405f133a90fe4570ca0db297835d09573717a0`); Linux ARM64 passed 253 core unit, nine integration, 36 launcher library and 62 launcher binary tests and its release build (SHA-256 `3391aa52bd7d23ded1337db3accd0f2603e5e185c97b36462a7c59e268c4f973`). macOS GUI acceptance passed 326 positive, 59 absence and two app-routing checks with exit 0 and no retries, producing 326 PNG and 388 JSON artifacts ([validation](evidence/2026-11-15-r4-composition-followup/validation/validation.json)). Clipboard was not accessed and native Windows remains open.

### 2026-11-15 — Area aliases and cancellation (partial R4)

The subsequent [area alias and cancellation slice](evidence/2026-11-15-area-alias-reference/README.md) adds measured area aliases and function/scalar handling, `in²`, area multiplication/division by length in base meters, mixed-length stage canonicalization, scalar and ungrouped quantity chains, grouped length ratios, and foot/feet output. Both shared routes match 61/62 area and feet cases and 19/20 cancellation controls, including native error absences. A unit ratio followed by addition and repeated division remain unsupported. The integrated source passed macOS all-features core tests (251 unit and nine integration functions), the core build and desktop release build; Linux ARM64 passed 249 core unit, nine integration, 36 launcher library and 62 launcher binary tests and its release build. The desktop and Linux release SHA-256 values are `5c6ebc1dcb40c3a036a073c61fd02100800f22231f2c2cc1eedbb21915ccb563` and `9382a2e9c39625c09bbfa4b69c514db108a2f9049ee0f5e9d5c80f1e4db6a142`, respectively; the prior pre-review GUI run was interrupted with exit 130 and is not an acceptance pass. Fresh macOS GUI validation passed 310 positive, 59 absence and two app-routing checks with no retries, producing 310 PNG and 372 JSON artifacts ([validation](evidence/2026-11-15-dimensional-chain-reference/validation/validation.json)); clipboard was not accessed and native Windows remains open. These finite engine comparisons do not establish full fidelity.

### 2026-11-15 — Reciprocal, powers and chains (partial R4)

The reciprocal, unit-power, trailing-plus and chained-expression slice matches 92/92 original dimensional grammar cases and 64/64 addition cases on both shared routes. The bounded [power](evidence/2026-11-15-r4-unit-power-reference/README.md) fixtures contain 47 and 21 cases with 16 excluded; the [reciprocal](evidence/2026-11-15-r4-reciprocal-reference/README.md) fixture has 57 records with three excluded; the chain fixtures have 25 and six cases with one `m9` case excluded. The [power boundaries](evidence/2026-11-15-r4-unit-power-boundaries/README.md) contain 23 cases, grouped scalar exponents 16, and composition 21 with 19 covered. The [trailing-plus](evidence/2026-11-15-r4-trailing-plus-reference/README.md) implementation is limited to one top-level `+` after a successfully parsed unit quantity. The integrated GUI acceptance is recorded in the subsequent area and cancellation slice. These bounded en-US native-engine observations do not establish general grammar or product parity. Clipboard was not accessed. Next, extend remaining power and composition grammar, then area arithmetic, locale and preference behavior, native copy, native Windows verification, dates, and online services. Native Windows remains open by user choice.

### 2026-11-15 — Aliases, meter default and ordinary formatting (partial R4)

The latest bounded native-engine comparisons cover [compound aliases](evidence/2026-11-15-r4-compound-aliases/README.md), [meter defaults](evidence/2026-11-15-r4-meter-default/README.md), [ordinary formatting](evidence/2026-11-15-r4-ordinary-format-reference/README.md), and [square centimeters](evidence/2026-11-15-r4-square-centimeter-reference/README.md). All 16 alias cases match both shared routes, improving the addition corpus to 63/64; the malformed trailing-plus case remains unsupported. The original dimensional corpus now has 69 matches and 23 unsupported cases. All 25 square-centimeter reference cases match, including the measured `cm²` to `mm²` conversion; broader square-millimeter aliases and area grammar remain unverified.

The meter reference comprises 35 native-engine rows across five locales, but XCast implements only the measured en-US default for `m`, `meter`, and `meters` as the first unit, with optional centimeters second. This resolves the previously documented `1 M` difference within that scope, and the original science corpus now matches 90/90. The reference invokes `Calculator({locale})` without the app's locale profile, preferences, OS settings or rates; preference and OS dependence and other locale output remain unverified. The selected ordinary-format cases match 25/25, bringing the format corpus to 62/62. This covers selected evaluated single-unit expressions and explicit conversions; standalone literals, compound time and currency have separate behavior. Clipboard was not accessed. macOS passed 238 core unit and nine integration tests and core and desktop release builds; Linux passed 236 core unit, nine integration, 36 launcher library and 62 launcher binary tests and its release build. macOS GUI validation passed 271 positive, 50 absence and two app-routing fixture checks with no retries, producing 271 screenshots and 324 JSON artifacts ([validation](evidence/2026-11-15-r4-meter-default/validation/validation.json)). Native Windows verification remains open.

### 2026-11-15 — Compound addition and formatting (partial R4)

The compound addition and formatter follow-up ([addition](evidence/2026-11-15-r4-compound-addition-reference/README.md), [format](evidence/2026-11-15-r4-compound-format-reference/README.md), and [large boundaries](evidence/2026-11-15-r4-specialized-large-boundaries/README.md)) adjusts
ordinary-time lookup so it no longer rejects valid compound sums. The original 92-record corpus
now has 66 matches and 26 unsupported cases; all 18 added slash and list-function
cases match. The 64-record addition corpus has 55 matches and nine unsupported
cases, including 11 native errors represented as absence. The 62-record format
corpus has 49 matches, 11 unsupported cases and two known differences: the
`km/hour` label and ordinary `m` formatting. All 32 specialized large-boundary
records match. Specialized values below `1e-6` use scientific notation; T/P
formatting covers through 100P (absolute `1e17`, inclusive), with larger output
using scientific notation. Ordinary money formatting is unchanged. macOS passed 235 core unit and eight integration tests; Linux passed 233 core unit, eight integration, 36 launcher library and 62 launcher binary tests. Core tests and release builds passed. macOS GUI acceptance passed 253 positive, 48 absence and two app-routing checks with 253 screenshots, no retries and an exact binary hash; see [validation](evidence/2026-11-15-r4-compound-format-reference/validation/validation.json). The `1 M` default discrepancy and native Windows gate
remain open; these bounded results do not establish complete fidelity.

### 2026-11-15 — Scalar compound grammar (partial R4)

The [dimensional grammar slice](evidence/2026-11-15-r4-dimensional-grammar/README.md) extends bounded scalar
compound-unit parsing. The original 92-record native corpus improved from 40 to
61 matches; 31 known native successes remain unsupported and eight native
errors remain absent as results. All 18 added compact/spaced slash and
compound/ordinary `sum`, `avg`, `min` and `round` cases match both shared routes.
macOS passed 232 core and 8 integration tests and core/desktop release builds; Linux passed 230 core and 8 integration, 36 launcher library and 62 launcher binary tests and the release build. The first full macOS GUI attempt hit an AX input timeout after 241 positive and 14 absence checks; a targeted rerun passed three absence and two app-routing checks. The subsequent full rerun passed 241 positive, 45 absence and two app-routing checks without retries ([validation record](evidence/2026-11-15-r4-dimensional-grammar/validation/validation.json)). Native Windows verification remains open. Broader dimensional grammar and the previously documented `1 M` default-unit difference remain open.

### 2026-11-15 — Science semantics follow-up (partial R4)

The [science semantics slice](evidence/2026-11-15-r4-science-semantics/README.md)
supersedes the preceding slice's five measured concentration cases and three
hydrate/trailing-text exclusions. It distinguishes concentration labels with
rational factors; the measured slash form `mol/L` has a special 0.001 factor
relative to ordinary mol per L. Molar-mass parsing ignores the measured delimiter
suffix, while amount formulas remain strict. All 194 prior records match on both shared routes, including 14 handled outside
the science module. Of 90 new native records, 89 match;
`1 M` remains a known ordinary-unit default difference: the native engine returns
`3 feet 3.3700787402 inches`, while XCast returns `1 m`. Installed Raycast
2.12.1 displays that same result for `1 M` and `1 m`; `1 m to ft` displays
`3.280839895 feet` ([GUI captures](evidence/2026-11-15-r4-science-semantics/gui-reference/uppercase.json), [lowercase](evidence/2026-11-15-r4-science-semantics/gui-reference/lowercase.json) and [explicit conversion](evidence/2026-11-15-r4-science-semantics/gui-reference/explicit.json)). Unit preference dependence remains unverified. See the linked slice for
validation and scope. General concentration and formula grammar, precision,
locales, copy behavior and platform acceptance remain open.

### 2026-11-15 — Music, chemistry and dimensional boundaries (partial R4)

The [music/chemistry slice](evidence/2026-11-15-r4-music-chemistry-slice/README.md)
adds all 118 measured elemental weights, bounded grouped formulas and selected
mass/mol conversions, natural and flat note-to-Hz and Hz-to-note conversions,
and simple Hz/kHz and mol/mmol conversions. Two dimensional boundary closures
extend shared-route comparisons to 69 native records, including the original 67.
The music/chemistry fixture has 194 records: 172 compared, 19 unsupported and
three excluded hydrate or trailing-text cases. Validation and its scope are
recorded in the linked slice as available.

Concentrations, broader formula and unit grammar, numerical precision, locales,
copy behavior and platform acceptance remain open. These bounded observations
are not complete calculator parity. Local features remain usable without an account.

### 2026-11-15 — Pace and data conversions (partial R4)

The [pace/data slice](evidence/2026-11-15-r4-rates-slice/README.md) adds measured
pace-to-speed, pace-to-pace, decimal/binary data-size and data-rate conversions
using exact rational factors. Examples include `5 min/km to km/h` → `12 km/h`,
`100 Mbps to MB/s` → `12.5 MB/s` and `1 GB to MiB` → `953.6743164063 MiB`.
Measured case-sensitive aliases are preserved. Speed-to-pace and zero-pace
conversion reject, following the native reference rather than assuming symmetry.

Shared routing checks all 39 records with and without `=`, alongside the 67
dimensional records. This remains a scalar, measured-alias implementation;
broader rate arithmetic, music, chemistry, native copy, locale and platform gates
remain open. Final platform evidence is shared with the implicit/factorial slice.

### 2026-11-15 — Dimensional quantities (partial R4)

The [dimensional slice](evidence/2026-11-15-r4-specialized-dimensional-slice/README.md)
adds measured speed, area, volume, density, acceleration, force, energy, power
and pressure aliases with exact rational conversion factors. Supported two-quantity
arithmetic checks dimensions and handles measured multiplication/division results.
The shared route also now reaches existing ordinary quantity arithmetic:
`1h+1s` → `1 hour 1 s`, `1m+1ft` → `1.3048 m`, `1kg-1g` → `0.999 kg`.
Signs between quantities select arithmetic rather than a compound literal.

The shared-route test checks 67 native records, with and without explicit `=`;
three of those are ordinary-unit boundary observations. Native error descriptions
are represented as absence of a result, not matching error text. The parser is
bounded to measured aliases and at most two quantities; general dimensional
expression grammar, music, chemistry, locale and copied values remain
open. Final platform evidence is shared with the implicit/factorial slice.

### 2026-11-15 — Implicit multiplication and factorial (partial R4)

The [implicit/factorial slice](evidence/2026-11-15-r4-implicit-factorial/README.md)
adds measured adjacency/power precedence, percentage propagation, exact small
integer factorials and sampled fractional/extended/infinite results. It shares
Root Search, history and opt-in AI calculator routing. Legacy inequality and
quoted exclamation marks preserve their existing behavior. Linked records retain
native responses, exclusions, source/build hashes and final validation.

This supersedes the implicit-multiplication/factorial gaps in the earlier slices
below for the measured cases only. Four ambiguous engine cases still lack
launcher evidence. Native copy, complete locales, specialized-unit completion
and platform gates remain open; these results do not establish 100% fidelity.

### 2026-11-15 — Comma numbers and function lists (partial R4)

The [comma grammar slice](evidence/2026-11-15-r4-commas/README.md) distinguishes
numeric grouping and decimal commas from function-list separators. Unary
functions accept numeric commas, list functions retain separators, and nested
parentheses restore numeric context. Normalization runs before shared calculator
routing, including saved history and the permission-gated AI tool; expression
identity and subtitles preserve the input. Known native function calls accept
measured case variants; quoted and unknown/namespaced legacy calls retain their
existing grammar.

The 79-case native-engine corpus adds 62 displayed results and 17 rejections to
the earlier 454 comparisons. It uses XCast's explicit `=` entry for bare numeric
literals. Separate native GUI observations establish sampled bare decimal-comma
results and absence of Calculator rows for grouped integer searches. XCast keeps
its explicit calculator entry for grouped literals; this is local behavior,
not a Raycast GUI claim. Linked evidence records builds, tests and GUI acceptance.

Implicit multiplication, factorial, specialized units, native copy semantics,
complete locales and platform gates remain open. Local calculations require no
account; extension permission boundaries are unchanged. These bounded checks do
not establish 100% calculator or product fidelity.

### 2026-11-15 — Expanded functions and constants (partial R4)

The [expanded function slice](evidence/2026-11-15-r4-functions-expanded/README.md)
adds tangent, inverse trigonometric functions, hyperbolic/inverse hyperbolic
functions, exponent, `log10`/`log2` and cube root. Inverse trigonometric results
retain `rad`, including measured base operands, addition in either order and
degree conversion. Explicit numeric-base conversion removes the angle unit.
`e`, `tau`, `phi`, `pi` and `π` are supported in explicit compound expressions,
including mixed-base arithmetic. Function-specific unit acceptance and domain
rejections follow the measured native cases.

The 92-case expanded corpus retains 57 displayed results and 35 errors from the
[offline function reference](evidence/2026-11-15-r4-function-matrix-reference/README.md)
and independent combination review. The earlier 362-case numeric corpus remains
enabled. Thirteen [native Raycast GUI observations](evidence/2026-11-15-r4-function-matrix-reference/gui-README.md)
separately establish displayed examples. The linked slice records final build,
test and macOS GUI validation with source/artifact hashes.

The [next grammar reference](evidence/2026-11-15-r4-grammar-reference/README.md)
records remaining comma-number/list rules, implicit multiplication and factorial
(including noninteger and infinity behavior). Bare-constant search ambiguity,
native copied values, other locales, specialized units and platform acceptance
remain open. Local calculations need no account. R4 and full-product parity
remain open; this finite corpus does not establish 100% fidelity.

### 2026-11-15 — Numeric fidelity follow-up (partial R4)

The [versioned native-engine corpus](evidence/2026-11-15-r4-fidelity/README.md)
compares XCast descriptions and rejected expressions directly with raw Raycast
2.12.1.0 results. The [engine probe](evidence/2026-11-15-r4-engine-reference/README.md)
runs offline with an explicit en-US locale; the [GUI reference](evidence/2026-11-15-r4-fidelity-reference/README.md)
records separately observed application results. XCast ships no Raycast code.

Floating function results now convert to 15 significant decimal digits;
`pi` retains the measured 28-place decimal constant. Sine/cosine results with
absolute magnitude below `1e-14` become zero. `avg` aliases `average`, fractional
`gcd` is supported, and `floor`/`ceil` drop base/unit display types while `round`
retains the base. Fractional mixed-base results display in decimal. Negative
shift counts clamp to zero; a standalone 128-bit shift result cannot become an
out-of-range decimal operand in a later operation. Modulo follows the measured
floor-quotient behavior and prefixed-expression grammar.

Bare signed percentages now produce calculator rows. Percentage points retain
fixed ten-place display through the decimal range, with scientific output beyond
it. Nonzero tiny currency values survive rounding to currency zero, including
the measured scientific cutoff. Exact conversions use native canonical labels,
grouping and value-based singulars. Quantity functions and ratios accept the
measured negative temperatures; mixed temperature ratios convert the denominator
to the numerator's unit before dividing. Numeric copy targets for ordinary
conversion remain ungrouped and unitless; native clipboard fidelity is unverified.

These observations supersede the earlier pi, base propagation, quantity
absolute-zero and unit-label limits below. Local limits, other locales, complete
function/grammar/unit coverage and native platform gates remain open; see the
linked validation and remaining work. R4 and full-product parity remain open.

Final validation passed all 362 native-reference cases, macOS core 207 tests,
Linux core 205 and launcher 36 library plus 62 binary tests, both release builds,
and macOS GUI acceptance (133 positive, nine rejected and two application-name
fixture checks). The desktop suite passed 338/339 with one worker OAuth timeout;
that test passed its isolated retry. Exact logs and final source/artifact hashes
are retained in the linked evidence.

### 2026-11-15 — Decimal precision and boundaries (partial R4)

The [native precision corpus](evidence/2026-11-15-r4-precision-reference/README.md)
records bounded macOS Raycast 2.12.1.0 observations. For example, `1e-28+0`
displays `1e-28`, `1e-29+0` displays `0`, and `1.5e-28+0` and
`2.5e-28+0` both display `2e-28`. The maximum 96-bit unsigned value converts
to hex, while adding one produces no observed calculator match; `0x1<<96`
still displays a 128-bit shift result. These observations do not identify the
native implementation or prove general boundaries.

The [precision slice](evidence/2026-11-15-r4-precision/README.md) implements
exact source decimal literals, a 96-bit decimal maximum, scale-28 ties-to-even
normalization at each operation, overflow that cannot be cancelled by later
arithmetic, 96-bit base inputs and 128-bit shifts. At the maximum value, `+0.4`
rounds to the maximum while `+0.5` is rejected. Formatting covers the measured
T/P and scientific-notation carry boundaries; negative `round` precision below
-28 is rejected while positive precision 309 remains supported. Exact unit
metadata and ratio arithmetic are included. Final validation passed macOS core
206 and desktop 339 tests, Linux core 204 and launcher 36 library plus 62 binary
tests, both release builds, and macOS native acceptance (111 positive, seven
rejections and both 1Password fixture routing checks). Executable and harness
hashes matched; see the linked evidence for details.

Local resource limits of 512/32/256/4096 remain. `floor` and `ceil` use a
15-significant-digit approximation with a shortcut comment; transcendental
functions and pi still use f64. Native copied output, locale differences and
native Windows validation remain open. Native base propagation through
`average`, `gcd`, `floor` and `ceil` is unobserved. Plain exact conversion
supports the measured `-273.1500000001 C to K` → `-1e-10 K`; the public f64
conversion API and quantity functions retain below-absolute-zero rejection, and
the native quantity boundary is unobserved. This section supersedes older
precision statements below, which retain their historical context. R4 remains open.

### 2026-11-15 — Prefixed arithmetic and unit-valued function lists (partial R4)

Root Search and the opt-in AI calculator now evaluate expressions containing
hexadecimal, binary and octal literals, mixed bases, parentheses, arithmetic,
bitwise operations, shifts and numeric functions. Result types follow the
[native macOS corpus](evidence/2026-11-15-r4-base-unit-reference/README.md):
`0xFF+1` → `0x100`, `0b10+0x10` → `0b10010`, `0x10+4/2` → `0x12`,
but `0x10/2+1` → `9`. Explicit conversion suffixes override the result base;
noninteger values cannot be converted to an integer base. Negative nondecimal
outputs retain the existing 128-bit two's-complement representation.

Compatible unit-valued `min`, `max`, `sum`, `average`, `gcd`, `abs`, `round`,
`floor` and `ceil` calls support nested lists, compound durations and output
conversions. `sum(1h,30min)` → `1.5 hours`, `sum(30min,1h)` → `90 min`,
`max(2hours 30min,200min)` → `3 hours 20 min`, and
`max(1h,30min) to min` → `60 min`. Unit-bearing arguments are converted to
the first quantity's unit; the first argument determines the displayed type,
including the measured scalar-first `sum(2,1h)` → `3`. C/F/K conversions use
exact rational affine factors. Incompatible dimensions and malformed calls are
rejected. The shared vocabulary adds seconds, minutes, hours and days.

Formatted results survive XCast search, copy targets, recorded history and the
permission-gated AI tool. Local calculation remains offline and account-free;
extension permissions are unchanged. See [checks and numeric limits](evidence/2026-11-15-r4-base-unit/README.md).
The measured positive-result examples are supported; R4 remains open. Native
boundary no-match differences, copied output, other locales, broader unit vocabulary
and grammar, Linux GUI and native Windows acceptance remain open.

### 2026-11-15 — Numeric functions, argument lists and bases (partial R4)

Root Search and the opt-in AI calculator now accept numeric `sqrt`, `abs`,
`round`, `floor`, `ceil`, `sin`, `cos`, `log`, `ln`, `min`, `max`, `sum`,
`average` and `gcd` calls, nested arithmetic and comma-separated arguments.
`round(1.005,2)` → `1.01`, `sum(1,2,3)*2` → `12`, and
`sin(pi/2)` → `1` follow the [native macOS reference](evidence/2026-11-15-r4-functions-reference/README.md).
Trig inputs use radians. Invalid native-only calls such as `sum(1)` and
`sqrt(-1)` return to search. Existing mixed legacy built-ins retain their prior
route. Explicit integer conversions support `hex`, `binary`, `octal`, `decimal`
and `base 2` through `base 36`, including `255 to base 7` → `513` and
`0xff to decimal` → `255`; bases 2/8/16 retain their prefixes. Negative
nondecimal outputs use 128-bit two's-complement representation.

Numeric function operations use bounded rational intermediates after literal
parsing; evalexpr parses decimal literals through f64, so long decimal literals
can lose precision. Transcendental functions also use f64. Final formatting keeps
the existing 10-place half-away rounding and en-US grouping. Explicit base input
is conservatively limited to signed 128-bit values pending complete boundary
measurements. These are bounded implementations, not complete grammar parity.
See [checks and limits](evidence/2026-11-15-r4-functions/README.md).
Local calculation remains offline and account-free. Unit-valued function lists,
prefixed-number arithmetic, richer math/natural language, other locales, native
copied output, Linux GUI and native Windows verification remain open.

### 2026-11-15 — Ordinary arithmetic (partial R4)

The shared calculator now evaluates ordinary numeric arithmetic with bounded exact
rational values, grouped expressions and unary operators. Division is real and
exponent chains associate to the right: `1/8` → `0.125` and `2^3^2` → `512`.
The [earlier native observations](evidence/2026-11-14-r4-postfix-reference/README.md)
measured those two displays; the [new capture attempts](evidence/2026-11-14-r4-arithmetic-reference/README.md)
did not establish the broader corpus. This section supersedes earlier dated
statements that ordinary arithmetic remains unchanged.

Ordinary numeric results use final 10-decimal-place half-away rounding and
ICU en-US grouping. Fractional and large powers use a bounded floating-point
expression tree. Existing built-in syntax remains available, with corrected
nested numeric arguments; Raycast's function grammar remains unverified.
Percentage, currency and unit routing and application-name search are retained.
Local calculation remains account-free. See the [implementation evidence and
open gates](evidence/2026-11-15-r4-arithmetic/README.md). Native copied output,
other locales, tiny-value underflow, floating-point precision and native Windows
validation remain open; this slice does not close calculator parity.

### 2026-11-14 — Postfix and mixed percentages (partial R4)

This section supersedes the earlier dated percentage and money sections where
they describe postfix or mixed percentage support; those sections retain their
historical evidence. Root Search and the opt-in AI calculate tool now support
exact typed postfix percentages, relative addition and subtraction, and the
observed sign ambiguity (`10%-2` → `-1.9`). Percentage results persist through
XCast copy/tool targets and history. Numeric percentage phrases share the new
precedence rules, including low-binding `of` and observed mixed ratio/discount
behavior (`2*10% off $80` → `0.25%`). The earlier literal-only percentage helper
has been removed.

Numeric percentage output rounds the exact final result to 10 decimal places,
half away from zero, and uses ICU en-US grouping; magnitudes below `1e-9` retain
the existing floating-point formatter. General precision remains unverified.
Money rounding is unchanged, and numeric split results retain their earlier
formatter. The [native postfix reference](evidence/2026-11-14-r4-postfix-reference/README.md)
records 71 observations, including duplicates; see the
[implementation evidence and open gates](evidence/2026-11-14-r4-postfix/README.md).
Native copied output, other locales, broader precision and unobserved grammar
remain open. Native Windows validation remains open at the user's choice. This
bounded slice does not establish complete calculator parity.

### 2026-11-14 — Money percentages and split bills (partial R4)

Both Root Search clients and the opt-in AI calculate tool now accept monetary
percentage-of, discount, tip total, included VAT and decrease expressions, plus
`split` bills. `$`, `€`, `£`, `¥` and USD/EUR/GBP/JPY markers work offline without
an account. Decimal input and intermediate arithmetic use bounded exact rational
values. Money rounds once at the end, with half ties away from zero, two decimal
places for USD/EUR/GBP and none for JPY. ICU en-US grouping preserves values above
floating-point integer precision: `$9007199254740993 split 1` displays
`$9,007,199,254,740,993.00`. Numeric split results use the existing number formatter.

The [native Raycast 2.12.1.0 reference](evidence/2026-11-14-r4-money-reference/README.md)
measures display, rounding and asymmetric precedence. For example,
`10+5% tip on $80` → `$94.00`, `$60 split 1+2` → `$62.00`, and
`25% off $60 split 3+2` → `$16.50`. XCast retains the formatted currency string
in copy/tool targets and explicitly recorded history. Native copied output is
unverified. Currency-valued rates/divisors, money multiplied by money and mixed
currencies are rejected. Cross-currency rates, postfix percentages and unresolved
mixed grammar (including `2 * 10% off $60`) remain open. Pure numeric percentage
phrases keep their preceding bounded grammar; ordinary arithmetic is unchanged.

Input, token, nesting, exponent and rational-size bounds reject excessive work.
Existing application search and malformed-expression fallback remain available.
See [validation and open gates](evidence/2026-11-14-r4-money/README.md).
Native Windows validation remains open at the user's choice. This slice does not
close R4; local account requirements and extension permission boundaries are unchanged.

### 2026-11-14 — Ratio percentages (partial R4)

Root Search and the opt-in AI calculate tool now accept `1/8 is what %` →
`12.5%`, `(1+1)/8 is what %` → `25%`, `2 is what % of 8` → `25%`, and
`2/8 as %` → `25%`. The observed `is what percent` and `as percent` suffixes,
case and whitespace variants are accepted. Ratio operands use checked real
arithmetic with parentheses, signs, exponents and remainder; zero divisors,
nonfinite intermediates/results, variables, functions and statement chains are
rejected. Input is limited to 512 bytes, with nesting and evaluation depth limits.
Existing ordinary arithmetic and remainder routing are unchanged.

Compatible quantities use the existing unit converter (`750 m as % of 3 km`
→ `25%`). Matching dollar/euro ratios also work (`$2 is what % of $8` → `25%`).
These are offline and account-free. [Native macOS observations](evidence/2026-11-14-r4-ratio-reference/README.md)
establish the displayed examples, right-associated ratio exponent chains and
English grouping (`2^3^2 is what %` → `51,200%`). XCast retains the displayed
percent string in its copy/tool target and persisted calculator history; native
Raycast copied output remains unverified. Ratio output uses the existing bounded
number precision and ICU en-US grouping; other locales and general precision
are open. Unit vocabulary, monetary percentages/split bills, postfix percentages
and functions remain open. Cross-currency ratios are a known gap: Raycast returned
a rate-dependent result; XCast does not fetch rates for these expressions.
See [checks and remaining gates](evidence/2026-11-14-r4-ratio/README.md).
Native Windows validation remains open at the user's choice.

### 2026-11-14 — Numeric percentage phrases (partial R4)

Both Root Search clients and the opt-in AI calculate tool now accept complete
numeric percentage phrases: `52% of 900` → `468`, `20% off 80` → `64`,
`15% tip on 80` → `92`, `20% vat in 120` → `20`, and
`15% decrease from 813` → `691.05`. VAT returns the tax included in the amount;
tip returns the total. The shared parser accepts signed finite numeric literals,
decimals and exponents, case-insensitive phrase words, whitespace and optional
`=`. It rejects incomplete phrases, trailing tokens, nonfinite/overflow results
and the undefined `-100% vat in 120`. Local use needs no account or network.

These forms match bounded [Raycast display observations](evidence/2026-11-14-r4-percentage-native/README.md)
and the [official examples](evidence/2026-11-14-r4-percentage-reference.md).
Existing binary `%` remainder expressions retain their arithmetic behavior.
Currency symbols, split bills, ratios, postfix percentages such as `200 + 10%`,
and mixed percentage arithmetic remain unsupported by this slice. Percentage
titles and numeric copy/tool targets use the existing unit-conversion formatter
to suppress common floating-point noise. Its bounded precision is an XCast
policy; general Raycast precision, rounding, copied values and locale behavior
are unverified.
See [implementation checks and open gates](evidence/2026-11-14-r4-percentage/README.md).
Native Windows validation remains open at the user's choice.

### 2026-11-14 — Ordinary unit conversion search (partial R4)

Root Search now accepts the existing four-word unit grammar without an `=` prefix,
for example `1 mi to km` and `32 F in C`. Both clients use the shared converter;
its length, mass, explicit US/Imperial volume and temperature vocabulary is
unchanged. Results keep a unit in the title and copy the numeric value. The
opt-in AI calculate tool also accepts these expressions and returns a numeric
result. No account or network is required for local calculation.

The arithmetic gate still preserves ordinary application names and bare numbers.
Incompatible dimensions, ambiguous `gal`, nonfinite values and temperatures below
absolute zero remain rejected. Valid conversions take precedence over an exactly
matching application title in core/desktop search; the portable client puts the
calculator result first. See the [checks and remaining gates](evidence/2026-11-14-r4-unit-routing/README.md).
Native macOS search acceptance, macOS/Linux automated checks and release builds
passed; the Linux GUI was not exercised for this slice.
This routing correction does not add compound units, natural-language math,
percentages, date arithmetic or `{calculator}` template context. Exact Raycast
formatting and native Windows validation remain open.

### 2026-11-14 — AI browser tab context (partial R3)

macOS AI Command previews now resolve `{browser-tab}` using the connected XCast
Chromium extension. Markdown is the default; `format="text"`, `format="html"`
and quoted `selector` attributes are supported with existing modifiers and `raw`.
Distinct requests run in one injection against one active tab in the last-focused
browser window. Repeated placeholders reuse their captured value. Send uses the
stored preview, so later page changes do not silently change the submitted prompt.
Preparing a template reads no page content and sends no provider request.

Browser content, argument values and quoted selector metadata stay opaque to
template expansion. Context-free validation precedes acquisition. Missing bridge,
invalid selectors, protected pages and oversized or malformed replies fail without
submission. Missing selector matches produce empty text. Batches allow at most
128 distinct requests and 40,000 UTF-8 content bytes; final prompt limits also
apply. The portable launcher rejects browser placeholders before context reads.
The Native Messaging host preserves Unicode split across socket reads. Transport
and protocol failures close the affected connection so late replies cannot be
reused for a later request; valid browser error replies keep it usable.

The [evidence and remaining gates](evidence/2026-11-14-r3-browser-context/README.md)
separate implemented behavior from unverified Raycast extraction, focus, timing
and error policies. The native AI workflow passed with a controlled socket bridge;
live Chromium acceptance remains open after fixture loading/host startup failures.
Calculator context and broader R3 parity remain open. Local
preview requires no XCast account; submission uses the configured AI provider.
The connector has `tabs`, `scripting` and `<all_urls>` permissions; installed
untrusted extensions can still request page data through the host while it is
connected, without per-extension prompts. Preview review applies to this AI flow,
not to all extension browser reads. Windows verification remains open by choice.

### 2026-11-14 — Quicklink selected text (partial R3)

Quicklinks now render `{selection}` with the existing modifier chains, default
URL-component encoding and `raw` opt-out. Prepared leaf references share the
selection value and render plainly before the enclosing reference's transform
and encoding. Argument, default, clipboard and selection values stay literal.
Snippet copy/expansion still leave selection syntax literal; AI templates retain
their separate quoting behavior.

macOS uses the foreground Accessibility selection captured before XCast takes
focus and retains it in argument forms. Missing, empty or oversized required
selection fails before clock/clipboard reads and URL launch. The portable client
offers an explicit multiline selection field, without reading system selection
or the clipboard. This is a usable local fallback, not native selection parity.

The [reference and validation evidence](evidence/2026-11-14-r3-quicklink-selection/README.md)
separates documented syntax from XCast capture, absence and encoding policies.
Native Raycast timing/error/encoding comparison, portable system selection,
single-argument hotkey autofill and Create Quicklink autofill remain open.
Windows validation remains open by user choice after Actions billing limits.
Local use requires no account; extension permission boundaries are unchanged.

### 2026-11-14 — Snippet cursor placement (partial R3)

macOS keyword expansion now carries an original `{cursor}` as a separate UTF-16
position, including an unmodified leaf reference. Arguments, defaults and
clipboard values never become cursor instructions. Both snippet-copy clients
remove the template marker. Duplicate markers and markers under reference
modifiers fail before native context reads; Quicklink and AI templates leave
the token literal. Cursor modifiers remain unsupported.

The native helper preserves the trigger delimiter and checks the target field,
text and caret. Failed positioning after insertion produces a visible warning
without a destructive rollback. The [reference and validation evidence](evidence/2026-11-14-r3-cursor-context/README.md)
separate this XCast policy from measured reference behavior. Native Raycast
comparison, launcher Paste to Active App and Windows verification remain open.
Isolated macOS acceptance passes five Unicode/reference/argument caret cases;
Linux acceptance verifies exact copy bytes and error preservation. Native
warning and focus-race failure paths remain unverified.
The user elected to leave Windows open after Actions billing limits. Local use
requires no account; extension permission boundaries are unchanged.

### 2026-11-14 — AI Command field references (partial R3)

Both clients now expose explicit AI template preparation, argument/context preview
and separate submission using prepared leaf snippet snapshots. Up to three shared
arguments retain existing required/default/choice validation. Root values and whole
references receive triple-quote delimiters unless `raw`; child content renders
plainly before outer modifiers. Inserted values stay inert, including embedded
triple quotes. Delimiters are formatting, not a prompt-injection boundary.

Templates support existing snippet context tokens plus `{selection}`.
macOS uses its existing captured selection and privacy-aware clipboard adapter;
portable selection is supplied explicitly and clipboard placeholders fail. Input
and context-free output checks precede native context acquisition. Templates are
limited to 40,000 rendered UTF-8 bytes; macOS also retains the combined instruction
and literal-input limit before its built-in prompt framing. Send uses the preview
snapshot. Ordinary chat/sends/continuations, CLI and retry remain literal.

The [reference, validation and open gates](evidence/2026-11-14-r3-ai-field-references/README.md)
separate documented behavior from provisional reference/quote ordering. Native
Raycast comparison, macOS GUI/context and Windows acceptance remain open. Saved AI
Command libraries remain in R6. Local preparation/preview requires no XCast account;
submission uses the configured provider. No release or tag changed.

### 2026-11-14 — Date locales and regional defaults (partial R3)

Both snippet-copy clients and the shared macOS keyword renderer now recognize
`{date}`, `{time}`, `{day}` and `{datetime}` with quoted `locale` and optional
offset attributes in either order. Locale cannot combine with a custom format.
The shared ICU4X renderer supports the documented French date and `h23` examples,
calendar conversion, references, modifier chains and inert inserted values.
Malformed/unsupported locale input fails before context reads or copy side effects.

macOS default formatting uses CoreFoundation current regional preferences;
explicit locales and portable defaults use ICU4X medium date/short time/full
weekday styles. Isolated CoreFoundation outputs match Foundation probes, including
the host's 24-hour override, but do not establish Raycast runtime equivalence.
Locale support is approximated by CLDR quarter inventory and fallback; `h24` is
rejected, some unrelated Unicode extensions may be ignored, and portable regional
overrides remain open. macOS/Linux tests and release builds plus isolated Linux
GUI checks passed. Native macOS insertion and Windows verification remain open;
the user elected to leave Windows open after Actions billing limits. See the
[locale evidence and limitations](evidence/2026-11-14-r3-date-locale/README.md).

### 2026-11-14 — Textual quarter formats (partial R3)

Both snippet-copy clients and the shared macOS keyword renderer now accept
`QQQ`/`QQQQ` and stand-alone `qqq`/`qqqq` in custom date/time formats. Names come
from pinned CLDR 49 data for 657 locales, matching the bundled ICU4X data version.
Lookup canonicalizes the locale, preserves exact locale data before ICU fallback,
and selects the quarter from the local month after any calendar offset. Modifiers,
prepared references, literal arguments and lazy context acquisition retain their
existing behavior. Five-letter quarter widths remain unsupported.

The generator verifies its source archive hash and reproduces the bundled data
byte-for-byte. Tests cover all bundled names, distinct format/stand-alone names,
locale fallback and local-quarter boundaries. See the
[quarter validation evidence](evidence/2026-11-14-r3-date-quarters/README.md).
This closes the documented quarter-width gap; exact native Raycast output,
regional preferences, explicit locale attributes, `{day}`/`{datetime}`, native
macOS interaction and native Windows validation remain open. Local use requires
no account.

### 2026-11-14 — Custom date/time formats (partial R3)

Both snippet-copy clients and macOS keyword expansion support quoted `format`
on `{date}` and `{time}`, combined with signed `offset` in either attribute
order and pipe modifiers. Production rendering captures an instant, an optional
local IANA time zone, UI/message locale and fractional seconds once per render. Locale
selection does not establish regional or `LC_TIME` preferences; absent, `C` or
`POSIX` falls back to `en-US`. A valid Unix IANA `TZ` override (including a
leading `:`) is honored. If a valid local `TZ` cannot be resolved to an IANA
zone, plain date/time and civil offsets use the local clock snapshot, while custom
formats return an error. With a named zone, shifted civil times that fall in DST
gaps or folds return an error. This is a provisional XCast policy, not verified Raycast
behavior. The legacy core string API uses deterministic UTC and `en-US`.

ICU4X supplies localized field formatting. Numeric `Q`/`QQ` are supported;
the subsequent textual-quarter slice above adds `QQQ`/`QQQQ`. Other unsupported
pattern fields and a complete format engine remain open. Numeric quarter and
fractional-second fields use localized decimal digits. Patterns are limited to 1,024 UTF-8 bytes and their output
to 1 MiB. Invalid recognized patterns fail before context reads; unknown
attributes leave the token literal, and quoted format literals are not scanned
for nested placeholders. Locale attributes, `{day}`, `{datetime}`, default system
preference formatting, locale fallback and native equivalence remain open.
Final macOS and Linux automated tests and release builds passed, as did isolated
Linux GUI checks for UTC custom formats and POSIX `UTC0` fallback/error handling.
Native macOS GUI/insertion and Windows verification remain open. See
[validation evidence](evidence/2026-11-14-r3-date-formats/README.md) and the
[supported pattern table](text-expansion.md#custom-datetime-formats).

### 2026-11-14 — Date/time offsets (partial R3)

Both snippet-copy clients and macOS keyword expansion support signed `offset`
attributes on existing date/time tokens, including referenced children and pipe
modifiers. Units are `m`, `h`, `d`, `M`, `y`; quoted multiple terms and unquoted
single terms are supported. A render uses one local clock snapshot. Inserted
arguments and defaults remain literal, with existing clipboard privacy gates.

Arithmetic is checked and applies terms in order to the local wall calendar,
clamping month/year changes to valid days. The 32-term / 1,000,000 magnitude
limits, arithmetic and errors are XCast policies pending native comparison.
Unknown attributes without nested braces keep the token literal, including
`offset =`; unsupported attributes containing braces fail before context reads.
Custom formats are described above; locale attributes and `datetime`/`day`
remain open, as do system-preference defaults and native time-zone/DST
semantics. See [reference and checks](evidence/2026-11-14-r3-date-offsets/README.md).
Linux isolated GUI checks passed for offset copy and failure preservation.
Native macOS interaction and Windows verification remain open. Local use is
account-free.

### 2026-11-14 — Referenced snippet modifiers (partial R3)

Both snippet-copy clients and macOS keyword expansion now support chains such as
`{snippet name="Child" | trim | uppercase}`. Child arguments and supported context
are rendered first, then the reference chain transforms that rendered value.
Repeated named arguments share one input across parent and child occurrences;
each reference applies its own chain. Inserted/transformed values remain literal.
Forms retain the prepared catalog snapshot through submission and errors.

The macOS helper routes template syntax and reference transforms through the
shared renderer, including keywords buffered during an earlier insertion.
Requests carry keyword, flattened text and a structural revision so differing
modifier plans and stale configurations cannot select the wrong snippet.
Dynamic templates now require verified AX replacement rather than the former
date/time/UUID blind-insertion path; unsupported fields retain the keyword.

Leaf-only references, exact unique-name lookup, boundary rejection and size caps
remain enforced. Child rendering before reference transforms is a provisional
XCast policy pending native comparison. See [reference and acceptance](evidence/2026-11-14-r3-reference-modifiers/README.md).
Quicklink/AI references, richer dates and other field-specific placeholders remain
open. Native macOS GUI/insertion and Windows acceptance remain open; Windows
stays open by user choice. Local use remains account-free.

### 2026-11-14 — Placeholder modifiers (partial R3)

Snippet arguments and the existing simple `{date}`, `{time}`, `{clipboard}` and
`{uuid}` tokens now accept `| uppercase`, `lowercase`, `trim`, `percent-encode`,
`json-stringify` and `raw`, including chains. Quicklink arguments accept the same
suffixes. Repeated named arguments share one input while each occurrence applies
its own chain after required/default/choice validation. Inserted values remain
literal. Modified clipboard tokens retain macOS privacy checks and fail before
copy in the portable client.

XCast applies transforms left to right, then Quicklink component encoding unless
`raw` occurs anywhere in that chain. Explicit `percent-encode` therefore gets
encoded again in Quicklinks unless paired with `raw`; snippet `raw` adds no
formatting. Case conversion and trimming use Rust's Unicode rules; JSON output
uses serde_json. Unknown, empty or unclosed chains on supported tokens fail.
Modifier input and each explicit intermediate value are capped at 1 MiB UTF-8
to bound amplification; unmodified ordinary snippet copies keep their previous
size behavior and keyword expansion retains its stricter final limit.
These are provisional XCast policies pending native comparison, not established
Raycast edge behavior. See [reference and checks](evidence/2026-11-14-r3-placeholder-modifiers/README.md).

The subsequent reference-modifier slice above extends snippet workflows.
Complete custom date/time format coverage and locale attributes, other Quicklink dynamic tokens and AI Command modifiers remain open. Local use stays account-free; storage and
extension permissions are unchanged. Native macOS GUI/insertion and Windows
acceptance remain open; Windows stays open by user choice.

### 2026-11-14 — Argument choices (partial R3)

Both snippet and Quicklink argument forms now expose the documented
`options="happy, sad, professional"` choices. The shared parser trims each
comma-separated item, preserves order and duplicate choices, and rejects empty
items. Explicit values must match a choice exactly; an empty value uses the
existing default, including a default outside the choices. Nothing is selected
automatically. Repeated names share one input and require matching attributes.
Snippet output stays plain text; Quicklink choices are encoded once as values.
Portable template validation uses a valid choice when probing a URL.

See [reference, checks and platform gates](evidence/2026-11-14-r3-argument-options/README.md).
Selection defaults, arbitrary text, delimiter/escaping rules and conflicting
definitions are explicit XCast policies pending native Raycast comparison.
Native macOS/Windows acceptance remains open. The subsequent modifier slice above
covers argument/simple snippet transforms; other placeholder contexts remain open.
No account, storage schema or permission change is needed.

### 2026-11-14 — Ordinary Quicklink arguments (partial R3)

Both clients share argument parsing and one-pass RFC 3986 component encoding
for required values, defaults and repeated named inputs, with at most three
distinct arguments. Portable launch now collects values in an Open/Cancel form;
render/open errors retain inputs, and only successful open records usage.
Editing validates template syntax; portable editing validates a rendered probe
while final opening validates the rendered HTTP(S) URL separately. Stored targets
remain unchanged, inserted values remain literal and Open With stays unsupported
in the portable client. No account or extension permission change is required.

See [reference, checks and platform gates](evidence/2026-11-14-r3-quicklink-arguments/README.md).
The default encoding character set and exact native parsing remain unverified.
The subsequent slices above add options and argument modifiers.
Selected-text hotkeys and non-argument dynamic tokens remain open, as do native
macOS/Windows acceptance for this slice.

### 2026-11-14 — Leaf snippet references (partial R3)

Both clients resolve `{snippet name="Name"}` before snippet argument prompts
and copy; macOS keyword expansion resolves before helper configuration and
context checks. Referenced snippets need no keyword and cannot themselves
reference snippets. Child arguments and supported dynamic tokens follow the
existing renderer, including privacy-checked macOS clipboard context and the
portable unsupported-context error. Argument forms retain their resolved snapshot;
stored templates and inserted argument/default/clipboard values stay literal.

XCast requires a unique exact title, rejects missing/ambiguous or multi-level
references, bounds referenced templates to 128 insertions / 1 MiB UTF-8 and
rejects placeholder tokens formed across insertion boundaries. These are explicit
XCast policies, with native Raycast lookup/error and child-token evaluation still
unverified. See the [reference, checks and limits](evidence/2026-11-14-r3-nested-snippets/README.md)
and [placeholder matrix](text-expansion.md#placeholder-and-format-support-matrix--2026-11-14).
Quicklinks and AI Commands, richer placeholders and formatting remain open.
No account, schema or extension permission change is required. Native macOS
GUI/clipboard and Windows acceptance remain open for this slice.

### 2026-11-14 — Quicklink JSON interchange (partial R3)

Both clients add Import Quicklinks with file review and explicit confirmation,
plus unencrypted export to a new file. Import preserves literal targets and
optional icon/application strings, skips exact name/target duplicates and saves
new entries, metadata and pending sync changes atomically. Export refuses tagged
entries or custom subtitles. Portable launch reports unsupported preferred
applications instead of silently ignoring them; its HTTP(S) launch restrictions
remain. Import never opens links or fetches icons.

See the [format, local metadata boundaries and launch limits](quicklink-json.md)
and [evidence](evidence/2026-11-14-r3-quicklink-json/README.md).
Exact native matching/validation, export serialization, library presets and
active-tab autofill remain open. Native Windows verification stays open by user
choice. This adds no account requirement or extension permission.

### 2026-11-14 — Plain snippet JSON interchange (partial R3)

Both clients add Import Snippets with file selection, review and explicit
confirmation, plus Export Snippets to a new unencrypted JSON file. The shared
core preserves literal text, allocates fresh identities, saves batches atomically
and retains received duplicate keywords inactive. Unknown fields and tagged
exports fail instead of silently losing metadata. Local use remains account-free.

See the [format and XCast limits](snippet-json.md) and
[checks and remaining gates](evidence/2026-11-14-r3-snippet-json/README.md).
This implements the documented import shape, not a complete Raycast export or
backup contract. Rich content, tag-bearing interchange, encrypted backups and exact native reference
validation remain open; native Windows verification stays open by user choice.

### 2026-11-14 — Versioned snippet metadata foundation (partial R3)

Content documents preserve exact tag labels and requested snippet keywords
through atomic storage, private sync, conflict copies and v2 team sharing.
Duplicate received keywords remain saved but inactive for automatic expansion;
explicit local assignment still rejects collisions. Unknown versions/fields
fail decoding, and content downloads are validated before content merges or
uploads. The 64 MiB staging cap can block a larger backlog. Team sharing requires
the new v2 server routes and does not fall back to a format that drops metadata.

See the [contract and downgrade boundary](content-documents.md) and
[evidence](evidence/2026-11-14-r3-snippet-metadata/README.md). Older binaries must
use separate profiles; opening the upgraded local database with an old binary is
unsupported. Tags have storage/transfer support only: tag editing/filtering,
rich snippets and exact reference normalization remain open. No new extension
permissions or account requirements apply to local content. Native Windows
verification remains open by user choice.

### 2026-11-14 — Portable snippet copy rendering (partial R3)

The `xcast-launcher` preview, including when run on macOS, now prompts for
snippet arguments and evaluates original date/time/UUID tokens before copying.
Repeated names share one field; required fields, defaults, literal inserted
values, empty/large output and unchanged stored templates use the shared core
rules. Return or Ctrl/Cmd-Return submits, Tab/Shift-Tab changes fields and Escape
cancels. Render failures retain input and happen before any clipboard write or
usage record. Calculator copies and Quicklinks keep their existing behavior.

Original clipboard tokens fail explicitly: GPUI does not expose the native
privacy-marker/change checks required for context reads. No clipboard read is
attempted. Argument/default text containing `{clipboard}` stays literal. GPUI's
write API has no success result, so portable copies cannot report an OS write
failure; platform acceptance must check actual clipboard output. Native Windows
validation stays open by user choice. See the
[portable-copy evidence](evidence/2026-11-14-r3-portable-snippet-copy/README.md)
and [placeholder matrix](text-expansion.md#placeholder-and-format-support-matrix--2026-11-14).
This remains partial R3; exact UUID fidelity, native clipboard context and rich
snippets remain open.

### 2026-11-14 — macOS snippet launch/copy rendering (partial R3)

Ordinary macOS snippet launch/copy now evaluates the supported `{date}`, `{time}`,
`{clipboard}` and `{uuid}` tokens, both with and without named arguments. It
renders the original template once; inserted argument/default/clipboard values
stay literal and stored templates remain unchanged. Empty and large plain copies
keep their existing behavior; the keyword expansion size limit is unchanged.
Clipboard context uses the existing privacy-checked bridge with a 128 KiB UTF-8
read limit. Missing, private or concurrently changed context fails before copy,
retaining an open argument form. The clock is requested only for original
date/time tokens. This requires no account, schema change or network access.

The [evidence record](evidence/2026-11-14-r3-snippet-launch/README.md) tracks
automated/native checks and the bounded reference comparison. The
[placeholder matrix](text-expansion.md#placeholder-and-format-support-matrix--2026-11-14)
distinguishes macOS copy from keyword insertion, Quicklinks and preview behavior.
This macOS slice did not change preview template execution; the subsequent
portable slice above records that progress. Rich snippets and full R3 parity
remain open; Windows validation stays open by user choice. No extension
permission boundary changed.

### 2026-11-14 — Snippet UUID placeholder (initial partial R3 slice)

macOS system-wide snippet keyword expansion evaluates `{uuid}` in both its
ordinary helper and interactive argument/clipboard paths. Each occurrence gets
a fresh uppercase UUID v4; inserted argument/default/clipboard values stay
literal and the 16,384 UTF-16-unit rendered limit remains enforced. This uses
existing local generators and requires no account, schema change or network.
The [manual reference and checks](evidence/2026-11-14-r3-snippet-uuid/README.md)
did not establish Raycast runtime casing or repeated-token identity. Native UUID
insertion remains unverified; Secure Keyboard Entry blocked that slice's acceptance.
Windows validation remains open by user choice after GitHub Actions billing
blocked execution. See the [placeholder matrix](text-expansion.md#placeholder-and-format-support-matrix--2026-11-14)
for separate macOS launch/copy, Quicklink and preview boundaries; those paths
do not gain UUID rendering in this slice. Rich snippets and full R3 parity
remain open. The trusted native helper's permission boundary is unchanged.

### 2026-11-14 — Emoji and symbols (partial R2)

**Search Emoji & Symbols** provides an offline catalog of 11,472 unique
Unicode 17 emoji sequences and symbol characters, with English Unicode names
and CLDR 48 search annotations. Simplified Chinese, Traditional Chinese and
Japanese names and keywords follow the selected interface language; English
search remains available in every locale. Queries support multiple terms and exact
Unicode sequences; copies preserve ZWJ, variation selectors, flags and skin
tones. Glyph appearance and availability depend on installed OS fonts.

Both launchers support device-local pinned sequences and a default skin tone.
Pins sort before the result limit; pinning preserves the exact sequence even
when the default tone changes. Per-use tone menus offer the catalog base and up
to five uniform tones and leave the default unchanged. Mixed-tone sequences
remain searchable for direct copying/pasting. Exact Unicode
queries retain the requested sequence. Preferences require no account and are
stored separately from launcher synchronization; malformed settings report an
error and are preserved.

macOS displays up to 500 matches. By default, Return pastes into the application
captured before launcher activation and Cmd-Return copies; the primary action
can be changed. Option-Return pastes and keeps the picker open. Cmd-period
pins/unpins; the action panel provides copy/paste tone choices, default tone and
primary-action settings through native accessibility. Paste requires an external
captured target and macOS automation/accessibility permissions. Failed paste
reports the error and leaves the selected item on the clipboard; only one picker
clipboard action runs at a time. Escape restores the root query and command.
The Windows/Linux preview provides copying, Ctrl-period pinning, per-use tone
choices and a default-tone control; native insertion remains open there.

A [bounded Raycast 2.12.1.0 comparison](evidence/2026-11-14-r2-emoji-tone-keyboard/README.md)
confirms ordinary and skin-tone copy dismiss the macOS picker. XCast now hides
on successful copy and displays a copied HUD; clipboard failure leaves it open.
The global-hotkey handler follows the existing root-entity activation path;
native regression checks verify repeated copy and shortcut reopen.
The per-use tone menu follows None, Light, Medium Light, Medium, Medium Dark,
Dark, with glyph previews and a copy/paste heading. Keep-open uses the observed
Option-Return shortcut. XCast distinguishes a dispatched paste keystroke from
failure to restore its window, retaining usage/learning and reporting the latter
warning. Dispatch alone does not prove the target received the paste. Linux
preserves pending AI responses and local/AI duplicate identity across tone-menu
cancellation. A subsequent [navigation and tone-paste comparison](evidence/2026-11-14-r2-emoji-navigation/README.md)
verifies Medium-tone paste delivered `👍🏽` to a disposable editor and dismissed
the reference picker. Horizontal arrows traverse adjacent items across rows and
local/AI sections, stopping at the overall ends; both clients now follow this
behavior. Vertical arrows retain the column and clamp to the available item in
a partial destination row. These observations cover eight-column examples,
not every layout or modifier combination. A second Tab while reference loading
was visible retained loading and eventually showed results; its request handling
is unverified. The subsequent [loading-state comparison](evidence/2026-11-14-r2-emoji-loading/README.md)
adds a selected, non-result loading tile in both clients. Arrows can move between
it and local items; Enter and copy do nothing while the tile is selected.
Completion selects the first AI result, while existing open-menu target capture
is preserved. The tile is excluded from catalog entries, section copying,
snippets, usage and learning. Its styling follows XCast's existing selected-cell
presentation; pixel-level Raycast animation/outline fidelity is not established.
Exact keep-open visibility remains open: the reference delivered
the paste but hid its window in the single retained keep-open run.

Both launchers display an actual grid with 6–10 columns and category filters.
macOS uses Cmd-minus/plus to resize and Cmd-0 to reset; the Windows/Linux preview
uses Ctrl. The preview requires at least 620×760 pixels to keep the grid and
controls usable. XCast chooses eight columns as its default, clamps at the
endpoints and persists the width locally. Category selection lasts for the picker session;
the filters use the catalog's 15 group names. Filtering occurs before pins and
the result cap. Arrow keys move between cells and rows, with selected-cell
feedback and scrolling. The public Raycast manual documents the column range,
resize/reset shortcuts and category filters, but does not establish its numerical
default, persistence, complete category list or exact navigation semantics.
See the [grid reference and evidence](evidence/2026-11-14-r2-emoji-grid/README.md).

Both launchers provide **Edit Custom Keywords** for the selected sequence,
with Cmd-E on macOS and Ctrl-E in the Windows/Linux preview. The local editor
prefills existing text; Save trims and stores it, an empty save removes it, and
Cancel discards edits. Search matches all terms case-insensitively across names,
categories, source keywords and custom text before category filtering, tone
selection, pins and the result cap. Custom text may use any language.

XCast stores keywords against exact catalog sequences, with at most 1,000
records and 512 Unicode characters per value, excluding control characters.
A base-sequence match follows the default tone; an exact toned sequence retains
that variant. Keywords do not inherit across tone families. These limits and
matching details are XCast choices: Raycast documents the editor, shortcuts and
custom keyword search, but its runtime storage and variant semantics remain
unverified. See the [keyword reference and evidence](evidence/2026-11-14-r2-emoji-keywords/README.md).

Inline `:` completion now uses the shared input component in both launchers.
Eligible fields show up to six suggestions, with pinned sequences before local
usage frequency, last-use time and name-match order. The exact scoring and
tie-breaking are XCast choices. Default skin tone and custom keywords apply.
Up/Down changes the selected suggestion; unmodified Enter or Tab inserts it,
and Escape dismisses suggestions while preserving the text. Insertion replaces
only the active token as one undoable edit, preserving the suffix and cursor.
Completion is suppressed during IME composition, for nonempty selections, and
in masked or read-only fields. It operates inside XCast, without changing the
system clipboard or typing into third-party applications.

The supported field inventory, native checks and remaining limits are recorded
in the [inline reference and evidence](evidence/2026-11-14-r2-emoji-inline/README.md).
Native Windows validation and exact Raycast runtime comparison remain open.
The same-token extension-field recheck exposed a test synchronization race and
a dropped accessibility focus request during asynchronous value updates. Both
were corrected; two consecutive full native regressions passed on the production
build ([diagnosis and checks](evidence/2026-11-14-r2-emoji-localization/accessibility-focus.md)).

The picker also offers **Copy Unicode**: macOS uses ⌥⇧⌘C in the picker or
its action panel; the preview uses Ctrl+Alt+Shift+C or its visible button. It
copies every scalar in the selected sequence as uppercase unpadded code points
separated by spaces (`$` → `U+24`, `❤️` → `U+2764 U+FE0F`). The selected tone is
included; usage is recorded against the original sequence. The
[Copy Unicode reference and checks](evidence/2026-11-14-r2-emoji-unicode/README.md)
separate observed Raycast payloads from XCast's selected-tone behavior.

The catalog, picker and inline completion require no account or network.
Catalog names and source keywords now support the four interface languages.
Each non-English catalog has 4,493 source name annotations and falls back to
English for the remaining 6,979 entries. Category identifiers remain English.
Search normalizes canonical Unicode equivalents, including decomposed Japanese
dakuten; inline tokens accept combining marks after a base character. Locale
changes refresh active picker results and eligible inline suggestions without
changing exact sequence IDs, custom keyword ownership, pins or usage identity.
The [localization evidence](evidence/2026-11-14-r2-emoji-localization/README.md)
records verified CLDR sources, fallback and client acceptance limits.
Visible glyphs depend on installed fonts; Linux needs an emoji-capable font
(the Xvfb check uses Noto Color Emoji), and some catalog symbols remain missing
on the tested macOS fonts.
A [bounded native Raycast 2.12.1.0 comparison](evidence/2026-11-14-r2-symbol-coverage/README.md)
confirmed 100 exact query-selected matches, including 68 Greek characters. The
catalog now includes all 100, appending 95 characters without changing existing
rows or sequence identities. Added names use the observed English labels;
Unicode names remain search aliases, including `full stop` for Period. Letters
and Punctuation are additional XCast category filters; their reference category
semantics are unverified. This sample does not establish the full Raycast
inventory. Broader inventory coverage and exact runtime
localization equivalence remain open. The [reference contract](evidence/2026-11-14-r2-emoji-symbols/reference.md)
distinguishes documented behavior from unknown runtime details.
[Acceptance and limits](evidence/2026-11-14-r2-emoji-symbols/README.md)
record platform coverage; native Windows validation remains open by user choice.

### 2026-11-14 — Opt-in emoji AI suggestions (partial R2)

Both launchers now offer provider-backed suggestions for no-match searches and
plain Tab alternatives for local matches, with visible loading/errors and stale
response suppression. Suggestions and saving search
phrases are separate local settings, both off by default. The controls disclose
that searches go to the configured provider; offline catalog search still works
without an account. IME composition suppresses provider dispatch.

Provider output must contain exact bundled catalog values; invalid output is
rejected, duplicates removed and output/results bounded. Requests include no
conversation history, attachments or tools. Successful copy/paste can append the
phrase to the accepted sequence's custom keywords, including a copied tone
variant; Copy Unicode and failed paste do not save a phrase. Existing keywords
and limits are preserved, and saved phrases become locally searchable while
visible AI results stay stable. The preview supports copying; insertion remains
macOS-only. One blocking canceled request can delay the next until the existing
provider timeout; canceling does not recall a query already sent.

The [reference, acceptance and limits](evidence/2026-11-14-r2-emoji-ai/README.md)
record native fixture coverage and distinguish documented Raycast behavior from
XCast's consent, provider and keyword-storage choices. Native Windows validation
remains open by user choice. Exact Raycast AI ranking, defaults, account/provider
requirements and runtime interaction equivalence remain unverified.

### 2026-11-14 — Emoji AI sections and refresh (partial R2)

A [native Raycast 2.12.1.0 comparison](evidence/2026-11-14-r2-emoji-ai-transitions/README.md)
corrects the initial AI interaction assumptions. Both clients retain local
matches above a separate AI section, including duplicate glyphs. Plain Tab
regenerates suggestions, including after failures; category changes filter local
matches while preserving AI values and order without another request. Local
results remain available during provider loading and errors. The first AI result
is selected on completion unless an action/editor is open. Selection provenance
prevents a local duplicate from learning an AI phrase, and learning preserves
the selected AI result as new local matches appear.

The reference observation covers synthetic queries and selected-window AX/pixel
captures, not reference clipboard/paste execution. The subsequent
[section-copy and snippet-draft comparison](evidence/2026-11-14-r2-emoji-section-snippet/README.md)
executes those two actions. Exact tone-menu/keep-open transitions and full keyboard
boundary equivalence remain open. Package/native fixture coverage is recorded in the
linked evidence; Windows remains unverified by user choice.

### 2026-11-14 — Emoji section copy and snippet drafts (partial R2)

Both clients add **Copy All Emojis from Section** and **Save as Snippet**,
following a [bounded native reference comparison](evidence/2026-11-14-r2-emoji-section-snippet/README.md).
Section copy preserves the selected local/AI section's displayed order and exact
glyphs, joins them with single spaces and dismisses the picker. macOS uses
Ctrl+Cmd+C and displays its copied HUD after successful clipboard completion;
Windows/Linux use Ctrl+Shift+C and the existing minimized-window dismissal path,
without a separate HUD. Save as Snippet uses Cmd+S / Ctrl+S, prefills the exact
glyph body and uses the local name or AI glyph as its title. The subsequent editor slice provides simultaneous name, multiline content and
keyword fields; save/cancel restore picker state, and same-name saves keep distinct
records. Abandoning a draft through another create shortcut/settings clears its
return state. Neither action saves AI keywords or increments emoji usage.

The [subsequent reference and editor slice](evidence/2026-11-14-r2-emoji-snippet-editor/README.md)
verifies successful reference save-return for one local `thumbs up` example:
the query/category and selected emoji remain, with search focus restored.
A second synthetic reference snippet retained a multiline body and unique keyword
through save and reopen. AX exposed paragraph breaks; underlying rich-text
serialization was not established.

Both XCast clients now provide simultaneous name, multiline content and keyword
fields. Create focuses/selects the name; edit focuses the body. Tab/Shift-Tab
traverse the fields, Cmd/Ctrl-Return saves and Escape cancels. Snippet content,
sync tracking and keyword changes commit in one transaction; validation or
uniqueness errors retain the draft and leave the saved entry unchanged. Empty
keywords remove the association; changing one preserves its expansion-enabled
state. Local editing remains account-free. The preview persists keywords but
still has no system-wide expansion.

XCast retains its existing keyword rule of 2–64 visible, non-whitespace
characters and bounded valid expansion content. The reference probe only blurred
invalid candidates without submitting them, so exact validation equivalence is
unknown. Tags, icons, formatting, the reference two-pane layout, rich paragraph
serialization and broader return cases remain open. Linux ARM64 native checks
passed. A subsequent [macOS suite](evidence/2026-11-14-r3-snippet-launch/macos-editor/README.md)
passed save/reopen after synchronizing accessibility input; the earlier multiline
failure did not reproduce and its cause remains unknown. An authentication
overlay discovered during screenshot review limits visual evidence. This suite
used the preceding binary, not the new snippet-copy build. Windows remains an
open gate by user choice.

### 2026-11-14 — File Search actions (partial R2)

macOS File Search has an action panel with **Open File**, **Show in Finder** and
**Quick Look**. Open and Reveal run in the background, check the OS command exit
status and display failures; callbacks are ignored after the query or mode
changes. Quick Look uses a bounded background worker and an owned monitor
process. Query/mode changes invalidate pending previews; replacing or closing a
preview and host death clean up its child without terminating unrelated previews.
Rejected busy requests preserve accepted work. Folder previews are unsupported.
Initial Quick Look success means the request was accepted, not that a window
rendered. Nonzero monitor exits are reported later in File Search. Extension
Quick Look callers still receive only initial acceptance, without later errors.

These actions remain local and account-free. Dedicated metadata/recent-file
views, folder browsing/sort, duplicate, terminal, share and AI handoff remain
open, as do Windows/Linux file workflows. Native checks and limits are recorded
in [R2 evidence](evidence/2026-11-14-r2-native-actions/README.md).

### 2026-11-14 — Native application actions (partial R2)

macOS root application actions include **Hide Application** and **Quit Application**.
Hide uses AppKit; Quit requests normal termination and permits the app to refuse
or show an unsaved-document dialog. Bundle paths resolve in background work,
with PID/path/launch-date rechecks before the native action. Unavailable instances
show an error; only one path-resolution request can be pending, and a slow
filesystem lookup cannot be interrupted. No account is required.

The native launcher fixture passed Hide, normal Quit, unavailable-instance error
and refusal to quit; [evidence and remaining limits](evidence/2026-11-14-r2-native-actions/README.md).
Windows/Linux equivalents, multiple instances, actual PID reuse, unavailable
volumes and unsaved-document dialogs remain unverified. This does not close R2.

### 2026-11-14 — First R1 foundation slice

Background catalog refreshes now preserve the selected search result by ID on
macOS and the Windows/Linux preview. The macOS path also covers private-sync,
extension installation/connection, metadata and share-revocation completions.
Removed results use the nearest remaining row; new queries still select the
first result. The native macOS periodic-refresh regression and package tests
are recorded in [R1 evidence](evidence/2026-11-14-r1-foundations/README.md).

The preview adds local **Alias** (Ctrl+Shift+A) and **Global Shortcut**
(Ctrl+Shift+H) editors, with save, clear, cancel and conflict validation. Each
preserves the other preference; shortcuts restore at startup and dispatch by
stable command ID on Windows/X11. Linux X11 automation covers create/use/edit/
clear/restart, conflicts and deletion/reuse; native Windows and function-key
execution remain unverified. An equivalent action panel in the preview and
Wayland global shortcuts remain open.

macOS command shortcuts dispatch only from root Search with the action panel
closed, preserving open notes, forms, arguments and other active modes. Failed
registration changes track unreleased reservations and remove inactive dispatch
mappings; incomplete rollback reports that XCast must restart to recover.
Simulated failure tests cover rollback; real OS registration failures remain
unverified.

Deleting a stored quicklink, snippet or note clears its alias and shortcut in
the same database transaction. Failed deletion restores its OS shortcut, with
visible errors if restoration also fails. Temporarily unavailable apps retain
their saved preferences. Accepted remote deletions also clear the removed
entry's device-local shortcut, preserving independent pending alias-sync edits.
Native macOS action-filter selection and Detail action
focus now pass the [accessibility regression](evidence/2026-11-14-r1-foundations/accessibility.md);
human screen-reader testing remains open.

Linux installation now stages required files and replaces the executable last;
failed staging/replacement preserves the previous executable and user data.
Installer regression runs in Linux CI. Icon/desktop metadata and the executable
are not replaced as one transaction, and signing/updater/clean-machine recovery
gates remain open. No account or extension-permission change is introduced.

Windows installation stages the executable before replacement and retains the
old executable when copying or replacement fails. Its missing/locked-file and
running-process regression is added to Windows CI but has not run on this host.
GitHub blocked the isolated Windows validation job before execution because of
account billing/spending limits. The user elected to leave this Windows gate open;
[the branch and rerun details](evidence/2026-11-14-r1-foundations/windows-installer.md)
are retained. Shortcut creation is separate from binary replacement. GitHub release drafts
now require downloaded inventory/manifest/hash verification before publication;
14 mock-CLI cases pass, while real GitHub draft behavior remains unverified.

## Product direction

XCast is an independent local launcher. Raycast SDK compatibility and running
Raycast extensions are not requirements. Third-party XCast extensions are to
run inside Docker and connect to the native desktop client; a separate Docker
account API is not an extension runtime. Local features must work without an
account. The [roadmap](roadmap.md) and [remaining tasks](remaining-tasks.md)
track this direction. Prior comparison and SDK notes below are retained as
historical evidence, not release gates. New Docker support and its actual
permission boundary is documented below. Native and real Docker acceptance
are recorded in the [integration evidence](evidence/2026-11-10-independent-integration/README.md).

### 2026-11-13 — Native application icons

The Windows/Linux launcher renders local application icons asynchronously without
blocking search, launch or changing query/selection/form state. Windows resolves
Win32 executable/shortcut icons through bounded PowerShell extraction and selects
local UWP `Square44x44Logo` variants nearest to 64 px. Linux resolves absolute
Desktop Entry paths and hicolor/pixmaps names. PNG/SVG/ICO files are limited to
2 MiB and processed in batches of 16. Missing, unsupported or decode-failed icons
retain the existing initial/favorite marker. The cache is scoped by
`XCAST_DATA_DIR` and invalidates changed sources by path/size/mtime.

This is best-effort native icon support, not universal coverage of XPM, custom
icon-theme inheritance, installed-UWP variants or pixel-identical OS rendering.
See [platform behavior](cross-platform.md) and [icon evidence](evidence/2026-11-13-native-app-icons/README.md).
No account, network icon service or extension permission change is introduced.

### 2026-11-13 — Per-profile single-instance activation

The Windows/Linux `xcast-launcher` GUI now has one primary per data directory.
A second launch activates the existing window and exits successfully only after
the primary accepts the request; failed delivery is a visible nonzero error,
not a fallback second window. Separate `XCAST_DATA_DIR` profiles remain
independent, and `--list-apps` stays independent of GUI claiming.

Linux prefers profile-scoped D-Bus `org.freedesktop.Application` activation while
always retaining its authoritative `flock` plus mode-0600 Unix socket. Primary
D-Bus setup is bounded as well as secondary delivery: setup failure or timeout
continues with the local primary. Windows uses a per-profile `Local\` named mutex
and current-user-only named pipe. Secondary delivery, including one retry, has a
three-second overall deadline; local socket/pipe I/O is capped at two seconds.

Activation preserves the query, selection and unsaved form state. Root search
refocuses its input, while an open form retains its current title/body field
focus. The global shortcut uses the same behavior. Both real Ubuntu X11
acceptance routes passed, with and without D-Bus, including profile isolation,
state/focus preservation and restart. Windows desktop CI and the configured
macOS workspace CI also passed. The former local `file_icon` color-profile
failure was resolved by asserting channel dominance rather than exact RGB values;
the full local macOS desktop suite now passes 271/271. Real Windows desktop focus, Wayland
compositor activation, physical keyboard/IME and assistive technology remain
unverified. No Raycast API or extension permission
boundary changed. See [platform behavior](cross-platform.md#single-instance-activation)
and [actual evidence](evidence/2026-11-13-single-instance-activation/README.md).

### 2026-11-12 — Windows/Linux desktop preview

`xcast-launcher` adds a separate GPUI entry for Windows/Linux, reusing the Rust
search/SQLite core, input, four-language catalog and appearance. It implements
native application catalogs/launching, local Quicklink/Snippet/Note CRUD,
favorites, usage ranking and ephemeral calculator results. Windows uses
Get-StartApps plus Start menu shortcuts; Linux uses XDG Desktop Entries and GIO.
Empty search keeps all indexed applications. Startup, periodic and manual
scans run in the background. Local actions require no account or server.

Ctrl+Alt+Space activation is implemented for Windows/X11; Wayland global
shortcuts are pending. The list currently uses initials/favorite markers,
not OS application icons. AI, sync, Docker extensions and macOS-specific local
tools are not connected to this entry. No new extension execution/permission
boundary is introduced. Phone/tablet clients remain deferred. Native display,
GPU, IME, accessibility and clean-system acceptance are not established by a
container build. See [platform setup and feature matrix](cross-platform.md) and
[actual verification](evidence/2026-11-12-cross-platform/README.md).

Linux Xvfb rendering was verified with Mesa 25.0.7 software Vulkan on Debian 12
ARM64. Mesa 22.3.6 produced black frames in both this client and GPUI's minimal
example; updating the test driver fixed the same executable. Automated Linux
acceptance now rejects blank content as well as checking data and actions.

### 2026-11-12 — Complete launcher application list

Empty search retains every indexed application. Favorites and recently used
items remain first; unused apps appear alphabetically under Applications.
The previous eight-suggestion cap no longer drops applications, and name searches
no longer stop at 64 results. Applications, Suggestions and the existing sections
follow the saved English, 简体中文, 繁體中文 or 日本語 language.

The launcher scans `/Applications`, `/System/Applications`,
`/System/Library/CoreServices/Applications` and `~/Applications`, including deeply
nested folders. It does not descend into app bundles or directory symlinks.
Background refresh adds installed apps and removes confirmed missing bundles.
Bundles elsewhere on disk are outside this scan; this is not a whole-disk app
inventory. See [native acceptance](evidence/2026-11-12-all-applications/README.md).

### 2026-11-12 — Scoped domain completion

General Settings saves Compact (680×440), Standard (750×475) or Spacious
(900×600) window sizes and applies them immediately and after restart. Form
controls grow with the window; long launcher titles expose their full text in
tooltips. Native acceptance covers compact/dark, standard/light and spacious/dark
settings, search, actions, list/grid/detail and forms. This is three presets,
not arbitrary theme/layout customization or multi-display endurance acceptance.

Search normalizes Unicode NFKC and case, ranks whole tokens and multiword token
prefixes, accepts bounded Damerau typos and deduplicates repeated app/file/extension
targets. A 10,000-entry synthetic relevance test covers reversed words, typos,
fullwidth/decomposed text, duplicates and nonsense; it does not establish real
library latency on every Mac. Existing alias, pinyin, usage and favorite ranking
remain. Calculator History saves the latest 100 copied calculations locally,
supports recopy/reorder, single delete and clear, and stays outside private sync.

The AI server exposes an authenticated model allowlist from `XCAST_AI_MODEL` and
`XCAST_AI_MODELS`. The native conversation form selects a model; saved follow-up
and retry retain it. Unknown models fail before quota/provider calls. Retry
replaces the last turn instead of duplicating context; stop discards late chunks
and clears the pending status. Acceptance uses an owned SSE provider, not a
commercial provider or multimodal/tool-calling workflow. The local Docker server
has no provider configured; ordinary local tools remain account-free.

Docker Diagnostics checks CLI/daemon readiness under an eight-second deadline,
with retry, Docker Desktop, installation and connections actions. The independent
SDK [GitHub Repository Search](../extensions/examples/github-search/README.md)
is an account-free Docker example with bounded public search, loading/error/retry,
open and copy actions. Real GitHub/container protocol acceptance does not certify
all third-party packages or real publisher adoption. SDK source is bundled,
not published to npm. Host capability consent is not OS sandboxing: extension
processes retain their container/Node filesystem and network access.

Private sync now includes favorites/aliases with per-field pending changes and
compare-and-swap acknowledgement. Hotkeys and usage counts stay local. Alias
collisions roll back the page/cursor and require resolving the conflicting alias
before retrying. E2EE protects settings contents and identifiers when enabled;
matching launcher IDs are required between devices, and app paths may differ.
Window sizes, calculator history and AI history are not synced.

New native controls/messages are translated into English, 简体中文, 繁體中文 and
日本語; catalog checks preserve template placeholders. Native four-language
acceptance verifies saved language/size, immediate application, restart and the
General/Calculator/Docker pages. Extension-authored text and raw diagnostics
may retain their source language; human proofreading is still separate.

See the [scoped plan](domain-completion-2026-11-12.md) and
[verification evidence](evidence/2026-11-12-domain-completion/README.md).
Physical keyboard/IME, human VoiceOver, clean-Mac acceptance and notarization
are explicitly deferred by the user. Public hosting/operations and full Raycast
parity are not established by this delivery.

### 2026-11-11 — Private AI history and host OAuth broker

AI history now uses authenticated encryption with an independent random Keychain
key; it is separate from private-sync recovery keys. Valid legacy plaintext is
atomically migrated without a plaintext backup; invalid data or unavailable keys
fail closed and preserve the original file. Conversation actions allow disabling
saving (persisted across restart) and clearing all saved/current history. Disabling
saving retains existing encrypted history until cleared. File deletion cannot
erase filesystem snapshots, prior backups or provider copies. Prompts still go to
the selected team/server AI; this is local-at-rest encryption, not AI E2EE.

Docker `OAuth.HostClient` keeps codes/verifiers/tokens in the host, limits requests
to declared scopes/origins/path prefixes/methods, blocks redirects/private IPs,
pins resolved addresses, and refreshes once after a 401. The approved API server is
a trusted token recipient; literal echo detection cannot contain a malicious
provider. Native **Extension Authorizations** supports disconnect and durable
revocation retries. Local blocking precedes networking, and stale refresh cannot
restore a disconnected grant. Raw-token APIs require separate `oauth.raw-tokens`
permission and high-risk consent. This intentionally tightens old Docker callers;
local account-free features remain usable. See [authoring and limits](docker-extensions.md#declared-host-oauth)
and [verified evidence](evidence/2026-11-11-private-history-oauth-broker/README.md).

### 2026-11-11 — Search settings, AI conversations and declared Docker OAuth

Settings → File Search saves up to 16 existing directories, offers a native
directory picker, reset to Home and Spotlight indexing diagnostics.
`XCAST_FILE_SEARCH_ROOTS` still overrides saved directories. This uses Spotlight
and existing macOS file permissions, with at most 1,000 results per search.

SaaS AI now streams responses, retains local conversations and supports follow-up,
stop and deletion. History is bounded to 20 conversations, 40 messages each,
50,000 bytes per message and a 4 MiB file; older conversations may be evicted.
Only the selected conversation is sent to its original server/team. History is
encrypted locally with mode 0600 and an independent Keychain key, outside sync/E2EE; stopping discards late chunks
but cannot promise that the provider stops processing. A corrupt history file
is preserved and blocks new history writes until repaired or moved.

Private Sync → Encryption Settings → Export Recovery Key… writes a new mode-0600
file through a native save panel; existing files and symlinks are not overwritten.
The CLI equivalent is `encryption export-file PATH`.

Docker extensions may request host OAuth only with `oauth` permission and
manifest-declared `xcastOAuth` providers. The native session prompt identifies
the connection, extension, client, endpoints, scopes and API rules. Tokens stay
in the host unless separately approved through `oauth.raw-tokens`. Only declared endpoints/client IDs and
prepared loopback PKCE callbacks are accepted. Keychain namespaces bind runtime
identity/credential, extension ID and the full provider declaration. This does
not add a general host network grant or establish real-provider compatibility.
See the [authoring guide](docker-extensions.md#declared-host-oauth) and
[verification and limits](evidence/2026-11-11-config-ai-oauth/README.md).

### 2026-11-11 — Usability and navigation

Returning from a built-in page restores the root search query and selected entry
by ID. Command Settings retains its filter and selected row after opening,
saving or backing out of command preferences. The header back button shares the
Escape navigation path and is available on Clipboard History and file search.
Settings search accepts multiple words across titles, descriptions and explicit
English/Chinese/Japanese keyword aliases, independently of the displayed language.

Extension primary actions now respond to mouse clicks as well as AX activation;
AX submission executes the action even while a multiline field is focused.
Actionless views and empty action-filter results expose no unavailable primary
action. The Actions panel sits above the footer so its search field cannot cover
the footer buttons; those buttons remain clickable while the panel is open.
Account, team and billing pages show readable summaries, with allowlisted account
fields and real entitlement usage, instead of raw account/billing JSON or team IDs.
Long metadata values use an ellipsis within their column; their full text remains
available through the tooltip and accessibility tree.

Native mouse/AX acceptance, appearance captures, package tests and the local
Release replacement are recorded in the [usability evidence](evidence/2026-11-11-usability/README.md).
The Release fixture passed on rerun, and a navigation loop passed 25 rounds;
initial intermittent command-preferences navigation failures remain unexplained
and are retained in that evidence.
These changes require no account for local features and do not alter extension
permissions. They do not establish full Raycast parity, physical-keyboard/IME
acceptance or a complete human VoiceOver review.

### 2026-11-11 — Third-party ecosystem operations

The Docker server now serves a four-language developer/operator console at
`/store`. Archive and digest-pinned OCI submissions begin pending, require an
independent operator's approval, and enter the signed catalog at their highest
approved SemVer. Developers manage public profiles and withdraw their releases;
operators approve/reject, take down/restore, resolve private reports and inspect
a paginated audit log. Reasons and optimistic revisions are mandatory for decisions.
Each publisher has 20 pending slots; reporters have 100 open slots. Concurrent
approval/report decisions and quota submissions have real PostgreSQL acceptance.

The 007 migration preserves existing public versions as approved with an explicit
legacy reason and grants no operator roles. Public archives now use `no-store`
and return 404 after withdrawal. Previously cached content, installed code, signed
indexes accepted within 24 hours, and direct OCI digest pulls cannot be revoked
by this console. Taking down one version may reveal an older approved version;
package-wide suspension is not implemented. Operators must inspect code/images;
there is no automated scan, OCI mirroring, or security certification. Native Node
and Docker runtime permissions are unchanged. Local features still need no account.

Server tests, isolated API/migration/concurrency checks, full Docker restart/key
persistence, browser developer-to-operator flows, four languages, responsive
light/dark captures and dialog keyboard focus checks are recorded in the
[operations evidence](evidence/2026-11-11-ecosystem-operations/README.md).
The SDK remains repository source; public hosting and actual external developer
onboarding/continuous operations are still deployment and human work.

### 2026-11-11 — Languages and local Docker cloud

Settings now offers System, English, 简体中文, 繁體中文 and 日本語. The saved
language applies to native host controls, built-in search labels, settings,
Store/account views and authorization prompts. Localized built-ins are searchable
without changing their stable identifiers. User content, application names and
extension-authored text remain intact; raw provider/server/OS diagnostics may
remain in their source language. Translation catalog validation checks nonempty
values and preserved placeholders; native acceptance covers all four languages,
search and restart persistence. Human linguistic review remains open.

**Cloud Services** saves a non-secret server URL and catalog verification key;
HTTPS origins or loopback HTTP are accepted. Explicit environment settings take
priority. Login tokens remain in Keychain, bound to their server. Connecting alone
does not upload a library or enable automatic sync; local use needs no account.
`scripts/local-cloud.py --connect` starts the local Docker API, PostgreSQL and
persistent OCI registry, preserving existing secrets and data.
After local Keychain unlock, private-sync acceptance passed on the installed
production executable: two-desktop changes/deletion, Keychain credential priority,
account isolation, network-failure retention/retry, concurrent-run exclusion and
logout/opt-in persistence. All 312 workspace tests pass, including real Keychain
checks and an isolated malformed-session/fallback regression. See the
[current evidence](evidence/2026-11-11-local-cloud/README.md).

Authenticated publishers can publish digest-pinned container manifests to the
signed catalog. Native Store discovery, install, command execution, update and
restart persistence passed against real OCI images. Updates use the existing
volume-copy/rollback mechanism. The local registry binds to loopback and has no
registry authentication. Remote TLS/authentication, hosted operations and third-party adoption remain
separate work; local moderation is covered by the subsequent operations pass above; this is a working local publishing
loop, not an already populated public marketplace. The SDK remains bundled source.
Container workers are untrusted. They share their container with the gateway;
host access follows XCast's existing explicit authorization boundary, not an
additional sandbox guarantee. See the [local-cloud evidence](evidence/2026-11-11-local-cloud/README.md),
[self-hosting guide](self-hosting.md) and [publishing guide](extension-registry.md).

The native interface now shares a neutral dark palette and compact typography
across search, action panels, extension lists, grids, details and forms. Search
shows native application/file icons asynchronously and places installed tools
ahead of configuration commands for an empty query. Grid symbols use Retina
rasterization and a 64-point preview; form checkboxes display their labels.
The note footer's Save Note button and its accessibility action both persist
edits. Desktop build, 238 package tests and eight native window captures with
search, note-save and form checks are recorded in the
[interface evidence](evidence/2026-11-11-interface-polish/README.md).
This is a visual refinement, not a claim of pixel parity with Raycast; keyboard,
IME and full screen-reader traversal were not revalidated in this pass.

The next interaction pass adds a shared **⌘K** action panel to main search,
including filtering, persistent favorites, Show in Finder and item-specific edit,
delete and snippet-keyword actions. Empty-query results group Favorites,
Suggestions and Commands; suggestions sort by recent use, then launch count.
All favorites and built-in commands remain available, with up to eight suggestions;
nonempty queries return up to 64 matches. Usage and favorites are local SQLite
records, excluded from sync, and require no account. Successful action dispatch
records use, not proof that an external application completed its work.
Snippet-keyword assignment now uses **⌘⇧K** to leave ⌘K available for actions.
Standalone Detail metadata uses a right sidebar, and search/extension views share
a compact footer. The [interaction evidence](evidence/2026-11-11-launcher-interactions/README.md)
records 50 core and 239 desktop tests, nine native captures, favorite restart and
launch-recording checks. These changes do not establish full Raycast parity;
keyboard/IME and human VoiceOver testing remain outside this pass.

The preferences pass adds **XCast Settings** from the footer, search and **⌘,**.
General saves local System/Dark/Light appearance and return-to-search behavior;
the hub links existing shortcut, clipboard, expansion, Docker, update and sync
settings. Shared native surfaces, text, keycaps, toasts and built-in SVG symbols
follow the palette. Metadata and accessory defaults follow appearance while
explicit extension colors remain authored. The action panel fades in over 120 ms
unless macOS Reduce Motion is enabled. Empty search results have no open/actions
controls. Local features continue to require no account.

The shared editor adds Option word movement/deletion, Command line
movement/deletion, Shift selection and bounded undo/redo. Password fields do not
retain edit history; replacing a field resets it, and marked composition shares
its initial snapshot. These paths have unit coverage; this pass does not establish
physical-keyboard or real IME acceptance. The
[preferences evidence](evidence/2026-11-11-preferences/README.md) records the
scope, native captures and remaining limits. Extension permissions and runtime
boundaries are unchanged.

The next local completion pass adds cached title/subtitle/note search terms,
Chinese full-pinyin and initial matching, English word initials and multiword
matching. Exact aliases and titles rank before prefix, substring and fuzzy
matches; favorites and usage break relevance ties. A changed root query resets
selection and scrolling to the first result. Arithmetic such as `2+3*4` works
without `=`; plain numeric application names remain searchable. This is a
deterministic local ranking, not personalized semantic search or polyphonic
Chinese disambiguation.

**Configure Alias & Shortcut** in root actions and **Command Settings** in
Settings save local per-command aliases and global shortcuts. Aliases are
case-insensitively unique; shortcut conflicts retain the prior binding. Launcher
and command bindings update immediately, with registration rollback if saving
fails. The settings list also exposes stale saved command preferences for
cleanup. Aliases, shortcuts and usage are local, excluded from account sync.

Local-extension OAuth loopback requests now reserve their listener before
building the authorization URL. Default requests use an ephemeral port;
explicit `http://127.0.0.1:<port>/callback` redirects fail before opening a browser
if occupied. Reservations belong to one session, expire after 120 seconds,
are consumed once and are capped at eight. The provider must accept the chosen
redirect; providers requiring a fixed registered port still need explicit
configuration. Existing PKCE, state and callback-route validation remain.
Docker extensions now have a separate declared-provider host OAuth path,
documented [above](#2026-11-11--search-settings-ai-conversations-and-declared-docker-oauth).

`node scripts/create-extension.mjs my-tools` scaffolds a permission-free
`@xcast/sdk` List extension; see the [authoring guide](docker-extensions.md).
The SDK remains bundled source, not a published npm package. The
[completion evidence](evidence/2026-11-11-gap-completion/README.md) records
tests, real-Docker scaffold execution and native acceptance. These scoped
changes do not establish complete Raycast feature or experience parity.

Interactive text templates preserve an editor's CR/LF normalization of Return
while still checking the exact keyword, target field, full text and selection.
The CR/LF regression passes the helper self-test, all 284 workspace tests and
native retesting in the [template evidence](evidence/2026-11-10-text-templates/README.md).

The Docker extension runtime and desktop client use an independent HTTP/JSON
protocol with a bearer token. The supplied Compose example runs one built-in
extension per container with resource limits, without a Docker socket or host
directory mount. The extension and gateway share a container; this is not a
strong process isolation boundary between them, and the container has network
access. A manifest permission is only a request: the native client defaults to
denying host operations. Declared `clipboard.write` requires an explicit local
per-session prompt; declared `browser.open` requires a separate confirmation for
each absolute HTTPS address. The confirmation displays connection identity and
the full address in a scrollable area. Only the initial URL is validated;
browser redirects and private-network destinations remain possible. Declared
`files.read` is limited to regular files selected in that session's native picker,
512 KiB per read and 64 paths; declared `clipboard.read` returns only current
plain text up to 128 KiB. Both require a separate native confirmation for every
read and cancel with the session. Selected files use retained read-only handles,
so replacing a path does not authorize a different file. In-place edits remain
visible; directory-write races are not a promised strong boundary. Native
Docker acceptance passed file/clipboard denial, allowance and repeat prompts,
HTTPS denial/allowance and session-close cancellation; see the
[scoped evidence](evidence/2026-11-10-docker-host-capabilities/README.md).
Other host capabilities remain
denied. The token may be stored locally in
plaintext with mode 0600. The account service is separate. See
[Docker extensions](docker-extensions.md) for configuration and limits.
The client supports multiple separately configured Docker runtime connections,
with per-connection catalog refresh and removal. The extension window displays
the clipboard permission decision and can end the active session locally.
The final bundle passed single-connection discovery/view, permission denial and
allow, session close/cancel, and disconnect recovery. Two actual containers with
same-name commands remained distinct in native search; per-connection failure
preserved the other catalog. Native edit/refresh/remove also passed while
preserving the other connection. A no-cache image build using the default npm
registry and authenticated container lifecycle checks also passed. A separate
container check verified default ten-minute idle session and worker cleanup
without changing timeout settings.
Editing or removing a connection from a different process does not revoke an
already running session; end that session to discard its in-memory grant.

Native **Docker Extensions** also manages local containers built for the XCast
protocol: install a named image, upgrade to another version and roll back to the
retained previous container and its data. It generates tokens, binds only loopback,
stops the current container and copies its data to a separate volume before
starting an upgrade, then checks authenticated discovery before accepting the
new version. Failed upgrades restart the original container with its original
volume. Rollback requires confirmation and restores the previous volume; newer
writes remain in the newer version's separate volume. Legacy shared-volume
rollback is rejected because past data cannot be reconstructed. Docker must be
installed locally; external connections and the manual Compose workflow remain
available. See [the container guide](docker-extensions.md#native-container-management)
for the actual host/Docker permission boundary.
The earlier rebuilt bundle passed native install, persistent retry, discovery, upgrade,
rollback and failed-upgrade recovery against a real Docker daemon; a synthetic
data-volume marker survived each transition. Docker daemon unavailability
temporarily withholds connection edit/remove controls to protect managed tokens.
The subsequent [data rollback acceptance](evidence/2026-11-10-container-data-rollback/README.md)
passed on the rebuilt standalone bundle: upgrade copied v1 data to a distinct
volume; cancelling rollback preserved v2 writes; confirmed rollback restored v1
bytes and excluded v2-only files. A bad upgrade wrote into its copy before
exiting, and the original container recovered with its original bytes. All 265
workspace tests passed. Manual Compose still requires independent data backups.

The subsequent [container recovery acceptance](evidence/2026-11-10-container-recovery/README.md)
passed on the standalone bundle with 269 workspace tests. Native **Restart or
Recover Container** restored stopped and interrupted-name instances. Failed
recovery of a bad current version preserved both backup containers and the
original data; confirmed rollback then restored the old service and authenticated
discovery. Conflicting names require manual inspection. No data volume is deleted
by these recovery operations.

Native **Manage Retained Data…** lists only owned data volumes unused by any
container. Permanent deletion requires confirmation and repeats ownership and
reference checks; it removes only the selected volume without force or pruning.
Snapshot helpers now have a 15-minute timeout; ordinary Docker commands retain
60 seconds. [Native acceptance](evidence/2026-11-10-retained-volume-slow-copy/README.md)
passed a 66.82-second controlled copy with equal data hashes, reference filtering,
cancelled deletion and deletion of only the selected orphan. An earlier upgrade
wait exceeded 180 seconds without an identified cause. A subsequent
[diagnostic reproduction](evidence/2026-11-10-upgrade-timeout/README.md) also timed
out with the target image and new volume active, while the UI showed Upgrading.
Multiple later attempts passed; the failed wait remains unresolved. A separate
readiness-budget defect is repaired: Docker status queries and authenticated
catalog requests now share the remaining 20-second verification budget, including
response-body waits. Slow-Docker and stalled-body regression tests pass; cleanup
and synchronous scheduling may add small overhead. Copying, upgrade recovery and
the complete upgrade have their own existing time limits. This does not establish
the historical UI timeout's cause. Arbitrary large-volume
performance remains unproven. HTTPS confirmation passed the scoped native
acceptance linked above.

The multi-file clipboard writer now materializes standard file URL representations
before its short-lived JXA process exits. A general-pasteboard product reproduction
and native Swift comparison isolated the second-URL loss; the repaired writer
preserved both standard URLs across processes while retaining privacy markers.
The final standalone bundle also passed native PNG and two-file history paste
into an actual target, with both standard file URLs present, and configured source
exclusion. Search was set through the native input control to avoid the current
IME consuming its spaces; the real global shortcut still captured the paste target.
Clipboard acceptance now makes a private durable backup before writing, restores
only data it can identify as owned, and verifies item/type/byte equality. The
earliest lost pre-test state is unavailable; a later backup cannot recover it.
See [the repair evidence](evidence/2026-11-10-container-clipboard-repair/README.md)
for build checks and scoped native results. The original 249/250 Bridge failure
is now identified as a FilePicker test's initial-autofocus event expectation.
The existing correction passes; restoring the old steps reproduces the failure
in isolation, and the current full suite passes 250/250. See the
[recovered evidence](evidence/2026-11-10-bridge-recovered/README.md).
Future failures have full-log capture with timeout cleanup.

Automatic snippet expansion now renders argument forms and `{clipboard}` in
addition to date/time tokens. Values are inserted once as literals; rendered
output is bounded to 16,384 UTF-16 units. Clipboard templates use only current
plain text, respect privacy markers and leave the clipboard unchanged. These
paths retain the keyword until the host responds and require the same writable
AX field, original text and selection before replacing it. Escape, changed text,
unsafe input or loss of the target cancels; unsupported fields have no blind
backspace fallback. Native calls are checked separately, not atomically. Core
and host protocol tests pass, as does scoped native acceptance for Space/Return/Tab,
cancellation, changed targets, secure fields and exact clipboard restoration.
Physical keyboard and marked IME remain unverified. See
[Text Expansion](text-expansion.md) for the exact permission boundary.
The broader [native regression](evidence/2026-11-10-native-regressions/README.md)
passes offline search/recovery, script arguments/refresh, Pinyin composition in
search/actions/forms and default accessibility checks. The ordinary-expansion
full rerun and five maximum-body repeats pass; an initial 15-second maximum-body
timeout's exact cause remains unconfirmed. A controlled startup configuration
race was subsequently reproduced and repaired: unchanged configuration is no
longer resent while the helper is starting, avoiding cancellation of an active
insertion. Real configuration changes still cancel insertion. The sender
regression passes. A second controlled failure identified matcher resets during
temporary AX query failures while replaying consecutive expansions. Matching state
is now retained while paused until the same field is verified; real focus changes
and the five-second deadline still cancel and clear it. The helper regression and
same controlled native scenario pass. The rebuilt bundle passes all 14 native
ordinary-expansion cases and five further maximum-body repeats. A separate missing final buffered character
remains unconfirmed; see [diagnosis evidence](evidence/2026-11-10-expansion-timeout/README.md).
The acceptance runner now waits for the helper's initial active configuration and
the owned editor's focused text field before typing, instead of helper PID alone.
This does not acknowledge later configuration revisions or establish the earlier
empty-output or missing-character cause.
An earlier probe-free bundle passed 14/14 ordinary-expansion checks after an
earlier unexplained Tab failure. Optional owned-editor diagnostics now record
secure-input booleans per received event and every 100 ms, without key values.
A temporary helper passed 30 alternating Tab/Space trials with no true secure-input
samples; the packaged helper is covered by the separate full suite. The earlier
Tab failure lacked input-time secure-state records and remains unconfirmed. See
[final validation](evidence/2026-11-10-expansion-timeout/final-bundle-validation.json).

A later controlled busy-editor reproduction identified a separate loss path:
an AppKit editor stalled for 1.5 seconds while consuming the first long body,
and the former one-second AX deadline discarded the buffered next expansion.
The deadline is now five seconds; input remains paused until the same safe field
is verified. The diagnostic scenario passed three times after the change.
The host also queues configuration and interactive replies through one bounded,
ordered writer rather than synchronously writing the helper pipe on the UI thread.
Queue saturation/disconnection stops the helper; asynchronous write errors are
detected by the next reconciliation or response. This does not establish the
historical empty-output, missing-character, Tab or Upgrading causes. The acceptance
runner now verifies actual editor foreground and secure-input state before typing;
AX field focus alone was insufficient in a no-XCast control. See
[current recovery evidence](evidence/2026-11-11-expansion-recovery/README.md).

The `--standalone` local bundle includes Node, bridge dependencies and four
native helpers and is ad-hoc signed; an earlier copied bundle ran with Node removed from
PATH. Its bundled Node/bridge execution, persistence and GUI process liveness
passed; helper execution and window visibility were not established. The source
checkout was still present. Clean-Mac execution, Gatekeeper,
Developer ID and notarization have not been verified. The latest rebuilt bundle
passes [static preflight](evidence/2026-11-10-standalone-preflight/README.md) and
the [runtime retest](evidence/2026-11-10-standalone-runtime/README.md), including
bundled Node/Bridge execution in the same process, isolated extension storage
and GUI process liveness. An unusually deep test data directory exceeded the
UNIX socket path limit; a short private temporary directory passed.

The current release build also passed [GUI performance measurements](evidence/2026-11-10-release-performance/README.md)
with 10 launches and 20 searches per group. Median startup/search was
277.92/128.10 ms with 10,000 synthetic entries and 267.21/147.20 ms with a
148-entry real-library copy. These measurements include AX automation overhead;
operating-system caches were not cleared. The real sample does not establish
large-library performance.

The launcher now exposes **Launcher Shortcut** and a `launcher-shortcut` CLI;
saved changes apply after restart. Application discovery runs in the background,
refreshes every 60 seconds and removes confirmed missing indexed apps; the
`applications-refresh` CLI requests a refresh. Real-session shortcut activation,
restart persistence, conflict warning and Alt-Space fallback passed on the
rebuilt bundle. A local `global-hotkey` 0.9.0 patch uses macOS exclusive
registration because ordinary registration can succeed without delivering the
occupied shortcut. Background index startup and periodic addition/removal also
passed; see the [integration evidence](evidence/2026-11-10-independent-integration/README.md).

## Current authoritative status (2026-11-10)

This summary is authoritative for the current implementation. The dated notes
below are an implementation log and may describe an earlier state; they do not
override this summary or constitute a claim of complete Raycast SDK parity.

The earlier text-template build passed **284 workspace tests** (49 core,
230 desktop, 5 server) and scoped native acceptance recorded in the
[template evidence](evidence/2026-11-10-text-templates/README.md).
Earlier release checks are recorded in [release evidence](evidence/2026-11-10-release-checks/README.md).
Automatic updates use pinned Sparkle 2.10.1, immutable build-time feed/key,
signed feed/archive enforcement and default-off persisted settings. Disposable
native acceptance passed installation/relaunch, tampering rejection and failure
recovery; see [automatic updates](automatic-updates.md). A normal local bundle
requires no update feed or account.

The launcher now publishes AX semantics from the existing 150 ms main loop,
independently of rendering, using the shared mode label. Semantics-only snapshots
preserve geometry when unchanged; changed snapshots remove disappeared nodes and
clear old geometry until a render repopulates it. Render snapshots always rebuild
geometry, while notification behavior retains its existing default. The native
assertion harness failed its retained-frame check on the old implementation and
passes on the new one. A strict occlusion regression failed on the old bundle
because AX remained stale for ten seconds after authenticated upgrade readiness;
the [preceding bundle](evidence/2026-11-10-upgrade-timeout/attempt-28.json) passed
the strict occlusion regression in 69.350 seconds. The current bundle adds a
same-batch AX focus/set fix, passed a previously failing regression, strict signature
verification and 291 serial workspace tests (49 core, 237 desktop, 5 server); see
[build evidence](evidence/2026-11-10-upgrade-timeout/final-batch-build-validation.json).
A pure AX test reproduced the issue on the old bundle. After unlocking, debug and
the final bundle each passed ten pure AX focus/value batches, including persisted
field values. Human VoiceOver acceptance remains pending. A [snapshot parsing microbenchmark](evidence/2026-11-10-upgrade-timeout/snapshot-parse-benchmark.md)
does not measure the end-to-end large-view update cost. Current system secure input is enabled, so final 15-case keyboard
and post-fix template GUI checks remain pending; the default accessibility-window
check exited at its secure-input preflight without injecting keys or yielding a new
GUI acceptance result. Earlier native results describe their historical builds.

The [native accessibility bridge](accessibility.md) now publishes launcher and
notification semantics, precise navigation/hit bounds, secure text and selection,
form traversal, editable notes/arguments and separate Detail/metadata/preview
controls. [Native acceptance](evidence/2026-11-10-accessibility/README.md) includes
real VoiceOver cursor traversal and actions, forward/reverse keyboard navigation,
filtered actions, native chooser cancellation, long/empty/loading/error content
and notification focus/teardown. This is scoped automated acceptance on this Mac,
not a blanket accessibility certification or an exhaustive human listening audit.

The [formal source security review](security-review-2026-11-10.md) fixed unbounded
host work/session creation, blocked worker writes, broker shutdown held by escaped
descendants, process registry cancellation/identity races and missing host approvals
for Launch Services and Trash. Extensions now need native confirmation to open
local files, applications, custom URL handlers or an explicit application, and to
move paths to Trash. Default-handler HTTP(S) opens without embedded credentials
remain prompt-free. These deliberate permission differences apply to SDK actions
as well as direct host API calls. The preceding [integration evidence](evidence/2026-11-10-independent-integration/README.md)
records **258 workspace tests** (46 core, 207 desktop, 5 server), **250 bridge
tests**, **9 runtime tests**, and an ad-hoc signed standalone bundle.
Extensions still require publisher
trust: broad Seatbelt reads, host HTTP/private-network access and user-approved
process execution remain material capabilities. Signatures authenticate registry
metadata, not code safety. Complete escaped-descendant containment, independent
penetration testing, Developer ID/notarization and clean-Mac distribution remain
unaccepted. Earlier counts below describe preceding deliveries.

The latest [measured-alignment/USB evidence](evidence/2026-11-08-phase-b-metadata-usb/README.md)
records Markdown heading/divider, DatePicker radius and ActionPanel row/keycap
alignment, plus native empty-section and separator-placement fixes. A new
scroll-edge assertion first fails, then passes after moving top padding into the
scroll viewport; root/submenu/last-row measurements remain unchanged. Desktop
**159/159**, build/ad-hoc bundle, fmt and clippy (existing warnings) pass.
Ten serial native batches pass on the pre-scroll-edge bundle; the final bundle
then passes the focused panel comparison, full ActionPanel and real system
Pinyin suites. This is a debug development bundle, not distribution signing.
The synthetic wheel helper now lives 100ms after asynchronous HID posting;
48/48 first-event trials passed before the final padding-only change, and the
full ActionPanel wheel check passes afterward. This is a tested mitigation,
not an established macOS root cause or physical-trackpad guarantee.

The mounted `/Volumes/test` is Journaled HFS+: valid-name operations pass, but
invalid filename bytes become ASCII percent sequences in actual directory
entries. It cannot validate real non-UTF-8 native operations; no disk or
permission change was made. The connected REA server is Linux/arm64 and cannot
access the Mac target or perform native macOS observation; no REA rendering
conclusion is claimed. Full material/font/spacing/footer and all-combination
visual parity remain open. Prior cross-Space/shared-Space geometry acceptance
retains its recorded scope. Per the user's 2026-11-08 instruction, unfinished
Phase B work is [deferred, not completed](phase-b-deferred-2026-11-08.md).
Phase B3 (Extension Store) now includes a signed online catalog, native search,
install/update/remove, local registration and offline management. The self-hosted
[registry](extension-registry.md) offers anonymous catalog/download access and
authenticated publishing with package ownership and immutable increasing versions.
Clients pin the registry public key, verify the exact signed bytes, reject stale
catalogs and validate archive length, SHA-256, paths and declared command files.
Managed updates/removal reject running workers, retain saved extension data, and
recover interrupted mutations on the next startup. Recovery does not guarantee
power-loss durability. A signature authenticates metadata, not code safety.

The [production release workflow](macos-release.md) packages Node, the bridge and
four native helpers,
requires Developer ID signing and accepted notarization, then staples and checks
Gatekeeper. Actual production signing is blocked on this Mac by the absence of a
valid Developer ID identity. SaaS production deployment and GitHub Actions remain
unstarted. Delivery continues through local commits only.

[Store integration evidence](evidence/2026-11-09-store-online/README.md) records
**34 core, 171 desktop and 4 server** workspace tests, **250 bridge** tests,
and disposable PostgreSQL publishing plus desktop CLI catalog/search/install/
update/remove acceptance. Subsequent [unlocked native acceptance](evidence/2026-11-09-store-native-acceptance/README.md)
passed online install/update/remove confirmations and offline/local management,
closing the earlier locked-console gate. The latest
[sharing-revocation delivery](evidence/2026-11-09-sharing-revocation/README.md)
records **217 workspace tests** and Docker/native acceptance. Actual Developer ID
signing, notarization and clean-Mac execution remain unverified.

[Domain continuation acceptance](evidence/2026-11-09-domain-completion/README.md)
adds actual Raycast comparison for separator-only MenuBarExtra sections and a
running local Docker service at `http://127.0.0.1:8787`. Two-desktop private sync,
signed-catalog verification, database/key persistence across container restarts
and backup restoration into a separate database passed. No permanent account was
provisioned. This local service does not establish hosted SaaS readiness.

Private sync now uses Keychain-first authentication, with environment fallback
only for a missing Keychain item. The **Private Sync** command offers **Sync Now**
and default-off, persisted background sync while XCast is open, one minute after
each completion/failure. Logout disables automatic runs. Binding uses the server
URL and authenticated account ID, with a conservative legacy-token upgrade.
Concurrent CLI/background runs are excluded; conflict preservation and cursor
advancement are atomic. All **225 workspace tests** pass. The
[private-sync evidence](evidence/2026-11-09-private-sync/README.md) distinguishes
Docker/runtime checks from its earlier locked-console gate. The current
[sync-security evidence](evidence/2026-11-09-sync-security/README.md) closes native
control/screenshot acceptance, adds opt-in E2EE with recovery and named expiring
sessions with rename/revocation/logout, and records **230 workspace** and
**250 unchanged bridge** tests. Local SQLite, sharing and AI remain outside E2EE;
keys stay in Keychain. Production distribution remains deferred.

The preceding [unlocked native evidence](evidence/2026-11-08-phase-b-unlocked/README.md)
retains Detail header/back/onPop/Cmd-B and navigation acceptance. Numeric editable
dates plus a native calendar remain the user-selected behavior. Earlier evidence
and dated notes retain their original scope.

Cross-Space movement now uses a guarded private SkyLight operation. SDK-driven
moves to an active Space on the other display and an inactive Space on the same
display passed independent destination screenshots/OCR, membership checks and
restoration. This supersedes the earlier failed experiment and explicit rejection.
Physical two-display acceptance passed negative origins, different scale factors,
external positions below the built-in display and near its edge, returning to
the built-in screen and original geometry. With separate Spaces disabled by the
user, [shared-Space acceptance](evidence/2026-11-07-phase-b-shared-spaces/README.md)
now passes the tested `(-400,100) 600×300` straddling rectangle, matching SDK and
independent AX geometry, owned-window capture and original-geometry restoration.
AppKit's runtime `screensHaveSeparateSpaces` returns false. Ordinary two-display
moves also pass while preserving the shared Space identity. This acceptance is
configuration- and rectangle-specific: with separate Spaces enabled, AppKit
relocated the same request in the preceding run. Arbitrary rectangles remain
unverified.
Requested bounds now require stable readback; failure explicitly rejects and
verifies restoration of the original geometry, rather than reporting success.

Private Space ABI support is verified only on macOS 27.2 (26B123). Missing APIs
fail explicitly; moves require Accessibility permission and validated regular-app
windows/user Spaces. A three-second timeout can precede late asynchronous
completion. Combined desktop/bounds changes are not atomic and can partially
succeed before AX failure. No stronger cross-version guarantee is implied.

Native calendar with editable text, Quick Look host-SIGKILL cleanup,
Accessibility fullscreen restoration, live Chromium messaging and binary-path
transport retain their preceding focused evidence. APFS rejected creating an
actual non-UTF-8 filename. An owned temporary OrbStack mount exposed one created
by Linux: macOS listing/stat and SDK Buffer clipboard passed, but native
read/create/rename returned EINVAL, unlink reported success without deletion
according to the independent Linux oracle, and Trash rejected. Native operations
remain unaccepted. The HFS+ USB result above does not change that requirement.
The private pasteboard fallback preserves SDK URL bytes and
does not guarantee native opening. Full visual parity remains open (materials,
exact font metrics, Metadata/accessory spacing, footer and MenuBarExtra
combinations); normalized side-by-side images
record the current differences. The user has deferred these remaining Phase B
items and authorized starting the Extension Store. Its current implementation and
release-signing limitation are described above; commits are local only and GitHub
Actions has not run.

Implemented locally and covered by focused tests or isolated acceptance where
noted: extension-scoped Keychain-backed password/session handling; account
registration, verification and password reset; Stripe billing checkout
idempotency, concurrent request sharing, signed webhook replay protection,
out-of-order handling and non-entitling unpaid/async states; host-mediated
Raycast API and `@raycast/utils` subsets; and the documented React view,
callback, navigation, slot and form paths. SSE AI transport is implemented;
end-to-end provider acceptance is still in progress. React slots/forms have
focused bridge and native-window acceptance; complete visual parity remains
open.

Local features remain usable without a SaaS account. Extensions remain
untrusted processes with their documented host-mediated permission boundary.
External production OAuth consent/relay deployment, live Stripe payment and
webhook reconciliation, AI provider credentials, and macOS Accessibility,
Keychain, browser and other user-granted permissions are not implied by local
tests and require separate environment-specific acceptance.

The bridge currently covers every runtime value declared by the pinned
`@raycast/api` 2.11.1 declaration audit (`missing: []`) and the implemented
`@raycast/utils` surface is covered by focused bridge tests. This is an API
surface statement, not a claim of pixel-perfect native UI or of third-party
service parity. Extension model providers, OAuth provider presets, AI
streaming, `launchCommand`, menu-bar commands, and host-mediated callbacks
are implemented locally; provider consent, production relay, and OS-permission
acceptance remain deployment concerns.

`List` and `Grid` now preserve `SearchBarInterface.throttle` and coalesce
rapid `onSearchTextChange` events to the latest query after a short delay;
without `throttle`, callbacks remain immediate. The bridge regression covers
both collection types and verifies that concurrent input only delivers the
final query. This is callback timing compatibility; native search-bar visuals
remain host-rendered.

The nested runtime-member audit (`scripts/check-raycast-members.mjs`) also
passes the pinned declaration: 100 expected member paths with `missing: []`,
including deprecated `ActionPanel.Item`, `Form` item aliases, and the `Grid`
`Inset`/`ItemSize`/`Fit` enum values. Parser regressions are covered by
`scripts/check-raycast-members.test.mjs`; this verifies names only, not exact
behavior, rendering, permissions, or side effects.

An earlier root validation reached bridge 239/239 plus parser
4/4 (`/tmp/xcast-sdk-bridge-quicklook.log`), with icon tooltip hover/OCR acceptance
for List icons, Grid content and Grid accessory icons
(`/tmp/xcast-image-tooltip-final4.log`). The final DatePicker run also passed
direct `Action.PickDate` cancel/accept without an intermediate Form
(`/tmp/xcast-date-picker-final1.log`).

An earlier complete automated run passed bridge 239/239 and parser regressions
4/4, with workspace 173/173 (core 24, desktop 145, server 4), formatting,
strict export checks and the latest signed debug bundle passing
(`/tmp/xcast-sdk-final-bundle6.log`).
Focused native evidence additionally
passes Metadata accessories/TagList/root-empty callbacks and all SaaS launcher
surfaces. The SaaS run uses isolated test data/Keychain plus a loopback stub;
production OAuth/Stripe/AI parity remains outside scope. ActionPanel Cmd+K,
Escape, mouse/submenu callbacks, scrolling and dynamic `useActionPanel`
overrides now pass the focused real-window run
(`/tmp/xcast-action-panel-final2.log`; artifacts `/private/tmp/xcast-action-panel-window-vfndm43j`). MenuBarExtra primary/alternate callbacks, native
tooltips, title/loading updates and Option alternate selection now pass the
focused real-window run (`/tmp/xcast-menu-bar-template-native2.log`). A test-only
observer independently confirmed actual `NSImage.isTemplate` on initial and
asynchronously replaced status icons; complete visual parity remains open. The focused DatePicker flow
passes, but complete official interaction and visual parity remains open. The SaaS AI focused run uses a loopback stub and is not
production provider acceptance.

The all-surfaces SaaS native run is recorded at
`/tmp/xcast-saas-all-resume2.log` with artifacts in
`/private/tmp/xcast-saas-ui-i7rlbi9u`; it covered Account auth flows, Teams CRUD,
Billing checkout/portal and AI prompt streaming with isolated test data.

On 2026-11-06, password-preference migration was hardened so a successful
Keychain write is returned immediately during the same invocation even if the
macOS security daemon has not made the item visible to an immediate read.
This preserves the documented migration result under concurrent workloads;
the next invocation still reads from the extension-scoped Keychain. The
bridge suite passed 217/217 tests and the targeted desktop regression passed.

The isolated SaaS auth acceptance (`scripts/acceptance/saas-auth.py`) runs the
real server against a disposable PostgreSQL 17 container and a local mail
stub. It passed registration, verification token replacement/replay, login,
team creation, password reset replacement/replay, old-token revocation,
unknown-email responses, mail-failure rollback, concurrent single-use
consumption, and expiry checks. The container and server are removed in the
script cleanup path; this does not claim production email-provider delivery.

## 2026-11-06 — Window safety, shortcut acceptance and official comparison

[The continuation archive](evidence/2026-11-06-phase-b-continuation/README.md)
records the failed two-Space experiment separately from final-code verification.
The singular private movement symbol was absent on macOS 27.2 (26B123), and an
experimental plural call did not move the owned window. Its ABI was not verified;
neither movement call ships. Space enumeration and membership retain private read
APIs. Cross-Space movement is explicitly unsupported; this result does not establish
SIP as the cause. Same-Space bounds and fullscreen operations remain implemented.
Desktop validation precedes window mutation, and a native regression independently
confirms that invalid desktop rejection preserves fullscreen.

The acceptance harness now stops the SDK host before restoring the known owned
window even when no pending result arrives, records cleanup failure, and prints
PASS only after successful cleanup. Five isolated cleanup/outcome self-checks pass.
Real Cmd+G invokes each exercised List/Grid action once during the observed interval;
no production shortcut defect was reproduced.

The same synthetic sources were displayed in installed Raycast 2.11.1.0 and XCast.
Archived screenshots show side-by-side versus stacked Metadata, a compact versus
broad ActionPanel, and different date fields, List spacing and Grid label placement.
The official Date sample opened an expression dropdown, not a calendar; the native
XCast calendar remains the user-selected product behavior. The sample's past date
bounds and Node version below the official package minimum limit this comparison.
Temporary developer registration and added Spaces were removed. Complete visual
parity is not claimed.

Final desktop build, ad-hoc bundle, 152 desktop tests, formatting, clippy with
existing warnings, same-Space and fullscreen native regressions passed. Python and
Node syntax checks passed. Bridge 250/250, parser 4/4 and workspace 180/180 are the
preceding archive's results, not reruns in this continuation. Delivery is local
only; Phase B remains open and GitHub Actions has not run.

## 2026-11-06 — MCP install action and accessory semantics

`Action.InstallMCPServer` now matches the public Raycast 2.10.1 action shape
and routes through the host-owned `install_mcp_server` call. The host validates
stdio/SSE server fields, requires HTTPS for non-loopback SSE URLs, asks for
confirmation, and only records configuration; it never starts an extension-
supplied process. ImageLike `{ value, tooltip }` wrappers are accepted for
List icons and Grid content, and accessory dates/tags use compact relative
values (`now`, `1m`, `2h`, `1d`, etc.) while preserving ColorLike values.
Bridge coverage includes the install action and the existing focused suite.

MCP management is now available from both the launcher (`MCP Servers`) and
the CLI (`xcast mcp-servers list|export|remove NAME`). Export produces the
standard client shape: stdio entries contain only `command`, `args`, and
`env`; SSE entries contain `type: "sse"`, `url`, and `headers`. Export refuses
duplicate names from different extension registries instead of silently
overwriting one. Installation confirmation shows the extension directory and
the actual command/arguments or SSE URL, while secret environment/header
values are never shown. Registries are atomically written with mode `0600`.
The launcher can inspect, export, and remove installed configurations; a
launcher remove action is scoped to the selected registry source, while the
CLI `remove NAME` intentionally removes that name across registries. XCast
does not start MCP processes, connect to SSE servers, or execute MCP tools as
part of AI; users must export configurations to a trusted MCP client. Extension
workers remain untrusted and can only request this host-mediated installation
and management operation.

Focused MCP native acceptance passed cancellation without a registry write,
host confirmation, installation, CLI export/removal, reinstallation, and launcher
list/export/removal (`/tmp/xcast-mcp-final3.log`; artifacts
`/private/tmp/xcast-mcp-servers-window-m_czfht3`).

The bridge now implements `AI.experimental_decide` from the Raycast API
contract. It validates `noul`, `score`, and `choice` question schemas, sends a
strict JSON decision request through the existing host-mediated AI transport,
and validates the returned answer shape and numeric bounds. Provider
availability and model configuration remain host concerns; extension workers
still cannot access the provider directly.

Extension action shortcuts are intercepted before launcher text-editing key bindings. A matched extension shortcut (including `cmd-a`/`cmd-c`) wins; unmatched keys retain normal input editing behavior.

`Action.ToggleQuickLook` preserves List/Grid `quickLook` metadata and normalizes
string, UTF-8 Buffer and file-URL paths. The trusted host validates an absolute,
existing regular file before changing the preview. Each extension session owns
its `qlmanage -p` child: repeating the same canonical path closes it, selecting
another path replaces it, and normal session exit kills and reaps it. Closing a
preview independently permits the next action to reopen it. Invalid paths leave
the current preview intact. The worker cannot launch Quick Look directly.
Bridge and Rust regressions cover dispatch and lifecycle; native toggle,
replacement and Escape/session cleanup passed in `/tmp/xcast-quick-look-native2.log`
(artifacts `/private/tmp/xcast-quick-look-window-605a1uj8`). This does not establish
pixel-identical Quick Look UI or cleanup after forced host termination.
PathLike Buffers containing non-UTF-8 filenames are rejected by the JSON bridge;
arbitrary byte paths are not currently supported.

Window behavior: explicit `immediate`/`suspended` values override the local default. The `default` mode follows the launcher's searchable `Window Behavior` toggle, persisted locally in `window-settings.json` without an account.

## 2026-11-06 — Password preference storage

Password preferences are now stored in a per-extension macOS Keychain item. On
first use, a legacy plaintext value in `preferences.json` is written to the
Keychain before it is removed from the JSON record; a failed Keychain write
leaves the legacy value intact. New worker invocations receive merged
preference values in the host's stdin invoke payload rather than a new process
environment variable. The environment-variable path remains a compatibility
fallback for older workers and tests. Non-password preferences continue to use
the extension-scoped `preferences.json` file. The extension worker cannot access
the Keychain directly; only the desktop host mediator can read or write these
items. This change has bridge and Rust unit coverage, but no GUI or interactive
Keychain-consent acceptance was run in this cycle.

## 2026-11-11 — OAuth loopback callback timing

Accepted OAuth loopback sockets explicitly return to blocking mode with bounded
read/write timeouts. On macOS this prevents inherited nonblocking mode from
rejecting a valid callback whose HTTP bytes arrive after accept. The host reads
the complete CRLF-terminated HTTP header block within a 16 KiB request bound
before replying, preventing resets caused by closing with unread headers.
Callback state,
PKCE and redirect validation remain enforced, including the registered
`http://127.0.0.1:18443/callback` URI. Regression tests bind ephemeral listeners
without opening a browser or changing process environment, allowing concurrent
test processes without competing for the registered production port.

## 2026-11-06 — OAuth callback binding

OAuth PKCE callbacks now require the registered extension package name when the
redirect URI includes one; a callback with a matching state but a missing or
different package name is rejected and does not consume the pending request.
State remains single-use and session-scoped, callback routes are compared with
scheme/host/port/path, and native/loopback callbacks never accept fragments or
credentials. XCast uses caller-supplied provider client IDs and its own
`xcast://oauth`, `dev.xcast.xcast:/oauth`, loopback, or explicitly configured
XCast HTTPS relay; no Raycast client ID, relay, or credential is used. Token
exchange and refresh remain host-mediated and tokens are stored in the
extension-scoped Keychain. Local tests cover missing-package rejection,
single-use delivery, denial, replay and relay routing; deployed relay and real
provider consent remain unverified.

On 2026-11-05, the separate `@raycast/utils` shim gained `FormValidation.Required` and `useForm`. The hook exposes `itemProps`, `values`, `handleSubmit`, `setValue`, `setValidationError`, `focus`, and `reset`; required and custom validation show field errors and focus the first invalid field. The bridge test covers validation, changed values, submission, reset, programmatic values, and errors. An isolated macOS window rendered the form, showed the required error after an empty submission, and cleared the error after typing a value (`/private/tmp/xcast-useform-BBnPBQ/useform-front.png`, `/private/tmp/xcast-useform-BBnPBQ/useform-error-2.png`, `/private/tmp/xcast-useform-BBnPBQ/useform-saved.png`). The window returned to search during subsequent action attempts, so successful submission and reset were verified by the bridge test but not accepted in the native window. Full `@raycast/utils` and `@raycast/api` compatibility remain incomplete. The hook executes in the existing untrusted extension worker with its current Node and macOS permission boundary; local use needs no account.

On 2026-11-05, clicking a launcher search result now selects it; Return then launches that result. In an isolated macOS window, clicking the second result moved the visible highlight from Developer Diagnostics to Activity Monitor (`/tmp/xcast-click-before.png`, `/tmp/xcast-click-selected.png`); the test process and data were cleaned up. The `@raycast/utils` shim gained `usePromise(fn, args, options)`: argument changes and `revalidate()` rerun a request, stale results are ignored, an optional AbortController ref cancels the previous request, lifecycle callbacks run, and `mutate()` supports optimistic updates, rollback, and optional revalidation. Paginated functions now start at page 0, accumulate `data`, pass `cursor` and `lastItem`, expose `pagination` to List/Grid, and reset on revalidation. The desktop view requests more through a visible Load more row or Down at the end. The default failure path logs and requests a failure toast. An isolated macOS extension window displayed `PROMISE WINDOW 1` after its async request and `PROMISE WINDOW 2` after the Reload action invoked `revalidate()` (`/tmp/xcast-usepromise-window2.png`, `/tmp/xcast-usepromise-revalidated.png`); the test instance and fixture were cleaned up. An isolated real macOS window loaded pages 0, 1, and 2 by pressing Down; page 2 showed the prior item and cursor chain, and the Load more row disappeared after `hasMore` became false (`/tmp/xcast-pagination-page1-key-fixed.png`, `/tmp/xcast-pagination-page2-key.png`). The temporary process and data were removed. Full `@raycast/utils` exports and exact Raycast toast behavior remain unsupported. The hook runs inside the untrusted extension worker under its existing Node permission boundary; local use needs no account.

On 2026-11-05, `@raycast/utils` gained `useCachedPromise`. It reads JSON-serializable results from extension-scoped `Cache`, returns stale data on a later command run, and refreshes through `usePromise`; argument changes select a separate cached value, with `initialData` and `keepPreviousData` fallbacks. The cache key uses the command name, source call site, and serialized arguments, so multiple hook instances at the same source call site with identical arguments can share a value. Debounced persistence and typed command/callsite/function/argument identity were added later, as described in the command/cache acceptance entry below; exact parity with Raycast’s private identity algorithm is not claimed. An isolated macOS window showed `CACHED PROMISE 1793875673997`, displayed that same value immediately after reopening the command, then refreshed to `CACHED PROMISE 1793875757745` (`/tmp/xcast-cached-promise-first.png`, `/tmp/xcast-cached-promise-restored.png`, `/tmp/xcast-cached-promise-refreshed.png`). The temporary extension, data, and process were removed. The extension worker writes only inside its existing local storage permission boundary; no account is required.

On 2026-11-05, the extension loader gained a `@raycast/utils` entry point and `useCachedState(key, initialState, { cacheNamespace })`. It stores JSON values through the extension-scoped `Cache`, restores them on a later command run, and synchronizes mounted components using the same key in one worker. Bridge tests exercise persistence, namespace isolation, mounted-component updates, and an actual extension import. In an isolated real macOS window, the command displayed `CACHED WINDOW 0`, its Increment action updated the view to `CACHED WINDOW 1`, and reopening the command restored `CACHED WINDOW 1` (`/tmp/xcast-cached-window-zero.png`, `/tmp/xcast-cached-window-one.png`, `/tmp/xcast-cached-window-restored.png`). That acceptance revealed that macOS resolves `/tmp` to `/private/tmp`: the Node write permission used the canonical path while `XCAST_DATA_DIR` passed to the worker did not. The desktop host now passes the canonical data directory to match its permission grant. `useLocalStorage(key, initialValue)` also implements the documented asynchronous `value`, `setValue`, `removeValue`, and `isLoading` contract by storing JSON through extension-scoped `LocalStorage`; bridge tests cover initial loading, array persistence across command sessions, and removal. Additional hooks/helpers and debounced writes were added later (see the dated entries below); cross-process live updates remain unsupported. This is separate from `@raycast/api` and does not complete the full Raycast extension ecosystem. The untrusted extension can read and write only its assigned storage directory under the existing Node permission boundary; these values stay local and need no account.

On 2026-11-05, the Browser Extension bridge was exercised end to end in an isolated real macOS XCast window with an isolated Chrome profile and Native Messaging host. A React command rendered `BROWSER ACCEPTED`, `Access: true`, `Tabs: 1`, and `HTML`, `Text`, and `Markdown: true` after reading a local test page (`/tmp/xcast-browser-accepted.png`). The Chrome injection now passes `null` for an omitted selector because `chrome.scripting.executeScript` rejects `undefined` in `args`. Regression tests cover that serialization, replacement of a disconnected socket, and idle disconnect detection. `xcast-desktop browser-install` now installs the same host manifest for detected Chrome, Chromium, Edge, Brave, Vivaldi, and Arc profiles (Chrome remains the fresh-machine default). This validates host installation paths and the Chromium-compatible protocol, but not a live session in every browser. Browser page data is available to any installed XCast extension while the connector is active, subject to protected-page restrictions described below.

On 2026-11-04, `BrowserExtension.getTabs()` and `getContent({ format, cssSelector, tabId })` use a Chromium extension and a local Native Messaging bridge. Run `xcast-desktop browser-install`, then load `browser/chrome` as an unpacked Chrome/Chromium-family extension (ID `gfoncphelbnhancjlplelbogdgbekimj`). `environment.canAccess(BrowserExtension)` reports whether the bridge was connected when the command started. Without a connection, calls reject. HTML returns the selected element's `outerHTML`, text returns its visible text, and Markdown uses a small reader-mode heuristic, now also supporting a selected subtree. Browser protected pages can block content scripting, and this bridge does not claim Raycast's exact reader-mode conversion. The extension has `tabs`, `scripting`, and `<all_urls>` permissions: it can read tab metadata and page DOM. The untrusted XCast extension worker cannot connect to the browser or local socket from its sandbox; it requests browser operations through the host protocol. Any installed XCast extension may request browser data while this bridge is connected, so the host does not provide per-extension browser permission prompts. This is a material privacy boundary, not full SDK parity.

On 2026-11-04, `Detail.markdown` and `List.Item.Detail.markdown` now render CommonMark inline bold, italic and code spans, plus GitHub-style strikethrough and tables. Table headers and rows appear as separate bordered cells; inline code has a shaded background. On 2026-11-05, ordinary paragraphs and table cells preserve every supported HTTP(S)/mailto link's exact text range and target; each link is an independent host hit target, including single-link paragraphs. The isolated acceptance fixture verified that a non-link click emits no metadata-link control and that three link clicks emit the three expected targets (`/one`, `/two`, `/table`) in order (`/tmp/xcast-markdown-links-reyxdtrf`). The host's `XCAST_METADATA_LINK_LOG` diagnostic is opt-in and local-only. GPUI 0.2.2 has no public glyph-level InteractiveText callback, so this uses independent inline children rather than true glyph layout. The untrusted extension still supplies Markdown as data; the host parses and draws it without executing HTML.

On 2026-11-04, `confirmAlert` also accepts supported public HTTPS and `data:image/...` icon sources and falls back to `Image.fallback` when resolution fails. The host applies the same URL, format, size, and network limits used for extension view images, stores the resolved image in a temporary directory, and removes it after the native alert returns. An isolated native macOS alert displayed an orange PNG from a data URI (`/tmp/xcast-alert-data-window-isolated.png`). The extension worker supplies the source, while the trusted host performs image loading; it does not grant the worker general network access. A failed source with no fallback leaves the alert without an icon. `confirmAlert` now forwards `ImageLike.tintColor` for six-digit hex and supported `raycast-*` semantic colors; the host tints the resolved local, data, or HTTPS image in a bounded temporary cache before displaying the native alert. An isolated macOS alert displayed an orange tinted SVG (`/tmp/xcast-alert-tint-window-isolated.png`).

On 2026-11-04, `Detail.markdown` and `List.Item.Detail.markdown` render CommonMark image nodes through the host's restricted image resolver. The official Raycast assets example `![Title](example.png)` now resolves inside an extension's assets directory; `raycast-width` and `raycast-height` query parameters set bounded rendered dimensions. HTTPS and data image sources use the limits described below. A real isolated macOS XCast window displayed a 250 × 120 SVG assets image between a heading and paragraph (`/tmp/xcast-markdown-image-window.png`). Desktop tests and build passed. The alt text appears if the image is unavailable. A separate isolated XCast window displayed a 250 × 120 orange SVG after `raycast-tint-color=%23ff8000` (`/tmp/xcast-tint-window-accepted.png`); desktop tests and build passed again. `raycast-tint-color` accepts CSS ColorLike values including named colors, CSS RGB/HSLA colors with alpha, six-digit hex, and the supported `raycast-*` semantic colors; tint alpha is composited with source image alpha in a bounded host-generated PNG. On 2026-11-05, an isolated real XCast window displayed a purple SVG checkmark tinted with `rebeccapurple` (`/tmp/xcast-named-tint-window.png`); 42 desktop tests and the build passed. An isolated Grid window also displayed orange and green tinted SVG content, a purple item icon, and a red accessory icon (`/tmp/xcast-icon-tint-layout-accepted.png`). The Grid item icon now uses a 20 px accessory size so a content image and icon fit in the visible card. Image layout parity remains missing. The extension worker supplies Markdown as untrusted data; the host resolves local files only inside the extension or bundled icon directories and fetches remote images under its existing restrictions. Official behavior references and remaining gaps are recorded in `docs/raycast-sdk-research.md`.

On 2026-11-04, List and Grid item images, Grid content, accessory icons, and action icons accept public HTTPS sources and `data:image/...` URIs in addition to local assets. The host fetches HTTPS images off the window update path, allows only port 443 and public DNS addresses, pins the selected address, disables redirects and proxies, and caps responses at 2 MiB and eight seconds. Data URIs accept PNG, JPEG, GIF, WebP, ICO and SVG with matching file signatures and a 2 MiB decoded limit. A failed source uses its local fallback where supplied. At most 32 remote or data images are cached per launcher instance; the temporary cache is removed when the launcher exits. An isolated real macOS window displayed a Rust SVG from `rust-lang.org` and an orange inline SVG in separate Grid cards (`/tmp/xcast-remote-data-window.png`); desktop tests and build passed. This is image source compatibility, not general network access for the sandboxed extension. The untrusted worker supplies the URL, while the host makes the network request under these restrictions. Other Raycast image behaviors and full SDK parity remain unverified.

On 2026-11-06, ColorLike appearance objects (`{ light, dark }`) are preserved by the bridge for List/Grid accessories, Grid content, and Detail metadata labels/tags, alongside named and semantic colors. The active host appearance resolves the selected variant before native rendering; dedicated light/dark bridge regressions pass. This covers serialization and host color selection, not pixel-identical native styling.

On 2026-11-04, `Detail.markdown` and `List.Item.Detail.markdown` now pass through a Markdown parser in the desktop host. Headings, paragraphs, ordered and unordered list items, task markers, quotes, rules, and fenced code blocks render as separate rows; fenced code uses a monospaced shaded row. Raw HTML is displayed as text, not executed. Link activation traverses the validated extension control channel; precise per-link hit targets are covered by the Markdown link acceptance above. The extension worker remains untrusted. Full SDK compatibility remains unfinished.

On 2026-11-04, `List` and `Grid` now forward `onSelectionChange(id | null)` from the native window. Initial selection, keyboard Up/Down, mouse row selection, and search results with no selected item send the current item ID; repeated selection of the same item is suppressed in the bridge. Explicit item IDs are preserved. Items without an ID receive a deterministic `auto:<unfiltered index>` ID for the current list order, which can change if items are inserted or reordered. The Grid host uses `columns` (default 5) and moves selection one card with Left/Right or one row with Up/Down. An isolated macOS window showed the initial `Selected: alpha`, changed to `Selected: beta` after clicking the second card, then `Selected: epsilon` after Down; screenshots: `/tmp/xcast-grid-live2.png`, `/tmp/xcast-grid-beta.png`, `/tmp/xcast-grid-down.png`. The extension worker remains untrusted: it receives selection events only through the host control channel. Full SDK compatibility remains unfinished.

Grid cards now have visible outlines, verified in the rebuilt macOS window at `/tmp/xcast-grid-border2.png`. Escape from Grid returned to root search; another Escape hid the launcher window. The extension worker now defers unmounting a view until its active callback finishes and suppresses view/result messages from closed sessions. A worker process test covers a delayed action followed by close. This prevents stale updates from a closed extension view; it does not cancel extension code that is already running. The sandbox and host permission boundary remain unchanged.

On 2026-11-04, `Clipboard.Content.file`, `showInFinder`, `getApplications`, `getDefaultApplication`, `trash`, and `Action.OpenWith` gained Node `PathLike` conversion for strings, UTF-8 Buffers, and local `file:` URLs. URL escapes are decoded before host calls; non-file URLs and invalid UTF-8 Buffers are rejected. The desktop host still validates clipboard file existence and absolute paths, and all these requests pass through the untrusted extension's host protocol. An isolated real XCast window ran a React extension that copied `/etc/hosts` from a Buffer and read the resulting file URL from the macOS pasteboard; the visible row showed `PATHLIKE FILE ACCEPTED` in `/tmp/xcast-pathlike-gui-2.png`. The file API conversions and URL form have bridge tests; only the Buffer clipboard path was exercised in the real window. Complete SDK compatibility remains unfinished.

An isolated GUI run of the prior clipboard work launched `Clipboard Acceptance` and its process log confirmed HTML and file readback; no HUD screenshot was captured in that run, so it establishes a live extension path but not HUD visual acceptance. Earlier HUD popup visual acceptance is recorded below.

On 2026-11-04, an isolated launcher window searched for the registered `Alert Icon Acceptance` command, launched it with Return, and displayed its native alert with the blue extension PNG. Clicking Cancel closed the alert. The search and alert screenshots are `/tmp/xcast-search-accept.png` and `/tmp/xcast-launch-alert-enter.png`; this verifies the launcher-to-extension alert path in a real macOS window.

`Clipboard.copy`, `Clipboard.paste`, `Clipboard.read`, and `Clipboard.readText` now use the macOS pasteboard for plain text, HTML with optional alternative text, and existing absolute file paths. The host validates file existence and caps request and response size at 1 MiB. Clipboard history integer offsets 1–5 now read the opt-in local history; `concealed` and `transient` are published atomically with content and excluded from capture. `Clipboard.paste({ closeMainWindow: false })` captures the frontmost target PID before XCast activation, temporarily relinquishes focus, verifies that exact process can become frontmost, sends Command+V, then restores and activates the XCast launcher; stale/missing targets fail closed without sending a key. `Action.Paste` follows the same path. Paste requires Accessibility permission. This is host-mediated functionality: the untrusted extension does not receive direct macOS pasteboard access, but it can request the host to read the current clipboard and receive its contents.

`List.Section` and `Grid.Section` preserve their `title` and `subtitle` in the extension view snapshot and render a heading before each group of matching items. Filtering removes headings for groups with no remaining items. On 2026-11-04, an isolated macOS XCast window displayed two List section headings; searching for `Gamma` left only the second heading and item visible. A later Grid window verified that section headings sit above the card rows. Grid headings are separate visual elements, but List headings still occupy the first selectable row; neither uses sticky headers. The extension worker remains sandboxed and the desktop host only renders its validated view data. This does not complete Raycast SDK compatibility.

The bridge now exports the deprecated `ListItem`, `ListSection`, `OpenAction`, `OpenInBrowserAction`, `PasteAction`, `PushAction`, `ShowInFinderAction`, `SubmitFormAction`, `ToastStyle`, `preferences`, `render`, and `unstable_AI` names from Raycast API 2.10.1. The component and AI names use their current equivalents. Deprecated `render(<View />)` starts a view when a command has no default export. `Toast.Style` and `ToastStyle` expose the public uppercase `SUCCESS`, `FAILURE`, and `ANIMATED` values, which the host accepts. `openCommandPreferences()` and `openExtensionPreferences()` now open macOS dialogs for their respective manifest preferences. `getPreferenceValues()` and the deprecated `preferences` object read defaults plus saved extension and command overrides on the next command launch. This does not complete SDK compatibility.

`updateCommandMetadata({ subtitle })` updates the running command's launcher subtitle through the host. A string, including an empty string, persists across `extension-add` registration; `null` clears the override and restores the extension's default subtitle. The host checks the registered command identity before changing SQLite and refreshes an open root search view. The API accepts the public `subtitle` field. An isolated macOS window showed the search row change to `LIVE SUBTITLE ACCEPTED` after running the command, retain that value after re-registration, and return to the default subtitle after a second command run with `null`.

Preference editors support manifest `textfield`, `password`, `checkbox`, and `dropdown` declarations, with separate extension and command scopes. Each edit is saved in the extension support directory as a mode 0600 JSON file; password values are currently plain text in that file and are also passed to the sandboxed worker as process environment data, so this is not secure secret storage. The dialogs are separate macOS prompts, rather than Raycast's settings screen. Updates become visible after relaunching the command, not in the current view. On 2026-11-04 an isolated macOS window opened both editors, saved command `count=9` and extension `region=East`, and showed `Region: East; Count: 9` after closing and reopening the command. The same window also verified deprecated `render(<View />)` displayed `Legacy Render Accepted` and a failure toast used red styling. These checks do not establish parity for other preference types or all SDK behavior.

Reference: installed Raycast for macOS 2.10.1.0, plus official [manual](https://manual.raycast.com/) and [developer documentation](https://developers.raycast.com/). The installed application was inspected only for version and packaged resources; private behavior analysis has not been completed.

| Area | Current state | Next acceptance gate |
| --- | --- | --- |
| Native launcher window | GPUI window, native text input, selection and composition support, keyboard search, Option+Space focus shortcut, and Escape to hide the root search window | Hands-on visual, shortcut, IME, VoiceOver and multi-display tests |
| Application search | All app bundles under system/user Applications folders and system CoreServices/Applications, including deep subfolders; full empty-query list and uncapped matching results | Bundles outside these roots, broader latency acceptance |
| Quicklinks and Snippets | CLI and in-window create/edit/delete, search and open/copy; named argument prompts with URL-safe Quicklink substitution; opt-in local system-wide Snippet keywords; extension-prefilled creation and keyword settings have real-window acceptance | Dynamic placeholders, synced/per-snippet keyword controls, broader editor and IME acceptance; see dated subset and limits |
| Calculator | Local arithmetic search with `=` prefix; Return copies a finite result | GUI interaction test, advanced units and conversions |
| File search, clipboard history, notes, window management | Local Notes, Spotlight search, opt-in clipboard history and partial native window operations; see dated evidence | Remaining Raycast behavior and broader native acceptance |
| Extension manifests | Raycast command modes, metadata, arguments/preferences (including dropdown schemas, string defaults and platform-specific defaults), one-minute-or-longer intervals, `disabledByDefault`, tools/resource-provider metadata, duplicate/name checks, strict optional-field validation, and strict `macOS`/`Windows` platform validation; extension and command arguments are collected and passed as a named object at launch | Publish/store metadata and Windows runtime |
| Extension runtime | `extension-add DIRECTORY` registers local `no-view`, `view` and `menu-bar` commands. A Node 22.15+ process stays alive for an interactive view; JSON-lines controls invoke actions, update form fields, pop pages and close the session. Initial and action requests have a 10-second timeout, and total response output is limited to 4 MiB. ESM/CommonJS imports of `@raycast/api` and the implemented `@raycast/utils` subset resolve to XCast shims. | Longer session/resource limits, richer protocol, full package exports |
| Extension views | React 19 `List`, `Grid`, `Detail`, and basic `Form` state updates and callback actions stream to the launcher. `isLoading` is forwarded for all four components and displays a loading row while active. List and Grid filter titles, subtitles, and `keywords` case-insensitively by default; text and tag `List.Item.accessories` are shown under the row, including official object text values such as `{value: 'READY', color: Color.Green}`. `List.EmptyView`/`Grid.EmptyView` display a title and description and expose actions when no items remain after filtering; List and Grid item icons render from bundled Lucide approximations or supported image files inside the extension directory. Action icons use the same path validation and render beside the selected action hint. `List.Item.Detail` and `Detail.Metadata` labels, links, separators and tag lists are serialized with React updates; metadata links are clickable and open their target through the host; selected list item details appear below the rows when `isShowingDetail` is true; mouse clicks also change the selected row. The list detail and metadata update after a real macOS mouse selection. With `onSearchTextChange`, filtering defaults to the extension unless `filtering={true}` is explicit. `filtering={false}` disables built-in filtering. `List.Dropdown` and `Grid.Dropdown` search accessories show the selected title and cycle options on mouse click or ⌥ Left/Right; `onChange` updates React state. Their `onSearchTextChange` callbacks receive launcher input. `Form.LinkAccessory` shows a clickable search-bar link and opens its current target through the host. `Form.TextField` accepts text; `Form.TextArea` accepts line breaks with Return and submits with ⌘ Return. `Form.PasswordField` masks graphemes in the launcher and disables the launcher copy shortcut, but raw values remain in the extension protocol and host process memory. `Form.Checkbox` toggles with Space and submits a boolean. `Form.Dropdown` opens a host-rendered searchable popup; typing filters titles and `keywords` case-insensitively, and mouse/Up/Down/Enter/Escape select or dismiss it. The popup filter temporarily makes the shared launcher input editable and restores the field's read-only choice behavior on close. Space still cycles options when the popup is closed, and submit receives the selected value. `Form.DatePicker` supports `Date` and `DateTime` values as local `YYYY-MM-DD` and `YYYY-MM-DD HH:mm:ss` text; DateTime is the Raycast default. It passes JavaScript `Date` values to callbacks and submission. Invalid or out-of-range dates block submission, and `min`/`max` compare inclusive dates. DatePicker opens an AppKit calendar alongside editable date/date-time text; both controls share inclusive min/max bounds. `Form.TagPicker` submits string arrays and supports keyboard selection; its searchable popup uses the same filtering and dismissal behavior. `Form.FilePicker` opens the native macOS file dialog on Space and submits selected path arrays; file/directory and multiple-selection options are passed to the dialog. `showHiddenFiles` is accepted but does not change dialog behavior. `Form.Description` and `Form.Separator` render in declaration order, are skipped by keyboard field selection, and are excluded from submit values. Form field `info` and `error` text appear below the field; the first `autoFocus` field is selected when the form opens. Form refs expose `focus()` and `reset()`; `onFocus` runs for the initially selected field, while keyboard or mouse field selection invokes `onBlur` then `onFocus` with current values. Mouse focus and ref.reset() were exercised in the real macOS window; reset restored both the input and displayed field value. `Action.SubmitForm` receives current values. `Action.Push`, `useNavigation().push/pop`, and `popToRoot` support a page stack and `onPop`；popping preserves parent React state. Up/Down select rows or fields, Tab cycles actions, Return executes outside TextArea, Escape pops or closes. TagPicker, FilePicker, Action.Open and Action.Push/onPop were exercised in the real XCast window on macOS. | Automatic validation, native date picker, remaining form behavior, Raycast's full filtering semantics, richer Markdown and list/grid rendering, richer dropdown menus, IME acceptance |
| Extension API shim | `Clipboard.copy/readText/read/clear/paste` (text, HTML, one file; opt-in history offsets 1–5), synchronous persistent `Cache` (LRU capacity and local subscriptions; deprecated custom directory works only inside the extension support directory and rejects symbolic-link traversal), `closeMainWindow(options)` with `clearRootSearch` and `PopToRootType`, `LocalStorage.allItems/getItem/setItem/removeItem/clear` and deprecated storage/clipboard aliases, `captureException` and opt-in `captureMemorySnapshot` (host-persisted diagnostics; see below), `showToast`, `showHUD(options)`, `open`, `showInFinder`, `getSelectedText` (Accessibility selection snapshot), `getPreferenceValues`, `openCommandPreferences`, and `openExtensionPreferences` (manifest defaults plus per-extension and per-command saved overrides on the next command launch), environment command metadata and paths (XCast reports version 0.1.0 and denies gated API access), `Toast.Style`, basic `Action`, `Action.OpenInBrowser`, `Action.Open`, `Action.ShowInFinder`, `Action.CopyToClipboard`, `Action.Paste`, `Action.Push`, `Action.SubmitForm`, `List`, `Grid`, `Detail`, basic `Form.TextField`/`TextArea`/`PasswordField`/`Checkbox`/`Dropdown`/`DatePicker` (date and date-time)/`TagPicker`/`FilePicker`, `Form.Description`/`Separator`/`LinkAccessory`, `List.Item.Detail`, `Detail.Metadata`, `List.Dropdown`, `Grid.Dropdown`, `useNavigation`, `useActionPanel`, `useId`, `clearSearchBar`, `popToRoot`, and deprecated `useUnstableAI` (returns `undefined`). `Icon` (478 names) and `Color` (9 names) expose the public Raycast 2.10.1 enum values; List/Grid/Action icons are drawn: all 459 unique built-in values resolve to bundled public SVG approximations (353 Lucide assets from public 1.67.0/1.69.0, 100 generated numeric SVGs, and semantic/custom variants including explicit progress and signal geometry; no generated question-mark fallback), and local extension PNG/JPEG/WebP/GIF/SVG/ICO files render after path confinement; both `assets/name.png` and Raycast-style `name.png` resolve to bundled assets. Local image sources support `Image.Mask.Circle` and `Image.Mask.RoundedRectangle` on list/grid items and action icons. `Image.fallback` resolves a local or bundled icon when the primary source cannot be resolved, including theme-aware fallback. Supported public HTTPS and data images, plus six-digit hex and supported Raycast semantic tint colors, are available in the listed view and alert paths. Image behavior across every SDK component and all fallback cases remains unverified. `showToast` returns a mutable `Toast` with `show()` and `hide()`; updates appear in a native GPUI popup and the launcher status line. Visible `primaryAction` and `secondaryAction` buttons in the popup and launcher invoke `onAction(toast)` in the live extension worker. `showHUD` closes the launcher through the host, uses the same popup, and dismisses after two seconds. `closeMainWindow` and `showHUD` accept `clearRootSearch` and `popToRootType`: `immediate` always returns to root search, `suspended` retains the current view, and `default` follows the local XCast launcher preference. The searchable `Window Behavior` command toggles that preference; it is persisted locally in `window-settings.json` without an account, and explicit values override it. Root search clearing also resets selection. Closing the launcher depends on macOS System Events access. Popup placement currently uses the first display, and toast windows are not stacked. Host mediates clipboard and open calls. `Clipboard.paste` hides XCast and sends ⌘V to the captured previous app via Accessibility automation; `closeMainWindow: false` also restores the launcher, verifies the exact target PID, and fails closed if it changed or disappeared. A real acceptance script is available at `scripts/acceptance/clipboard-paste-window.py`; GUI execution requires an unlocked macOS session with Accessibility enabled. `onOpen`, `onCopy`, `onPaste`, `onPush`, and `onPop` callbacks run after successful supported actions. | Complete public Raycast 2.10.1 SDK surface, user-configurable Pop to Root Search preference, Raycast-style preferences UI and secure password storage, remaining components and host APIs; `@raycast/utils` is a separate package |

Action shortcuts pass through view snapshots and dispatch from the macOS window for the selected item, form, detail, or empty view. The shim exports `Keyboard.Shortcut.Common`; exact modifier matching and macOS platform variants are supported. A real XCast window accepted ⌘N and updated the React list title from `Before` to `Shortcut Accepted`. `confirmAlert` shows a native macOS alert through the host, returns the selected action, and calls its callback; Escape maps to dismissal, and user time in the dialog no longer consumes the extension response timeout. With `rememberUserChoice: true`, the alert displays a checkbox and stores the chosen answer for the same title, message, button titles, and action styles in that extension's local support directory. A later call with the same options returns the stored answer without showing an alert. An isolated macOS alert window showed the checkbox; clicking it and then Cancel returned `false`, and a second command invocation returned `false` immediately without a dialog. The primary action callback and `true` result were observed in an earlier isolated `no-view` command. `Alert.ActionStyle.Destructive` marks either button as a macOS destructive action; an isolated window displayed the primary Delete button in red. `Default` and `Cancel` currently use the native default button layout, without separate style handling. `confirmAlert` now forwards `icon` and `Image.fallback`; the host confines local files to the extension or bundled icons directory before loading them in AppKit. Public HTTPS and supported data URL alert icons use the bounded host image loader and temporary cache described above. The alert choice file is scoped to the extension's support directory, which its sandboxed worker can write; this is persistence for the extension's own prompt, not a protected trust decision. The shim also exports `Action.Style`, `AlertActionStyle`, and deprecated component aliases for the already-supported Form and Action components. These additions do not make the SDK fully compatible.
Host-side environment metadata is injected on every command, tool, and resource invocation: `environment.raycastVersion` identifies XCast itself, while appearance, text size, and development mode are host-provided values. The current compatibility baseline is Raycast API 2.11.1; XCast does not impersonate Raycast, and `environment.canAccess()` reports XCast capability flags rather than proving macOS authorization.

| Extension Store | S1 schema/validation and strict Ed25519 index verification; native searchable read-only browser for locally registered packages, with metadata and command details | Online catalog, registry, publish, install/update/remove, key provisioning, freshness/rollback policy and license checks |
| Cloud sync | PostgreSQL API; Keychain-first manual/opt-in background sync for Quicklinks, Snippets and Notes; account binding, tombstones, atomic conflict/cursor merges and exclusion of overlapping runs. Opt-in E2EE protects contents and original IDs, with atomic migration and recovery import; native controls/screenshots accepted locally. | Repeatable CI acceptance, key rotation, production distribution |
| SaaS account and tokens | Self-hosted provisioning, registration/recovery APIs and native sign-in; Argon2 password login and temporary lockout. CLI login reads stdin and stores the session in Keychain without printing it. Named login sessions have last-use/90-day expiry, current marker, rename and individual/all-other revocation in CLI/native UI. Logout clears Keychain and attempts remote revocation; password reset revokes tokens. | Live email delivery, hardware identity/attestation, production distribution |
| Teams | Create/list teams; owner/admin/member roles; list, add, remove and change members with role checks. Adding a member requires an existing account. Desktop CLI can list teams. | Client team administration, invitations, ownership transfer, richer administration |
| Billing | Stripe Checkout and Customer Portal endpoints when configured. Checkout requests persist a Stripe idempotency key/session; signed webhooks deduplicate event IDs, reject older events, and use the current Stripe subscription snapshot to resolve same-second delivery; only `active`/`trialing` subscriptions grant pro, while unpaid/async states remain free. Free/pro plan state is stored per team. Desktop CLI can read billing status. | Client Checkout/Portal flow, live Stripe payment acceptance, and provider reconciliation |
| AI | Team-scoped OpenAI-compatible chat proxy with configured endpoint/model, optional API key, and atomic monthly request quotas (free 20, pro 1000). Provider failures release quota. Desktop CLI can submit one prompt from stdin. Extension `AI.ask` accepts OpenAI-compatible SSE chunks from a configured host provider and emits `data` events; local-provider streaming was accepted in a macOS window. | SaaS AI streaming, model controls, client AI UI, external provider acceptance testing |
| Windows/Linux | Separate local `xcast-launcher` preview; see [platform scope](cross-platform.md) | Full macOS feature parity and real-device acceptance pending |

“Full compatibility” remains a final target. The current shim covers the pinned public `@raycast/api` 2.11.1 runtime names, with the behavioral and acceptance limits in the authoritative summary above; this does not establish that arbitrary Raycast extensions will work. Each release must publish the exact API baseline, test samples, passing behavior and known differences. XCast cloud services are independent of Raycast services.

The SDK now exposes `getApplications()`, `getApplications(path)`, `getDefaultApplication(path)`, `getFrontmostApplication()`, `getSelectedFinderItems()`, `getSelectedText()`, and `trash(path)`. The unfiltered SDK application list now queries the macOS application registry through the bundled helper and returns `name`, `path`, and a bundle identifier when available. This registry helper uses a private macOS API and has a different discovery boundary from the launcher directory scan described above. File-specific application queries use macOS NSWorkspace and include a bundle identifier when available. Frontmost app and Finder selection queries use macOS automation; Finder selection rejects when Finder is not frontmost. `trash()` moves one or more absolute paths to the system Trash through macOS Foundation. `Action.Trash` and the deprecated `TrashAction` alias invoke it and call `onTrash` after host success. These calls cross the extension sandbox only through the host protocol. Local protocol tests, host queries for `/etc/hosts`, and a real temporary-file Trash operation passed; Finder selection has not yet been exercised with Finder frontmost in a real extension session. Browser extension APIs and many other SDK features are still missing. AI support and its limits are described below.

On macOS, extension processes use `sandbox-exec` with network denied and writes restricted to per-extension storage. Node's permission model restricts reads to the extension, bridge and storage directories and denies child processes and native addons. The OS profile still permits broad file reads, so file read isolation depends on Node's permission model; this is not a complete security boundary against a malicious runtime escape. The implementation has been tested locally on macOS only. Inspect extension source and dependencies before installation.

`Form.FilePicker` currently returns the selected original path without granting the extension process permission to read that path. Extensions that call `fs.readFile` on a selected file outside their allowed directories may receive a Node permission error. File selection and file access must be treated as separate compatibility gates.

On macOS, `Form.FilePicker` with `showHiddenFiles` uses the native `NSOpenPanel` setting to show hidden files. Other platforms accept the option but retain the platform picker’s default behavior.

## Launch, AI, OAuth, menu bar and diagnostics (2026-11-03)

- `launchCommand` accepts same-extension `view`, `no-view` and `menu-bar` targets, plus cross-extension targets identified by `ownerOrAuthorName` and `extensionName`. It passes `launchType`, `arguments`, `draftValues` and `launchContext` to the target. Background launches run in a separate sandboxed worker; user-initiated launches switch the launcher to the target. Cross-extension launches require a unique installed target and a native Allow/Cancel confirmation; cancellation rejects the call. Sandbox-to-sandbox integration tests confirm that launch fields reach the target command. This authorization does not grant the source extension access to the target's files or network.
- `AI.ask` uses a host-owned OpenAI-compatible endpoint configured by `XCAST_AI_ENDPOINT`, `XCAST_AI_MODEL` and optionally `XCAST_AI_API_KEY`. It requests streaming responses, forwards OpenAI-compatible SSE `delta.content` chunks to `data` listeners, and resolves with their concatenated text. A provider that responds with a standard JSON completion remains supported and emits one `data` event. The public `creativity` option is mapped to provider temperature (numeric values are clamped to 0–2), and abort rejects the returned promise immediately while suppressing later callbacks; the host request may finish in the background because cancellation is not yet in the extension protocol. Extension model providers are not implemented. `AI.refreshModels()` resolves without changing the host model list. Loopback mock-provider tests cover SSE and JSON paths. This extension API uses the host's local provider configuration and does not require an XCast account.
- On 2026-11-03, an isolated macOS XCast window showed `WINDOW`, then `WINDOW STREAM`, then `WINDOW STREAM ACCEPTED` while a local provider emitted three SSE chunks 0.8 seconds apart. React state now flushes during an async action instead of waiting for its host request to finish; a bridge regression test checks both intermediate views. The provider request runs off the launcher event loop. The host separates its own AI responses from untrusted worker output in the channel type, and rejects streams that exhaust the 2 MiB input limit. This acceptance covers text chunks in a List row with one local provider; it does not establish full Raycast AI feature parity.
- `OAuth.PKCEClient` creates SHA-256 PKCE challenges and random state; the host opens the provider in a browser and listens on `http://127.0.0.1:18443/callback`. A provider OAuth app must register that URI. This differs from Raycast's `raycast://` and hosted redirect URIs, so existing Raycast OAuth provider registrations cannot be used unchanged. The host validates callback state. `exchangeCode()` is an XCast addition for host-mediated token exchange because sandboxed extensions cannot directly contact providers. `setTokens`, `getTokens` and `removeTokens` use a per-extension macOS Keychain item; removal attempts provider revocation if configured. A Keychain lookup returns an empty result only for `errSecItemNotFound`; other Keychain errors are surfaced. OAuth network requests require HTTPS, except local loopback test providers, and token exchange rejects a response without a valid `access_token`. OAuth callback and SDK protocol tests pass; a live third-party provider sign-in and a real Keychain round trip have not been accepted.
- `MenuBarExtra` snapshots items, sections, submenus and separators into native macOS menu bar menus. Root/item icons (including tint/fallback resolution), disabled state and macOS shortcuts are serialized and applied to native tray/menu items; React updates replace the menu and root tray icon. Item clicks call the live React callback. The root `tooltip` is applied to the native macOS status item and updated with React renders. Alternate items use AppKit's native `NSMenuItem` alternate state and Option modifier; their item tooltip is assigned after enabling alternate state so AppKit retains it during menu tracking. Registered menu bar commands start with the desktop app and each keeps its own worker and tray item while normal launcher views change. Menu bar rendering, metadata and callback routing have bridge/native tests. An isolated macOS GUI session confirmed that clicking `Increase to 1` changed the native menu title from `XCast 0` to `XCast 1`. Menu event routing goes directly to the matching worker, so it does not depend on the launcher window being available for a GPUI update. `isLoading` updates the native title with a `⟳` prefix; this is not an animated native spinner. The macOS icon path invokes AppKit `NSImage.setTemplate`; independent runtime observation now confirms that property for initial and asynchronously replaced icons (`/tmp/xcast-menu-bar-template-native2.log`). Exact Raycast image parity remains unverified.
- `captureException` and opt-in `captureMemorySnapshot` (`XCAST_MEMORY_REPORTING=1`) persist bounded records to `diagnostics.jsonl` in the XCast data directory; new files use mode `0600`. Search for **Developer Diagnostics** in the launcher to view the latest 100 records, or run `xcast-desktop diagnostics` to inspect the JSON lines. An isolated macOS GUI session confirmed that an extension's `captureException` record appears in this view. This is a local diagnostic view, not a full Raycast Developer Hub.

The older API summary above predates this section. Full Raycast SDK compatibility remains incomplete; these implementations cover the stated paths with the limitations listed here.

On 2026-11-04, `WindowManagement.getActiveWindow()`, `getWindowsOnActiveDesktop()`, `getDesktops()` and `setWindowBounds()` use a host-owned macOS Accessibility and CoreGraphics helper. Window IDs contain the process ID and CG window number, and the host matches that visible window to its Accessibility element before changing bounds; stale IDs fail. `environment.canAccess(WindowManagement)` returns true. `setWindowBounds` accepts position, size, and `"fullscreen"` where the Accessibility attribute is settable. Cross-desktop moves are rejected, and `getDesktops()` reports one active desktop per current screen, including its current fullscreen type, rather than enumerating all macOS Spaces. An isolated macOS window displayed the active application, eight visible windows and one screen (`/tmp/xcast-window-retest2.png`); selecting an action moved an independent test window to `(300, 500)` at `500 × 300` (`/tmp/xcast-window-move-accept.png`). The helper also put that independent window into macOS fullscreen (`/tmp/xcast-window-fullscreen-accept.png`); that direct helper check did not traverse the extension protocol. The untrusted extension can request window operations only through the host control protocol; the host validates bounds and invokes the Accessibility helper. This gives extensions authority to move other applications' visible windows when macOS Accessibility permission is granted to XCast. Full Raycast SDK compatibility remains incomplete.

`Action.PickDate` opens a nested `Form.DatePicker` page, defaults to `DateTime`, accepts `Date` or `DateTime` types, validates inclusive `min`/`max`, and calls `onChange(Date | null)` on submission before returning to the parent view. `Action.PickDate.Type` and `isFullDay` match the corresponding Form members. The picker is a text field, not Raycast's native calendar. A new visit to the same navigation depth starts with a fresh field value. The post-fix focused window run passed the current nested-form flow's min-bound changes, DateTime cancel/accept, picker push, native picker submission and callback (`/tmp/xcast-date-picker-resume4.log`; artifacts `/tmp/xcast-date-picker-z_69wjb1`). Direct official Action.PickDate interaction and complete visual parity remain open. Bridge tests cover date-time bounds, date-only bound comparison, null submission, callback values, navigation and reset. The deprecated `randomId()` and `specialKeys` exports are available; `randomId()` returns a UUID string, and `specialKeys` maps its public key names to those same string values.

List/Grid native search synchronization uses a monotonic `search_revision` control and `searchRevision` view acknowledgment. Delayed snapshots with an older revision are ignored by the host; an equal revision is authoritative even when a controlled React callback normalizes or replaces the entered string. This avoids relying on timing, trimming, case folding, or string equality. Worker controls remain FIFO and close still drops queued controls through the existing generation boundary.

The root search view calls GPUI's application hide operation on Escape; edit and extension views retain their existing return behavior. In an isolated macOS instance, an Escape key event sent to the focused launcher made its window leave the screen while the process stayed alive. The window appeared again after unhiding and activating the instance. The desktop build and tests pass.

The List search accessory's ⌥ Right and ⌥ Left shortcuts were accepted in an isolated macOS window: the visible dropdown and React item title changed from `One` to `Two` and back. The test extension and data were temporary. The same keyboard branch applies to Grid; a Grid window was not separately exercised.

The empty-view behavior was accepted in a separate real macOS XCast window on 2026-11-03: filtering a populated List to zero results displayed the custom title and description, showed `Return: Retry`, and pressing Return changed the title through a React state update. The test instance used a temporary data directory and was closed afterward.

The Toast lifecycle was accepted in a separate real macOS XCast window on 2026-11-03: `showToast` displayed `Loading`, changing the returned Toast's message displayed `Loading — Done`, and `hide()` cleared the status line. The temporary instance used an isolated data directory and was closed afterward. The inline Toast primary action was clicked in the real macOS window and changed `Ready` to `Confirmed`. Built-in and custom SVG icons were visible in the same isolated test window. Native popup acceptance was completed in another isolated XCast window: the Toast popup displayed its title, message and readable action button; clicking the popup button changed its message from `Initial` to `Clicked`. A `showHUD` popup displayed `XCAST HUD ACCEPTED` and disappeared about two seconds later (window sampling observed it at 0.06 seconds and gone at 2.11 seconds).

`Detail.Metadata.Link` was accepted in the same isolated macOS window. Clicking the rendered link sent a host-mediated open request; a local HTTP server recorded `GET /xcast-link-accept`. This confirms the displayed link target reached the host open call for this test case.

`Form.LinkAccessory` was accepted in an isolated real macOS XCast window on 2026-11-03. Clicking its label sent a request through the extension control channel and host `open` call; a local HTTP server received `GET /xcast-link-accepted`. This acceptance exposed a missing `link` entry in the Rust control allowlist, which is now fixed and covered by a regression test.

`ActionPanel.Submenu` and its deprecated `ActionPanelSubmenu` alias expose nested actions in live views. Activating a submenu runs `onOpen`; Escape returns one submenu level before popping the view, including at the root. Actions remain attached to their owning item, form, detail or empty view. The launcher heading shows the active submenu path, and changing the selected List/Grid item closes its action submenu. Bridge tests cover two nested levels, returning to the parent, item changes, and React state updates in `onOpen`. In a macOS test window, Return opened `Tools` then `More`, Down selected a second item and cleared the old path, Return opened that item's `Other` submenu, and Escape returned to the root view.

`Action.OpenWith` and the deprecated `OpenWithAction` alias query macOS for applications capable of opening `path`, then display them in the existing action submenu. Selecting an application opens the path with that application and calls `onOpen(path)` after host success. Bridge tests cover application discovery, submenu navigation, host open and callback ordering. On 2026-11-05, an isolated macOS window displayed `TextEdit` as the first action for a temporary text file, and Return opened that file in TextEdit with `XCAST_OPEN_WITH_ACCEPTED` visible (`/tmp/xcast-openwith-apps.png`, `/tmp/xcast-openwith-textedit.png`). Application choices depend on the host's NSWorkspace results and installed applications.

`Image.Mask` and local `Image.fallback` passed bridge and desktop unit tests on 2026-11-03. `Image.ImageLike` file icons (`{ fileIcon: path }`) are preserved with a `file-icon:` protocol marker; on macOS the trusted host asks `NSWorkspace.iconForFile` for a derived PNG, so PDFs/directories are not decoded as image files and arbitrary file contents are not sent to the renderer. Missing or unsupported paths resolve through the normal fallback path. A real-window check was attempted with an isolated extension, but two running `xcast-desktop` processes shared the macOS application identity; Accessibility raised a window showing the pre-existing instance, so this check did not establish visual acceptance of the new rendering. The temporary process was stopped and the pre-existing process was restored. `getSelectedText()` now reads the foreground application's `AXSelectedText` before XCast activates on ⌥ Space and passes that selection to the extension session. CLI extension runs take a selection snapshot at invocation. It rejects when the selection is empty, the control does not expose `AXSelectedText`, or Accessibility permission is unavailable. A selection changed after XCast opens is not reflected; the bridge and host tests pass, and a real TextEdit selection returned `XCAST_SELECTED_TEXT_ACCEPTED` through the CLI `extension-run` host path. The ⌥ Space launcher path still needs real-window acceptance.

On 2026-11-03, an isolated macOS launcher window executed a no-view `showHUD` command with `clearRootSearch: true` and `PopToRootType.Immediate`. The launcher disappeared, and reopening that process showed the root search with empty input and the first result selected. The isolated process and data were removed. The `Suspended` branch is covered by bridge protocol tests but has not been accepted in a real window.

`Action.CreateQuicklink` and `Action.CreateSnippet` open XCast's native creation flow with the supplied name and link/text prefilled. The user confirms the entry before it is saved. Quicklink `icon`/`application` and Snippet `keyword` props now persist in host-owned SQLite metadata (snippet keywords use the same validation and uniqueness rules as native keyword assignment). Snippet text retains leading and trailing whitespace when saved; an all-whitespace value is still rejected. Quicklink application metadata is now used with an argument-resolved target through an argv-safe `open -a <application> <target>` invocation; the bridge accepts both the official application string and `Application` object, selecting its path (then bundle ID/name fallback) before sending the host event. Bundled `*-16` Quicklink icons are rendered in search rows, while arbitrary filesystem and remote icon paths are ignored. This creation flow is local and does not require an account. The action event is produced by an untrusted extension worker; the desktop host validates the entry kind, metadata size, icon allowlist, and application string before writing SQLite or launching. Focused GUI acceptance passed for these metadata fields (`/tmp/xcast-quicklink-metadata3.log`); the fixture is `scripts/acceptance/quicklink-metadata.py`.
`AI.ask` now accepts the public Raycast `creativity` option (`none`, `low`, `medium`, `high`, `maximum`, or a number clamped to 0–2) and forwards it as provider temperature. An `AbortSignal` rejects the returned promise immediately on abort and suppresses subsequent stream callbacks; the host request may finish in the background because the extension protocol does not yet expose cancellation. This improves API behavior but does not complete AI provider parity.

On 2026-11-04, `Grid.Item.content` accepts local image and built-in icon sources, fallback, mask, and a `{ color }` swatch; `accessory.icon` is drawn. `Grid.columns` and `Grid.Section.columns` control card widths and vertical keyboard movement. Root and section `aspectRatio` (`1`, `3/2`, `2/3`, `4/3`, `3/4`, `16/9`, `9/16`), `fit` (`contain` or `fill`), and `inset` (`zero`, `sm`, `md`, `lg`) now determine local image and color swatch dimensions; section values override root values. These are approximate pixel spacings, not measured Raycast layout parity, and the grid still limits media width to 160 px. Sections form separate card rows, and content images shrink to fit narrow cards. The results region scrolls within the fixed launcher window while the action hint stays visible; keyboard selection scrolls the selected card row into view. Grid section headings are outside the first card and no longer overlap its content. An isolated macOS window showed a `16/9` first section with `fill` and `lg` inset (`/tmp/xcast-grid-props-open.png`), then reached the second section's `small-0` item after two Down presses; all eight cards, its heading, and the action hint were visible (`/tmp/xcast-grid-props-down.png`). This earlier Grid acceptance covered local sources; the separate image source acceptance above covers HTTPS and data URIs. Local image paths are resolved by the host only inside the extension or bundled icon directories; the untrusted worker cannot supply arbitrary host paths through the view protocol. This is partial Grid compatibility, not complete Raycast SDK parity.

Grid keyboard scrolling now targets the selected card row, including later rows within the same section. A 24-card second section was exercised in an isolated macOS window: four Down presses from the first item selected `small-16` and showed its row plus the fixed action hint (`/tmp/xcast-grid-multirow.png`).

On 2026-11-04, a separate `extension-run` process with an isolated `XCAST_DATA_DIR` displayed a native macOS `confirmAlert` containing a blue PNG icon loaded from the extension's `assets` directory. The screenshot is `/tmp/xcast-alert-icon-accept-2.png`. Clicking Cancel returned `false` and invoked only the dismiss callback in the sandboxed worker. This verifies the native alert path; it is not an acceptance test of the full launcher search window. The public Raycast 2.10.1 type declares `Alert.Options.icon` as `Image.ImageLike`; XCast currently supports local or bundled image sources and local fallbacks through this path, with the existing Node and host path restrictions.


### 2026-11-05 — Local Notes and Quicklink/Snippet arguments (Phase A1/A2)

References: [Raycast Notes](https://manual.raycast.com/notes), [Quicklinks](https://manual.raycast.com/quicklinks), and [Dynamic Placeholders](https://manual.raycast.com/dynamic-placeholders).

Notes now have independent UUID identities, title/body editing, body search, previews, and the existing revision-aware sync queue/backfill/remote-apply path through the `notes` collection. ⌘N creates, ⌘E edits, Tab or clicking a summary row switches fields, Return moves from title to body or inserts a body newline, and ⌘Return saves. Delete requires confirmation. Empty titles and bodies above 1 MiB are rejected. Local Notes require no account. Notes are plaintext in SQLite and sync payloads; end-to-end encryption and end-to-end remote Notes sync acceptance remain absent.

Quicklinks and Snippets recognize `{argument}`, `name`, `placeholder`, and `default` attributes. Unnamed occurrences are independent; matching named occurrences share one input and conflicting attributes fail. Fields are required unless a default is present (including an explicitly empty default). Tab/Shift Tab or clicking a field switches input; Return advances/runs, ⌘Return runs, and Escape cancels. Missing required fields receive focus and an error. Quicklink values, including defaults, are percent-encoded as URL components; Snippets preserve raw text and whitespace. Substitution scans original tokens once, so user values containing placeholder syntax remain literal. Executing a resolved copy leaves the saved template unchanged. `options`, modifiers, other dynamic placeholders, and Raycast's three-argument limit are not implemented. This is partial built-in compatibility, not complete SDK compatibility.

Validation: `cargo test --workspace` passed (core 13, desktop 45, server 0), `cargo clippy --workspace` completed with existing warnings, and the desktop debug build passed. Regression tests cover malformed/quoted Unicode attributes, independent/shared fields, required/default values, single-pass substitution, URL component escaping/defaults, Notes identity/body search/sync revisions and body size limits. CI was added for macOS workspace tests, Clippy, and bridge tests; it has not run on GitHub.

Real macOS acceptance used only `/tmp/xcast-phase-a-acceptance`. Notes creation, multiline input, Tab, editing the same UUID, two identical titles, mouse switching with body retention, cancelled deletion, confirmed deletion of only the selected UUID, and Escape discarding an unsaved note passed. Screenshots: `/tmp/xcast-notes-body-acceptance.png`, `/tmp/xcast-notes-search-acceptance.png`, `/tmp/xcast-note-click.png`. Argument acceptance covered required validation (`/tmp/xcast-args-required.png`), Tab/Shift Tab/mouse navigation, raw Unicode Snippet output and defaults with exact clipboard comparison (original clipboard restored), and cancellation without opening a URL. A loopback HTTP receiver verified a path and repeated query value containing `京都/&?#% -._~` remained encoded, while the default query value decoded to `tea & 🍵`; SQLite retained both original templates. Screenshot: `/tmp/xcast-args-url-acceptance.png`. These native built-ins run in the trusted desktop host; no extension process permission boundary was expanded.

### 2026-11-05 — Unit and currency conversion (Phase A3)

References: [Raycast Calculator](https://manual.raycast.com/calculator) and [Frankfurter v1 API](https://frankfurter.dev/docs/v1/).

The `=` calculator accepts four-token conversions such as `= 1 mi to km` and `= 32 F in C`. Supported dimensions are length, mass, volume (explicit US/Imperial gallon names), and Celsius/Fahrenheit/Kelvin temperature. Incompatible dimensions, nonfinite results, ambiguous bare gallons, and temperatures below absolute zero are rejected. Results remain ephemeral and Return copies the numeric value. Natural-language parsing, dates, arbitrary units and other Raycast calculator features remain absent.

Currency conversion such as `= 100 USD to CNY` runs in the trusted desktop host, using Frankfurter/ECB daily rates with EUR as pivot. The host fetches in the background, validates the response, limits response/cache size to 128 KiB, caches for 24 hours, permits one request at a time, and applies a 60-second retry backoff. It displays provider/as-of date and `cached/offline` for stale rates. The HTTPS provider is fixed, DNS is pinned to a public address, and proxies/redirects are disabled. `xcast-core` has no network client. Local units and cached currencies require no account. Coverage is limited to provider currencies; cryptocurrency, intraday market rates, and natural-language currency parsing are not supported.

Real macOS acceptance: `= 1 mi to km` copied exactly `1.609344`; `= 100 USD to CNY` fetched rates dated 2026-11-04 and displayed `667.231738706 CNY`. After restarting the isolated app under a Seatbelt profile denying outbound network and forcing the cache stale, the same result remained visible with its date and `cached/offline`; Return copied exactly `667.231738706`. The original clipboard and keyboard input source were restored. Screenshots: `/tmp/xcast-unit-acceptance.png`, `/tmp/xcast-currency-live-acceptance.png`, `/tmp/xcast-currency-offline-acceptance.png`.

Validation: core tests cover dimensions, affine temperatures, invalid conversions, formatting, zero result limit, no persisted entries and no Calculator sync queue. Desktop tests cover query classification, cross rates/EUR, invalid dates/rates, overflow, cache reopening, offline fallback, concurrent request suppression and backoff. The workspace suite passed (core 16, desktop 54 including A4 tests, server 0), Clippy completed with existing warnings and the desktop debug build passed. One earlier workspace run hit the existing browser replacement/disconnection test; the subsequent full suite passed. This does not establish complete Raycast or SDK compatibility.

### 2026-11-05 — Spotlight file search (Phase A4)

Reference: [Raycast File Search](https://manual.raycast.com/file-search). The root command `Search Files` opens a dedicated local search mode. Filenames use `/usr/bin/mdfind -0 -onlyin ROOT -name QUERY`; `content: QUERY` uses Spotlight's indexed content/metadata query syntax. Default scope is the user's home directory; `XCAST_FILE_SEARCH_ROOTS` accepts 1–16 existing absolute directories separated by the platform path separator (`:` on macOS). This relies on Spotlight indexing and existing OS access; it does not request Full Disk Access or build another index.

Queries debounce for 180 ms and run outside the UI thread. Changing the query, leaving the mode, or dropping the launcher cancels prior work; generation checks prevent stale results from updating another query/mode. Each Spotlight process has a four-second deadline and a 1 MiB output cap. Results are capped at 80, deduplicated, and checked against canonical root paths, including symlink targets. NUL-separated paths preserve newline-containing filenames. Results are ephemeral `File` entries; nothing is written to entries or sync queues. Return opens with the default macOS application; ⌘Return reveals in Finder; ↑/↓ select and scroll; Escape returns to root search. Quick Look, content previews, non-indexed filesystem traversal, custom ranking and complete Raycast search/action parity remain absent. This trusted host feature does not expand extension permissions and needs no account.

Validation: workspace tests passed (core 16, desktop 54, server 0), Clippy completed with existing warnings and the desktop debug build passed. Five file-search tests cover literal argument boundaries/content mode, canonical scope/symlink escapes, deduplication/newline paths, process failure/cancellation, success/output cap, and timeout after stdout closes.

Real macOS acceptance used `/tmp/xcast-phase-a-acceptance` with the project as its configured root. Filename search returned `docs/compatibility.md`; ⌘Return selected exactly that path in Finder, verified through Finder's selection API. `content: Frankfurter` returned the compatibility document and currency source even though their filenames do not contain the term. Return opened the document in the default app (`mdnb`, window `compatibility`). Escape during a new query returned to root search without late results replacing root entries. Screenshots: `/tmp/xcast-files-name-acceptance.png`, `/tmp/xcast-files-content-acceptance.png` (Spotlight metadata expression), `/tmp/xcast-files-text-acceptance.png` (content words), `/tmp/xcast-files-cancel-acceptance.png`. The owned test process was stopped and the original keyboard source restored.

### 2026-11-05 — Local sandboxed Script Commands (Phase A5)

References: [Raycast Script Commands](https://github.com/raycast/script-commands),
[arguments](https://github.com/raycast/script-commands/blob/master/documentation/ARGUMENTS.md)
and [output modes](https://github.com/raycast/script-commands/blob/master/documentation/OUTPUTMODES.md).

`script-commands-add FOLDER` registers executable UTF-8 shebang scripts with
schemaVersion 1, title and mode metadata. Startup rescans registered folders;
removed scripts and missing directories lose their entries, broken links are
skipped and escaping symlinks are excluded. Registrations are local and do not
enter synchronization queues. Text arguments 1–3 support optional and
percentEncoded values through the launcher's argument form. Values are separate
argv entries, without shell interpolation. packageName, platform macos and
currentDirectoryPath are supported. Password/dropdown/secure arguments and
needsConfirmation true are explicitly rejected.

fullOutput uses a plain fenced-code Detail page; compact displays the last stdout
line; inline displays the first line on manual execution; silent emits no output.
There is no ANSI terminal emulation, inline subtitle refresh or refreshTime
scheduler. Silent behavior follows the XCast plan and differs from Raycast's HUD
behavior. Esc cancels; stale runs cannot overwrite the active view. Failures show
status and the last stderr line.

Seatbelt is the sole script boundary: no network by default and writes restricted
to per-script storage, with **broad file reads allowed**. There is no Node
permission layer or secret-file isolation. The script's own @xcast.network true
and @xcast.writePaths JSON metadata opt into network (including local network) or
up to 16 existing writable directories, without a separate authorization dialog.
The host clears inherited environment variables. Runs have a 10-second deadline
and combined 1 MiB stdout/stderr cap. Process-group cleanup kills ordinary
descendants, but a script deliberately creating a new session can survive while
retaining Seatbelt. CPU and process counts are not hard-limited. See
[Script Commands](script-commands.md) for the precise supported subset.

Validation: workspace tests passed (core 16, desktop 61, server 0), including seven
Script Commands tests covering metadata, literal/encoded arguments, removal and
missing-directory recovery, links, default/explicit writes, real loopback network
denial/allow, output limits, timeout, cancellation and exit/stderr handling. Clippy
completed with six existing desktop warnings. Successful sandbox tests use the
production 10-second budget to allow concurrent macOS sandbox startup; the
independent 150 ms timeout regression remains.

Real isolated macOS acceptance (`/tmp/xcast-a5-acceptance`) verified two arguments
containing Unicode and shell syntax, exact argv output and storage contents, and
absence of an injected file; compact last-line output; silent storage writes
without stdout appearing; forbidden /tmp writes rejected with visible status;
and Esc cancellation with no delayed write or view replacement after nine
seconds. Screenshots: `/tmp/xcast-a5-full-acceptance.png`,
`/tmp/xcast-a5-compact-acceptance.png`, `/tmp/xcast-a5-silent-acceptance.png`,
`/tmp/xcast-a5-denied-acceptance.png`, `/tmp/xcast-a5-cancel-acceptance.png`.
The owned process was stopped and the previous keyboard input source restored.
This implements the planned A5 subset, not full Raycast Script Commands or SDK
compatibility.

### 2026-11-05 — A6 local clipboard history and SDK history offsets

The launcher now provides opt-in Clipboard History with text/HTML/one-file capture,
search, copy, paste, pin, delete, confirmed clear and configurable retention.
Capture runs in a native helper, skips concealed/transient/generated/restored
pasteboard markers and payloads above 1 MiB, and restarts after failure. History
stays local and is excluded from sync. The data directory and SQLite files have
private permissions. This is not encryption or secure physical deletion.

`Clipboard.read` / `readText` support integer offsets 0–5; prior items exclude
current content and follow capture order independently of pin ordering. Clipboard
copy/actions publish concealed/transient markers atomically. Host clipboard JSON
uses stdin. History paste hides the launcher and runs automation off the main
thread so focus can return to the previous application before Command+V.

Validation: core 19, desktop 61 and bridge 98 tests passed; desktop build and the
ad-hoc-signed development bundle passed. The real isolated macOS acceptance script
`/tmp/xcast-a6-final-acceptance.py` verified exact `A6_ALPHA` delivery into an
NSTextView, paused capture, rejection of an actual oversized pasteboard payload,
Escape cancelling clear, and repeated confirmation clearing pinned items too.
Screenshots: `/tmp/xcast-a6-paste-accepted.png` and
`/tmp/xcast-a6-clear-accepted.png`. Test processes stopped, clipboard and keyboard
input source restored. See [Clipboard History](clipboard-history.md) for the
permission boundary and limitations, including missing images/multi-file capture
and `closeMainWindow: false` paste.

References: [Raycast Clipboard](https://developers.raycast.com/api-reference/clipboard),
[Actions](https://developers.raycast.com/api-reference/user-interface/actions),
[pasteboard conventions](https://nspasteboard.org/).


### 2026-11-05 — A7 local snippet keyword expansion

Reference: [Raycast Snippets](https://manual.raycast.com/snippets).

Select a Snippet and press ⌘⇧K to set a unique, case-sensitive visible-ASCII
keyword of 2–64 characters. Text Expansion settings provide explicit permission
requests, Enable/retry, Pause and editable app exclusions. Observation is off by
default and requires at least one eligible snippet. Keywords and settings stay
local; no account is needed. Terminal, iTerm2, 1Password and System Settings are
excluded by default. Space, Tab and Return trigger expansion and retain their
normal behavior. Live snippet edits reload; helper crashes restart, permission
denial requires a manual retry, and parent termination stops observation.

The trusted native CGEventTap helper has the user's Accessibility/Input Monitoring
access without its own Seatbelt profile; Node extensions gain no new permission.
It receives configuration through stdin, never uses the clipboard, and keeps the
current token, pending body and up to 256 subsequent keyboard events in memory.
Bodies are capped at 16,384 UTF-16 units and inserted asynchronously in chunks of
at most 4,096 units without splitting surrogate pairs. A temporary AX failure
pauses insertion pending confirmation of the same safe field; a five-second
failure, focus change or cancellation discards pending input. Already inserted
text cannot be rolled back. Secure-field detection is best effort. Browser
password fields, IME, remapped keys and custom editors are not generally accepted.
Argument templates and non-ASCII keywords are unsupported. See
[Text Expansion](text-expansion.md) for the complete boundary.

Validation: workspace tests passed (core 23, desktop 64, server 0), bridge 98 tests
passed, formatting and the ad-hoc-signed bundle passed. Clippy completed with six
existing desktop warnings. Native helper self-tests include transient and sustained
AX failures. The reproducible real-window suite
`python3 scripts/acceptance/text-expansion.py` passed nine checks: input control,
maximum 8,192-emoji body, ordered buffered typing, surrogate boundary and consecutive
expansions, suffix rejection, Tab, Return, secure field and maximum-length keyword.
An additional eight real-window checks covered ⌘K without implicit enable,
enable into another app, Pause, exclusions, live Unicode/multiline edits, helper
crash recovery, secure fields and parent cleanup. Logs:
`/tmp/xcast-a7-durable-acceptance.log`, `/tmp/xcast-a7-window-acceptance.log`.
Screenshots: `/tmp/xcast-a7-teh8p8o1/accepted.png`,
`/tmp/xcast-a7-settings-window.png`, `/tmp/xcast-a7-active-window.png`.
Owned test processes stopped and the keyboard input source was restored.
This completes the planned A7 subset; full Raycast SDK compatibility remains open.

### 2026-11-05 — B1 streaming AI, frecency and failure toasts

References: [useAI](https://developers.raycast.com/utilities/react-hooks/useai.md),
[useFrecencySorting](https://developers.raycast.com/utilities/react-hooks/usefrecencysorting.md),
[showFailureToast](https://developers.raycast.com/utilities/functions/showfailuretoast.md).

The separate `@raycast/utils` shim now provides `useAI`: streamed text updates,
`execute` and `stream` options, creativity/model forwarding, loading/error state,
awaitable manual revalidation, latest lifecycle callbacks, and stale/unmounted
result suppression. `onData` receives `undefined`, matching the upstream hook's
void task result; text is exposed as `data`. Default failures show Retry and Copy
Logs; custom `onError` suppresses the default toast. `showFailureToast` supports
custom title/message/primary action and copies stack/message only on demand.
It does not implement the public Raycast extension Report Error submission flow.
Background-toast suppression relies on `environment.launchType`, which currently
reports `userInitiated`; background launch metadata remains a separate gap.

`useFrecencySorting` uses a ten-day exponential half-life and 100 points per
visit, persists rankings through extension-scoped Cache, and supports namespaces,
custom string keys, stable unvisited order or a comparator, visit and single-item
reset. Legacy score/timestamp entries are normalized on writes. Same-worker
consumers update together; cache eviction and the lack of live cross-worker
synchronization still apply.

Validation: bridge 108/108 and desktop 64/64 tests passed; the development bundle
built and passed ad-hoc signature verification. The ten tests in
`extensions/bridge/utils.test.mjs` cover streaming, prompt changes, manual and
non-streaming requests, failure/retry, cancellation, latest callbacks, custom
errors, persistence/reset/namespaces/decay/subscriptions, and Copy Logs.
`python3 scripts/acceptance/utils-hooks.py` passed seven real isolated macOS
window checks using the host's local SSE provider: partial and complete text,
visited order, ranking restored after process restart, reset, provider failure,
and recovery after clicking the visible inline Retry button. Screenshots:
`/private/tmp/xcast-utils-window-zzq6e7q6/stream-partial.png`,
`/private/tmp/xcast-utils-window-zzq6e7q6/ranking-persisted-after-restart.png`,
`/private/tmp/xcast-utils-window-zzq6e7q6/provider-error.png`, and
`/private/tmp/xcast-utils-window-zzq6e7q6/provider-recovered.png`.
The Reload action was invoked with Tab/Return; an earlier Command+R attempt did
not start a request, so this run does not establish that shortcut's compatibility.
Owned processes stopped and the prior keyboard input source was restored.

The untrusted Node worker gains no new network or process permission. AI uses
the existing host-mediated provider path and needs provider configuration;
aborting a hook suppresses worker results but does not cancel host HTTP work.
Local ranking and failure toasts need no account. This completes these B1 items,
not all utilities or the complete SDK. Remaining utilities and limits are tracked
in [SDK research](raycast-sdk-research.md).

The user selected research into Raycast's OAuth callback convention for B4.
[OAuth research](raycast-oauth-research.md) records official Web/App/AppURI/CIMD
contracts and their difference from XCast's fixed loopback redirect. Research
does not establish hosted-relay ownership, scheme registration, third-party
provider login, or compatibility with existing Raycast-only OAuth registrations.

### 2026-11-05 — B4 OAuth PKCE with XCast callback identities

References: [OAuth](https://developers.raycast.com/api-reference/oauth.md),
[OAuthService](https://developers.raycast.com/utilities/oauth/oauthservice.md),
and [RFC 7636](https://datatracker.ietf.org/doc/html/rfc7636).

`OAuth.PKCEClient` now follows the public Authorization Code + PKCE S256 request
conventions using XCast's own identities. App uses
`xcast://oauth?package_name=<manifest.name>`; AppURI uses
`dev.xcast.xcast:/oauth?package_name=<manifest.name>`. The macOS development bundle
registers both schemes. Web requires an explicitly configured owned HTTPS relay
or `extraParameters.redirect_uri`, including queryless URLs. CIMD requires an
explicit owned HTTPS client metadata URL and uses `dev.xcast.xcast:/oauth` as its
callback. XCast-specific Loopback retains `http://127.0.0.1:18443/callback` and
only listens during that authorization. No Raycast login, relay, metadata,
credentials or URL schemes are used as XCast's identity. Provider registrations
must accept the XCast client ID and exact redirect URI.

Requests use random state/verifier and enforce client ID, redirect URI and S256
bindings, reject duplicate protected parameters and concurrent authorization on
one client, and route callbacks to a pending session. Wrong routes, supplied
wrong package names, denial and replay are handled; ending an extension session
cancels pending authorization. Native URL delivery wakes the launcher. A mode-0600
local socket supports explicit CLI callback forwarding. Tokens use macOS
Keychain namespaces scoped by extension directory and providerId (providerName
fallback), survive worker restarts, and preserve stored client/revocation
metadata across token updates. Logout removes local tokens before best-effort
asynchronous provider revocation, preferring refresh tokens and sending client ID
and token type hint, with no redirects and a ten-second timeout.

`PKCEClient.exchangeCode()` is an XCast addition for host-mediated token exchange;
the shim supplies the authorized code and original request parameters. Host token
responses are read with a 64 KiB limit and requests time out after thirty seconds.
The untrusted worker still has seatbelt network denial and Node filesystem,
child-process and native-addon restrictions. OAuth network operations and
Keychain access run in the host; HTTPS and local HTTP endpoints are allowed.
This does not transparently support existing extension token requests made with
fetch/axios or establish host authorization of arbitrary worker-supplied codes.
Local launcher features and extension OAuth need no XCast account.

Validation: bridge 114/114 and desktop 72/72 tests passed, including six OAuth
shim tests, callback routing/replay/cancellation/socket tests, and a local token
provider test for successful and oversized responses. The development app built
and passed ad-hoc signature verification. A local sandboxed-extension protocol
run completed five exact PKCE exchanges, provider namespace isolation, restart
restore, denial/replay rejection, local logout and provider revocation; artifacts:
`/private/tmp/xcast-oauth-window-wr8nm2m3`. That run's screenshots were stale
because the macOS session was locked: it establishes protocol behavior, not
visual correctness. The revised `scripts/acceptance/oauth.py` preflights lock and
Accessibility state and requires expected screenshot text via OCR. Its current
preflight correctly stops on the locked desktop; full visual rerun is pending
user unlock. No real-window success is claimed for this change.

The fixture disables browser consent and simulates owned Web/CIMD configuration;
real provider consent, deployed HTTPS relay and CIMD discovery remain unverified.
`OAuthService`, automatic refresh, transparent extension network-client support,
and a unified settings logout UI remain open. Setup and examples:
[XCast OAuth](oauth.md). This completes the underlying B4 PKCE work, not all
OAuth utilities or full Raycast SDK compatibility.

### 2026-11-05 — B4 unlocked OAuth window acceptance

After the user unlocked macOS, `python3 scripts/acceptance/oauth.py` passed
with the final development bundle. A sandboxed extension completed five exact
PKCE exchanges against the local provider using App, AppURI, Web, Loopback and
ClientIdMetadataDocument. Real Keychain storage, providerId isolation, restoration
after a process restart, local logout and provider revocation, rejected routes,
denial and replay were exercised. Native callback delivery also restored the
extension's hidden window before the screenshot helper activated the app.

Expected window text was checked by OCR for each initial, authorized and signed
out state, plus restart restoration and provider denial. Representative final
screenshots were visually inspected. The acceptance harness now sends keyboard
input through System Events scoped to the test PID: its earlier direct
`CGEvent.postToPid` Return did not trigger the action in this run. No OAuth
production-code change was needed for this input correction.

Final log: `/tmp/xcast-oauth-unlocked-final-acceptance.log`. Artifacts:
`/private/tmp/xcast-oauth-window-43oejdpv`, including
`ClientIdMetadataDocument-authorized.png`, `App-restored-after-restart.png`,
`App-denied.png` and `Web-signed-out.png`. The run exited successfully; owned
processes stopped, fixture Keychain entries were removed and the prior input
source was restored. The earlier bridge 114/114, desktop 72/72, formatting,
bundle-build and signature checks remain applicable; subsequent edits only
changed the acceptance harness and documentation.

Browser consent remains disabled in this fixture; Web relay and CIMD endpoints
are simulated owned configuration. This verifies local window/protocol behavior,
not real provider consent, a deployed relay or remote metadata discovery. The
remaining OAuth utilities and full SDK gaps above remain open.

### 2026-11-05 — B1 OAuthService, access-token wrapper and refresh

References: [OAuthService](https://developers.raycast.com/utilities/oauth/oauthservice.md),
[withAccessToken](https://developers.raycast.com/utilities/oauth/withaccesstoken.md),
[getAccessToken](https://developers.raycast.com/utilities/oauth/getaccesstoken.md).

The separate `@raycast/utils` package now exports generic `OAuthService`,
`withAccessToken` and `getAccessToken`. The service coalesces concurrent calls,
reuses valid tokens, reauthorizes when the granted scope is insufficient and
refreshes expired tokens. It supports a separate refresh URL, JSON/form body
encoding, personal tokens and custom token/refresh response parsers. Refresh
preserves omitted refresh/id tokens and scope, and persists rotated fields.
Any refresh HTTP failure clears the old credentials and falls back to
authorization (including 503), matching `@raycast/utils@2.3.3`; token response
parser errors still surface directly.

The wrapper authenticates view, no-view and menu-bar commands before invoking
their implementation, preserves props, calls `onAuthorize`, and publishes
command-scoped synchronous access through `getAccessToken`. The id token is
included in callback parameters only when a client was supplied. View failures
render Retry; menu-bar failures expose a retry item. Unmounted views suppress
late results/callbacks; in-flight host HTTP requests are not cancelled.

The Rust host handles both grants, with HTTPS or loopback HTTP endpoints,
30-second timeout, no redirects, 32 KiB request and 64 KiB response limits.
Provider error descriptions/bodies are not returned to the worker; only status
and a bounded OAuth error identifier are exposed. `refreshTokens` and the
encoding/raw-response transport options on `exchangeCode` are XCast additions,
not official PKCEClient methods. Extensions still run with the existing
Seatbelt network denial and Node permissions. Host-mediated OAuth requests do
not enforce a manifest provider-domain allowlist or independently prove the
worker's submitted code/refresh-token ownership. Local use needs no account.

Validation: bridge 124/124 tests passed, including ten new OAuth utility tests.
One regression specifically verifies that unmounting during an asynchronous
`onAuthorize` immediately clears the published token, before the callback ends.
Desktop transport tests exercise real local HTTP requests for both grants and
encodings, exact fields/escaping, custom raw responses, input rejection, size
limits and redacted errors. A further end-to-end regression,
`oauth_service_refresh_and_retry_through_sandboxed_worker`, passed with the real
Seatbelt/Node worker, Rust host, local HTTP provider and isolated Keychain item:
503 preserves old credentials, the serialized Retry action recovers, omitted
refresh/id/scope fields survive, and a new worker reuses the saved token without
another provider request. This test exercises protocol behavior, not a window.
The development bundle built and passed ad-hoc signature verification.

Final desktop serial suite: 75/75 passed (`cargo test -p xcast-desktop --
--test-threads=1`). The preceding default parallel run passed 74 tests but failed
the existing `older_disconnection_preserves_replacement_and_idle_disconnection_clears_it`
browser test; that test passed in isolation and in the serial suite. The cause
of that intermittent parallel failure is not established by this OAuth change.
Formatting, JavaScript syntax and the new Python acceptance script's AST checks
also passed.

Logs: `/tmp/xcast-oauth-utils-bridge-final-tests.log`,
`/tmp/xcast-oauth-utils-desktop-tests.log` (74/74 before the new sandbox test),
`/tmp/xcast-oauth-utils-desktop-final-tests.log` (parallel failure),
`/tmp/xcast-oauth-utils-browser-retry.log`,
`/tmp/xcast-oauth-utils-desktop-serial-tests.log`,
`/tmp/xcast-oauth-service-sandbox-test.log`,
`/tmp/xcast-oauth-utils-bundle.log`.
`scripts/acceptance/oauth-service.py` now provides isolated form/JSON window
acceptance for PKCE, custom parsers, wrapper callbacks/helpers, Keychain restart,
successive refreshes and 503 Retry, with screenshot OCR and test-only cleanup.
The initial attempt stopped at the locked-session preflight (`/tmp/xcast-oauth-service-acceptance.log`). After unlocking, a complete rerun passed ten real-window checks: form/JSON authorization, restart restoration, refresh, transient 503 failure and Retry recovery (`/tmp/xcast-sdk-oauth-service-window.log`; screenshots `/private/tmp/xcast-oauth-service-stu5uur5`). Error/Retry and recovered-state screenshots were visually inspected. This uses an isolated local fake provider; real provider consent and a deployed HTTPS relay are still unverified. The prior five-mode PKCE window acceptance remains separate evidence.

Provider presets (`asana/github/google/jira/linear/slack/zoom`), transparent
fetch/axios networking, real provider consent, deployed owned HTTPS relay/CIMD
and a unified settings logout UI remain open. XCast uses its own application
identity and never defaults to Raycast-owned clients/proxies. This completes
the generic utilities and refresh path, not all OAuth utilities or the full SDK.

### 2026-11-05 — Command routing, utility helpers and cached-hook cleanup

`launchCommand` now accepts `extensionName`, `ownerOrAuthorName` and
`fallbackText` according to the official [Command API](https://developers.raycast.com/api-reference/command.md).
Cross-extension launches require a unique installed owner/extension/command
identity and a built, enabled target. The host asks for native Allow/Cancel
confirmation before running another extension; cancellation rejects the call
and preserves the source view. Same-extension calls remain prompt-free.
Foreground events carry the host-resolved target directory, rather than assuming
the source directory. Arguments, launch context, draft values and List/Form
fallback text reach the target through the existing launch props. Background
commands run in their own worker; menu-bar commands enter the native menu session
path and replace/relaunch that session with new props. The Promise resolves after
the host accepts the launch, without waiting for target completion.

Foreground worker dispatch must consume one matching host-approved payload from
the current session (at most 64 pending). A forged stdout protocol event cannot
bypass host validation or the native cross-extension prompt. Native confirmation
does not grant the source extension access to the target's files or network.
The host still lacks a comprehensive per-extension capability grant system.

`createDeeplink`/`DeeplinkType` support command and script URLs, string arguments,
launch type, JSON context and fallback text; generated defaults use `xcast://`.
The macOS URL handler resolves installed identities before showing confirmation.
Its GPUI callback now obtains the root from the already-updating window, avoiding
a nested window borrow that previously prevented delivery. Escape cancellation,
foreground/background/menu execution, List search callbacks, first text Form
field prefilling, literal script arguments and unknown-identity rejection passed
the isolated real-window script `scripts/acceptance/deeplink.py`.
Log: `/tmp/xcast-sdk-deeplink-confirmation.log`; screenshots:
`/private/tmp/xcast-deeplink-window-kvdyp2ly`.

`withCache` adds extension-scoped argument caching, expiration, validation and clearing,
including Date/Buffer result restoration and typed argument identities.
`getProgressIcon` and `getAvatarIcon` generate SVG data images;
`getFavicon` selects a provider URL or fallback without bypassing host image
loading restrictions. It accepts the official provider names, including the
`duckDuckGo` spelling alias. XCast intentionally keeps DuckDuckGo as its
default instead of Raycast's private relay default; network access to every
favicon provider has not been accepted. These are separate `@raycast/utils`
exports.

`useFetch` accepts a function input without requiring `mapResult`, matching the
official runtime default (`{ data: response, hasMore: false }`); when supplied,
custom mappings still control cursor pagination. `useFetch` retains XCast's
host-mediated HTTP limits and does not expose direct extension networking.

`useCachedState` now supports `cacheWriteDebounce`: pending values are visible to
subscribers immediately, functional setters read the latest pending value, and
key/namespace changes select independent state. The final subscriber unmount
flushes pending values. `useCachedPromise` uses typed command/callsite/function/
argument keys and persists fetched, paginated and optimistic results. It supports
default/custom/disabled rollback, preserves stale data on errors and prevents a
mutation from revalidating a changed key. This does not assert byte-for-byte
identity parity with Raycast's private cache algorithm or cross-process live
subscriptions.

The Rust host now sends a bounded worker close request and waits up to one second
for its matching acknowledgement before hard kill/wait. The worker suppresses
stale output, finishes the current action and unmounts React so pending cache
writes can flush. During shutdown, host calls are rejected, not executed. A
hanging action/cleanup, crash, forced kill or a disk failure can still lose
unflushed values. Real Seatbelt worker tests verify close and disconnected-control
shutdown restore 60-second-debounced values across runs; another test verifies
shutdown rejects host calls and respects its deadline.

The bridge suite passed 141/141 and the desktop serial suite passed 82/82.
Logs: `/tmp/xcast-sdk-bridge-final-tests.log`,
`/tmp/xcast-sdk-desktop-final-tests.log`. The macOS development bundle built and
passed ad-hoc codesign validation (`/tmp/xcast-sdk-final-bundle.log`). Local cache,
launch and helper features require no SaaS account. The Node and Seatbelt worker
boundary is unchanged: extension/bridge/own-storage reads, own-storage writes,
denied direct network and mediated host APIs. This is additional compatibility,
not complete Raycast SDK or extension ecosystem parity. `useFetch` and the SQL
helpers have since been added with the limits in the following sections;
OAuth provider presets, complete CommonMark/Spaces behavior and the extension
store remain open. `useExec`, `useStreamJSON` and `runAppleScript` are now
host-mediated and covered by bridge tests; `stream-json-window.py` additionally
verifies an item arrives before a real HTTP response reaches EOF. Process
helpers retain explicit timeout, cancellation and argument limits, and are not
a direct Node child-process escape hatch.

#### Command, cache, icon and native alert window acceptance

The isolated `scripts/acceptance/sdk-command-cache.py` passed real-window checks
for native cross-extension Allow/Cancel, foreground/background/menu routing,
fallback text, pending cached state, optimistic cached data and restart
restoration. Screenshots: `/private/tmp/xcast-command-cache-kiyrr_36`.
`scripts/acceptance/utils-icons.py` also passed its SVG avatar/progress/fallback
and dynamic icon recomputation checks; screenshots:
`/private/tmp/xcast-icons-window-6wfkutnn`. Representative screenshots from both
runs were visually inspected.

Native NSAlert helpers explicitly activate their application before displaying
the modal and bind the cancel button to Escape. The scripts identify the owned
alert by parent PID and command line and capture its elevated window layer.
They raise the launcher before inspecting its view after the helper exits.
These checks do not establish every application-focus transition or arbitrary
keyboard shortcut reliability.

### 2026-11-05 — Host-mediated useFetch

`@raycast/utils.useFetch` now supports JSON or text defaults, custom Response
parsers, `mapResult`, methods, headers and string/URLSearchParams/ArrayBuffer/
typed-array/Blob/FormData/ReadableStream bodies. Function inputs support
cursor/lastItem pagination, with only the first page restored from persistent
cache and the official 50-item terminal-page default. URL factories resolve
after render; thrown factory errors enter the normal error/onError lifecycle
instead of escaping React rendering. Execution gating, keep-previous-data,
loading/error callbacks, revalidate, optimistic mutation, rollback,
AbortSignal and stale/unmounted result suppression use the existing hook
lifecycle. Optimistic mutations cancel the in-flight request and revalidate in
the `finally` path, including failed mutations. Complex request bodies are
encoded asynchronously from a clone where necessary, so a Request created
during render is not consumed by key calculation.

`useStreamJSON` uses the same host transport in streaming mode: the host sends
response headers immediately and forwards bounded binary chunks into a native
`ReadableStream`; completed array items are exposed before EOF, with
`dataPath`, RegExp paths, transforms, filters, pagination and first-page cache
support. `Response.body` is therefore genuinely incremental for this hook and
for callers using the internal `hostFetch(..., { stream: true })` bridge.

The Rust host handles HTTP(S) with at most four in-flight requests per command
session, a 256 KiB request body, 2 MiB response, 64 KiB response-header budget,
15-second request timeout, five-second connect timeout and five redirects.
URL credentials, transport-controlled headers and CONNECT/TRACE/TRACK methods
are rejected. Cancellation is checked between host operations and response
reads; it cannot immediately interrupt an already-blocked connect/read.

This transport allows explicit HTTP(S) destinations, including loopback and
private network addresses. There is no per-extension network grant or manifest
domain allowlist. It does not replace global `fetch` or adapt arbitrary Undici,
Node or third-party network clients. Request bodies are capped at 256 KiB;
multipart boundaries are deterministic for hook identity, and stream bodies are
fully bounded before the host request starts.
The Node permission and Seatbelt direct-network denial remain in place.

Seven new bridge tests and two Rust transport tests cover the new path.
`scripts/acceptance/use-fetch.py` passed six real-window checkpoints for JSON,
text, POST body/headers, custom parsing, cursor paging, 503 with old data kept,
Retry recovery, first-page cache restoration after restart and suppression of
a stale slow result. Direct worker networking was rejected. Log:
`/tmp/xcast-fetch-window-retry.log`; screenshots:
`/private/tmp/xcast-fetch-window-sgeabhby`. Normal, error, restart and final FAST
screenshots were visually inspected. An earlier attempt timed out waiting for
one shortcut; the full rerun passed, and its intermittent cause is unresolved.

### 2026-11-05 — Read-only executeSQL and useSQL

`@raycast/utils.executeSQL(databasePath, query)` returns typed JSON rows from a
local SQLite database through the Rust host. `useSQL` adds execute gating,
callbacks, revalidate, optimistic mutation/rollback and stale-result
suppression. `permissionPriming` appears in the native prompt. Access-denied
errors produce `permissionView`, a Detail with a Full Disk Access Settings
action and Retry; ordinary errors have a customizable failure toast and Retry.

The host requires an absolute regular-file path. Each command session tracks
approved canonical path/device/inode identities; an unseen identity requires
native Allow/Cancel. The identity is checked again after the prompt to detect
replacement during approval. This is not a file-descriptor-pinned VFS: concurrent
filesystem changes after checking and before SQLite opens remain a race.
The extension gains no direct database file permission. Host SQLite opens
read-only, sets query_only and disables trusted schema. Its authorizer rejects
writes, ATTACH, PRAGMA and library loading; calls accept a single row-returning
statement. Committed WAL rows are supported with a concurrently open writer.

Limits: 64 KiB SQL, 256 columns, expression depth 128, 10,000 rows, 1 MiB
result/value, 500 ms lock wait and a three-second SQLite progress deadline.
Queries run synchronously in the session host loop with no immediate query
cancellation. The progress deadline is not a hard timeout for arbitrary OS I/O.
Binary blobs must be converted with SQL hex()/CAST unless already UTF-8 text.
General write SQL and unrestricted filesystem/database access are unsupported.

Four bridge tests cover transport, gating, callbacks, query changes, stale
results, mutation rollback and the permission view's Settings/Retry actions.
Rust tests cover grants, cancellation, session/file isolation, replacement,
WAL, typed rows, empty results, denied SQL and resource/time limits.
`scripts/acceptance/use-sql.py` passed real-window checks for Escape cancellation,
native Allow, typed query results, optimistic updates, query changes, direct
executeSQL and write rejection; independent SQLite inspection confirmed the
database was unchanged. Direct Node file access was rejected. Log:
`/tmp/xcast-sql-window.log`; screenshots:
`/private/tmp/xcast-sql-window-tzjgxko2`. Native approval, query, mutation and
write-denied screenshots were visually inspected. The actual macOS Full Disk
Access grant/restart flow is not yet accepted; its hook view is bridge-tested.
The final rebuilt bundle passed the same complete window script again after
the file-replacement check was added (`/tmp/xcast-sql-final-window.log`;
screenshots `/private/tmp/xcast-sql-window-n3s73xil`).

All local HTTP/SQL/cache/launch capabilities above work without a SaaS account.
These additions do not establish complete Raycast SDK compatibility.

### 2026-11-06 — FilePicker read authorization

`Form.FilePicker` now grants only the canonical paths selected by the user in
that form session. Extension `fs.readFile` and `fs.promises.readFile` calls for
those paths are mediated by the trusted desktop host; reads are limited to
regular files of at most 16 MiB, and directory paths, unselected paths,
symlink escapes, and malformed paths are rejected. The host returns bytes as
base64 and the bridge restores the requested encoding or `Buffer` value.
Synchronous reads continue to use Node's normal extension/storage permission
boundary and cannot read a FilePicker-selected external file. The extension
worker never receives a broad filesystem grant; local features remain usable
without an account.

### 2026-11-05 — Background command schedule persistence

The desktop host now has a persistent scheduler for manifest commands with an
`interval` (minimum 60 seconds). It claims each due command before launching it
with `launchType: "background"`, prevents overlapping runs, records timestamps
atomically, and restores them after restart. `disabledByDefault` is applied only
when a command is first discovered; a later local enable/disable choice is
persisted and survives manifest rescans. Scheduling is local and does not
require a SaaS account. The desktop host re-reads registered extension
commands and manifests every 15 seconds, reconciles them without resetting
timestamps or local enable choices, and executes claimed commands locally.
The scheduler and `extension-schedule enable|disable DIRECTORY COMMAND` CLI
share an atomic lockfile read-modify-write path, so a running host does not
overwrite a concurrent local choice. The CLI changes persisted local enable
state without requiring a SaaS account.

`scripts/acceptance/extension-scheduler.py` ran a real host process with a
60-second no-view command that incremented extension LocalStorage. It verified
live enable after startup, an automatic second increment after a complete
60-second period without re-enable, no increment across a complete 60-second
disable period, a third increment after re-enable, and no further increment
after the manifest interval was removed. Result: `extension scheduler 60s
enable/disable + interval removal: PASS`.

Manifest normalization now also preserves the official `license` and
`external` extension fields and command-level `keywords`, alongside the
previous command modes, arguments, preferences, metadata, and interval fields.
The macOS host rejects registration and background scheduling for manifests
whose `platforms` list excludes `macOS`; missing `platforms` remains portable.
Command search entries now use the manifest command subtitle when present.

Final bridge suite: 152/152 passed; desktop serial suite: 88/88 passed. Logs:
`/tmp/xcast-sdk-sql-bridge-final-tests.log` and
`/tmp/xcast-sdk-sql-desktop-final-tests.log`. The development bundle built and
passed ad-hoc signature verification (`/tmp/xcast-sdk-sql-final-bundle.log`).
Rust formatting and the two new acceptance scripts' Python syntax checks passed.
On 2026-11-05, Window Management gained macOS Space enumeration and movement. The helper resolves `CGSCopyManagedDisplaySpaces`, the reverse-engineered SkyLight ABI `SLSCopySpacesForWindows(connection, kCGSAllSpacesMask=7, windowList)` (exported as `CGSCopySpacesForWindows` on some hosts), and `CGSMoveWindowToManagedSpace` dynamically. The copy API is used instead of the unstable `CGSGetWindowWorkspace` ABI, so visible windows report their Space ID safely; active-space filtering is performed per display rather than against the first active display. `getDesktops()` returns opaque `space:<id>` entries (with active Spaces marked) and `setWindowBounds({ desktopId })` validates the target against the enumerated Spaces before moving the window. Systems where the private Space symbols are unavailable retain the prior screen-based fallback. The host never exposes the CoreGraphics connection or raw private IDs to extension code; Accessibility permission is still required for the window lookup/move path. The helper compiles on macOS; cross-Space pixel acceptance remains pending.

### 2026-11-06 — List/Grid controlled search and selection

List and Grid now preserve the official `searchText` and `selectedItemId` props in the live view protocol. The bridge applies these as initial values without overwriting later user search or selection events, exposes the effective selected index after filtering, and keeps null/no-match selections unselected. Deprecated `Grid.itemSize` is supported with the official Raycast mapping (small=8, medium=5, large=3 columns), while an explicit `columns` value remains authoritative. The desktop host consumes the initial search text and selected item index when entering an extension view. This is protocol and behavior compatibility; native pixel layout remains approximate.

The official `setWindowBounds` contract also permits a desktop-only move (the `desktopId` branch may omit `bounds`); XCast now accepts that form and returns after the Space move. Window enumeration uses all CoreGraphics windows and filters by the active Space, rather than relying on `optionOnScreenOnly`. Space display sizes now use the matching `NSScreen` when the CoreGraphics display UUID is available, with the primary screen as a safe fallback if a display identifier cannot be resolved.

### 2026-11-06 — Incremental `useStreamJSON` parser hardening

`useStreamJSON` now reads `file:` inputs (including `URL` objects) through a backpressured Node stream and parses HTTP/file bodies incrementally. String paths match the complete nested path (`a.items` will not select `b.items`), regular-expression paths are evaluated against the parsed dotted path, and the parser emits completed array items before EOF. EOF validates the complete JSON document, so nested wrapper braces are accepted while trailing garbage, trailing commas, and truncated nested documents are rejected. A 16 MiB decoded-document limit bounds the retained document needed for final JSON validation. Abort and parse-error cleanup cancels the body reader and always releases its lock. Pending `mutate` work from an obsolete input key can no longer revalidate or roll back the current key's data. This remains compatibility behavior inside the existing untrusted extension worker boundary; it is not a Node/filesystem sandbox.

On 2026-11-05, Raycast Tools and `resourceProvider` gained a complete local host round trip: manifest discovery, sandboxed worker dispatch, structured input/output validation, request-scoped native confirmation (including destructive styling, confirmation images, optional info values, and cancellation), and resource URI results. The Developer Tools launcher entry now lists both tools and resource providers and renders their JSON/markdown result in a detail view. The extension worker remains untrusted: it cannot open the confirmation dialog, access the host filesystem, or perform direct network I/O; it can only request these operations through the host protocol and its existing storage boundary. Local use remains account-free. The isolated acceptance fixture now raises the real launcher window, opens Developer Tools through System Events, then passes native confirmation approval, Tool output, and resourceProvider output; its artifacts are written under `/tmp/xcast-developer-tools-*`. Verification also passed `cargo check -p xcast-desktop`, `cargo fmt --all`, and the bridge suite (102 tests). This validates the host protocol and launcher entry, not pixel-identical Raycast Developer Hub behavior or every optional SDK field.
### 2026-11-06 — AI experimental decision API

The bridge now implements `AI.experimental_decide` from the Raycast API
contract. It validates `noul`, `score`, and `choice` question schemas, sends a
strict JSON decision request through the existing host-mediated AI transport,
and validates the returned answer shape and numeric bounds. This keeps the
extension process unable to access the provider directly; provider availability
and model configuration remain host concerns.

### 2026-11-06 — Searchable form and accessory dropdowns

`Form.Dropdown`, `Form.TagPicker`, and List/Grid search accessory dropdowns now open a host search popup. The popup filters titles and `keywords` case-insensitively, displays prepared icons and keyword hints, and supports mouse selection plus Up/Down/Enter/Escape. Dropdown selection sends its value; TagPicker toggles the selected value in its string array. The popup is a host-rendered compatibility surface and is not yet pixel-identical to Raycast's native menu.

### 2026-11-06 — Form persistence and search dropdown metadata

Form items now preserve the official `storeValue` metadata and restore values
after a successful `Action.SubmitForm` within the command worker. Values are
namespaced by command and are not shared with other extensions. `Form`
`enableDrafts` is carried into the view protocol and keeps form values while a
draft-enabled page is temporarily removed by navigation. Checkbox `label`,
and search dropdown `id`, `placeholder`, `defaultValue`, and `storeValue` are
also represented in snapshots. This is local process-scoped persistence; the
host may discard it when the worker exits, so it does not claim Raycast's
cross-launch durable storage semantics yet.

`Action.SubmitForm` preserves `enableDrafts` values when `onSubmit` returns
`false`, matching Raycast's documented failed-submit contract; thrown submission
errors already preserve the draft. A bridge regression test covers this path.

### 2026-11-06 — Window Management desktop-only moves

`WindowManagement.setWindowBounds` now accepts the host-supported
`{ id, desktopId }` form without requiring `bounds`, allowing an extension to
move a window to another macOS Space while preserving its current geometry.
The bridge regression test verifies the exact request and successful response;
the native host continues to validate the opaque desktop ID and Accessibility
permission. Bounds and fullscreen requests retain their existing validation.

### 2026-11-06 — `@raycast/utils` cache, storage, form, AI, and frecency parity

The bridge preserves Raycast-compatible cached-state sentinels and Date/Buffer
serialization, safely falls back on corrupted cache data, performs optimistic
LocalStorage updates/removals with failure toasts, and keeps `useForm` state
updates safe for imperative setters. `useAI`, `useFrecencySorting`, and
`showFailureToast` retain their streaming, decay, callback, and log-copy
behaviors inside the existing untrusted extension worker boundary.

### 2026-11-06 — List/Grid controlled search and selection

List and Grid now preserve the official `searchText` and `selectedItemId` props
in the live view protocol. The bridge applies these as initial values without
overwriting later user search or selection events, exposes the effective
selected index after filtering, and supports deprecated `Grid.itemSize` with
the official mapping (small=8, medium=5, large=3 columns). Explicit
`columns` remains authoritative. The desktop host consumes the initial search
text and selected item index when entering an extension view.

### 2026-11-05 — Native navigation callback acceptance fixture

The standalone `scripts/acceptance/navigation-callback-window.py` fixture now
covers the public callback sequence for `Action.Push`: `onPush` runs after the
page is mounted, `useNavigation().pop()` returns to the parent, and `onPop`
updates the parent React state. It records state through the extension's
LocalStorage and captures OCR evidence for the pushed and returned native
windows. `--static` validates the generated Raycast-style fixture
without launching a window; a full run requires an unlocked macOS session with
Accessibility and screen-recording grants. This verifies callback ordering and
host routing, not pixel-identical Raycast navigation animation.

### 2026-11-06 — SaaS launcher surfaces

The launcher exposes account, teams, billing, and AI entries backed by the
existing `/v1/account`, `/v1/teams`, team billing/entitlements, and team AI SSE
endpoints. Responses are redacted before rendering and errors show an
account-free local-use message; session tokens and passwords are never placed
in a view. Teams and AI use the existing ExtensionView list/form protocol.
Team member management is also reachable from each team: the members list
loads through `GET /v1/teams/{team}/members`, and its add, role, and remove
actions use the corresponding POST/PATCH/DELETE routes. Background SaaS
success and error status updates explicitly invalidate the native view so
results are visible without another key event.
For a populated Teams list, the global Create team action is also exposed in
the selected item's ActionPanel so it remains reachable through normal Tab/
Return keyboard navigation while preserving the root action for an empty list.
The same selected-item ActionPanel route exposes Add member for populated
member lists. Logging out now immediately replaces the account detail with the
login form, allowing another account to authenticate without reopening the
launcher command.

### 2026-11-06 — live view host parity

Headless `no-view` invocations close after the initial command result. Headless
`view` and `menu-bar` invocations remain alive as sessions, matching the
interactive launcher and allowing asynchronous hooks such as `useAI` to finish;
the SaaS acceptance harness waits for the completed `no-view` process. The
isolated SaaS AI acceptance passed the real worker → host → team SSE route,
stream aggregation (`SAAS STREAM`), entitlement usage, invalid-bearer rejection,
and free-plan request-21 quota rejection. It uses a dynamically unique Keychain
service and the bundle's normal `login` command (which calls the production
`session::store()` path); it neither reads nor modifies the production SaaS
service. The acceptance cleans up that isolated service after the run. The
focused native launcher evidence is also recorded in
`/tmp/xcast-saas-ai-resume4.log` with artifacts in
`/private/tmp/xcast-saas-ui-xg2owbmd`; it uses a loopback stub and does not
establish production AI credentials/provider parity.
AI
capability probing validates only the configured endpoint and never reads the
Keychain synchronously; authentication occurs when `AI.ask` is actually used.

### 2026-11-06 — ImageLike appearance variants

`ImageLike` sources, fallbacks, and tint colors now select their `light` or
`dark` variant from `environment.appearance`, with a deterministic fallback when
only one variant is supplied. Bridge coverage verifies both appearances; the
host still applies the selected mask/tint and enforces its existing image
resolution limits.

Controlled `List`/`Grid` `searchText` updates now immediately synchronize the
native search input, including updates that keep the same navigation depth.
Selection notifications clamp safely when a Form navigates to a shorter List,
so stale indices cannot produce an unknown selected item. Small Grid cards use
single-line ellipsis for title and subtitle. `ActionPanel.title` is preserved
in the snapshot and shown in the native action footer for root and item action
panels.

Small Grid title/subtitle widths now subtract the full 32 px of horizontal
card padding, keeping single-line ellipsis inside each card's content area.
Native mount OCR passed in `/tmp/xcast-grid-small-native5.log`; manual inspection
of `/private/tmp/xcast-grid-small-labels-6xcle70h/grid-small-labels.png` confirmed
eight distinct cards, title/subtitle ellipsis and visible content/accessory icons
inside card boundaries. OCR verifies mounting, not every clipped label or pixel
parity. The fixture explicitly activates/raises its owned window before capture;
a coordinate-only click can hit an occluding window and retain an old frame.

Tool confirmation omits the entire info name/value pair when `value` is
undefined, as specified by the public SDK, while retaining explicitly empty
values. Native acceptance passed cancellation, approval, the optional-info
display, Tool output, Escape back to visible Search, and resource-provider
selection/output (`/tmp/xcast-tool-info-native5.log`; artifacts
`/private/tmp/xcast-developer-tools-rszpgsmh`). The fixture selects the resource
through the searchable Dropdown popup rather than assuming Space cycles it.

The native host reconciles controlled List/Grid search snapshots with
in-flight user edits. Older React snapshots cannot overwrite text while a
native `search` callback is pending; the pending edit is released when the
worker publishes the matching controlled value, while action-driven
programmatic updates remain authoritative.

Controlled List/Grid selection uses the same monotonic reconciliation fence.
The bridge emits `selectionRevision` in both the view payload and the
top-level `view` event whenever a controlled item or native selection changes;
the host sends `selection_revision` with native selection controls and the
worker acknowledges that revision in the next top-level event. The host
immediately applies same-depth `selectedIndex`/`selectedItemId` updates and
ignores older snapshots, so a late native callback cannot replace a newer
programmatic selection. Rust and bridge regression tests cover stale, equal,
newer, and top-level acknowledgement revisions.

# 2026-11-05 metadata ColorLike and TagList click

Detail metadata labels and TagList colors accept transparent CSS ColorLike values; the native host preserves alpha for label text and tag chips. TagList items with `onAction` use stable hit-test IDs for mouse activation.

`List.Item.Detail` now registers TagList item `onAction` callbacks through the
same live action table as standalone `Detail` metadata, so native chip clicks
dispatch back to the owning extension worker after React updates.

The native launcher protocol now carries an extension ActionPanel with ⌘K. The
focused Metadata run includes an ActionPanel screenshot, but complete native
Cmd+K interaction acceptance subsequently passed (`/tmp/xcast-action-panel-final2.log`). The protocol renders the active
item's action title, icon, destructive style, and shortcut hint;
Up/Down and Return execute the selected action, mouse clicks execute directly,
and Escape closes the panel before closing or popping the view. Submenu and
panel override state continue to come from the existing worker snapshot/action
protocol. ActionPanel sections are preserved as ordered section headings in the
bridge action payload and rendered in the native panel. Selecting a submenu
keeps the panel open while the worker snapshot is reconciled; a normal action
closes it. The action list is bounded and scrollable when an extension exposes
more actions than fit in the launcher window.


### 2026-11-06 — Native host forms and search clearing

SaaS forms now retain native text and dropdown edits without an extension worker,
using the same host-only field update path as Developer Hub. Entering a new
view initializes its action selection, so moving from a multi-action account
page into a one-action registration/reset form cannot leave Return pointing
past the available actions. Worker-backed extension forms continue to send
updates over their existing field protocol. Regression tests cover built-in
SaaS values and rejection of unrelated view kinds.

Host-owned navigation also initializes a valid selected row in the new view,
honoring form autofocus and list selection. Returning from a multi-field member
form to a shorter members list therefore restores the member's actions instead
of falling back to the root Add member action. Worker snapshots retain their
existing controlled-selection lifecycle.

`clearSearchBar({ forceScrollToTop })` follows the public default `true` and
validates the optional boolean. The host clears text in both cases; by default
it also selects and scrolls to the first result, while `false` preserves the
current selection and scroll position.

### 2026-11-06 — OAuth client metadata identity

`OAuth.clientIdMetadataDocument` exposes the deployment's
`XCAST_OAUTH_CLIENT_METADATA_URL`. Missing, empty or whitespace-only values
leave it undefined; CIMD authorization then requires an explicit HTTPS
`clientId`. The host passes an empty environment value when unconfigured,
which is covered alongside the missing-value case. XCast follows the public
CIMD/PKCE mechanism with its own callback and identity; Raycast's metadata URL
is not used as a default client identity. Bridge tests cover configuration,
explicit client IDs and failure before authorization when identity is absent.

`usePromise` binds `Promise.all` to its constructor, matching the official
utility when it is passed directly as the promise function. Aborted requests
are ignored by both initial and paginated loads instead of being surfaced as
errors or failure toasts. `useStreamJSON` invokes `onData` for every page with
the Raycast pagination shape (`page`, `lastItem`, and `cursor`), including the
initial page and subsequent `onLoadMore` calls.

### 2026-11-06 — Menu session images and API 2.11.1

Each MenuBarExtra session now resolves root, nested item and alternate icons
from its own extension directory, including commands started before a launcher
extension is open. Completed image loads refresh stored menu views through the
same confined loader; remote-source restrictions remain unchanged.

Native acceptance passed (`/tmp/xcast-menu-bar-template-native2.log`; artifacts
`/private/tmp/xcast-menu-bar-window-ebao321j`). A test-only AppKit observer,
injected only into the isolated acceptance process, independently read the
actual status button's `NSImage.isTemplate == true` on the initial 18×18 icon
and the asynchronously loaded 12×18 replacement. It also confirmed images on
both primary and alternate native menu items. Native title/loading, tooltip
OCR, Option selection and callbacks passed; screenshots were inspected. This
closes the template-property observation gap, not complete visual parity.

The declaration baseline is now `@raycast/api` 2.11.1. Its two new AI.Model
values, `OpenAI_GPT-6.1_Terra` and `Vercel_Kimi_K3.1_Pro`, are included;
provider support still depends on the configured provider. Export (79 names)
and nested member (100 paths) audits report no missing values, with parser
regressions 4/4.

`useForm.reset()` clears errors and resets native refs without replacing hook
state unless truthy explicit values are supplied, matching `@raycast/utils`
2.3.3. Multiple native ref resets execute in sequence to avoid overlapping
React updates; each ref keeps its public void return contract, and its onChange
may subsequently update hook state. Queued resets are discarded when the
session closes or navigation replaces their original page, including a
same-depth replacement with identical field IDs. `useAI({ execute: false }).revalidate()`
leaves AI requests disabled until execution is enabled.

The two-field form passed real keyboard editing and no-argument reset through
a native Action shortcut (`/tmp/xcast-form-reset-native1.log`; artifacts
`/private/tmp/xcast-form-reset-window-2w8mgly9`). Both values returned to
Alpha/Beta, the active native input updated, and validation errors cleared.
LocalStorage assertions and manually inspected before/after screenshots agree.
This covers the exercised reset flow, not every form component or visual state.

Current complete regression: bridge 246/246
(`/tmp/xcast-sdk-2.11-bridge-final.log`), parser 4/4, Rust workspace 175/175
(core 24 + desktop 147 + server 4;
`/tmp/xcast-sdk-menu-session-workspace2.log`). Formatting and signed debug
bundle build passed (`/tmp/xcast-sdk-menu-session-bundle.log`).

### 2026-11-06 — Metadata images, tag alignment and disabled fetch

Detail and List.Item.Detail metadata Label/TagList icons now preserve ImageLike
`mask` and `fallback`. The host uses its existing confined image loader for
fallbacks, applies tint and renders circle/rounded-rectangle masks. Plain tags
retain their array position alongside decorated or clickable tags, preventing
an adjacent tag from inheriting the wrong icon or callback.

Native acceptance passed (`/tmp/xcast-metadata-fallback-native1.log`; artifacts
`/private/tmp/xcast-metadata-accessories-5b5jpodh`): clicking PLAIN leaves the
callback count unchanged, clicking CLICK TAG increments it, and existing
tooltip/root/empty/action-panel checks still pass. Manual screenshot inspection
confirmed the tinted fallback circle and rounded tag image. This covers the
exercised image combinations, not complete visual parity.

`useFetch` no longer evaluates a paginated URL factory while `execute: false`.
Enabling execution resolves page 0 and starts the request. A disabled mount
cannot resolve the request's cache key until the factory is enabled; regression
coverage checks the initial data and disabled-to-enabled transition.

Earlier metadata snapshot: bridge 240/240
(`/tmp/xcast-sdk-bridge-metadata-fallback-final.log`), parser 4/4, Rust workspace
174/174 (core 24 + desktop 146 + server 4;
`/tmp/xcast-sdk-workspace-metadata-fallback.log`). Formatting and signed bundle
build passed (`/tmp/xcast-sdk-bundle-metadata-fallback-final.log`).


## 2026-11-06 — Continuation plan, durable evidence and focused Phase B closure

Execution follows `docs/continuation-plan.md` in strict phase order, with local
Git commits only. CI dependencies and a permanent evidence policy are in place;
no remote was pushed and GitHub Actions has not been observed.

The [committed Phase B archive](evidence/2026-11-06-phase-b/README.md) records
focused native acceptance for Metadata, ActionPanel, MenuBarExtra (including
independently observed actual template images), Quick Look SIGKILL cleanup and
unrelated-preview isolation, AX fullscreen restoration, live Chromium native
messaging, controlled List/Grid, small Grid labels and component loading.
Form.DatePicker now presents an AppKit calendar alongside editable text. Both
controls share inclusive min/max and the bound date; calendar date-time changes
retain the time. Min-bound editing, calendar selection, DateTime cancel/accept,
and direct Action.PickDate cancel/accept passed on the final bundle.

PathLike Buffer/file-URL bytes use validated base64 wire values when UTF-8 is
unavailable. FilePicker display, callback/focus/blur, submission, reset and stored
values, host read grants, Finder output, open/reveal/Quick Look, clipboard and
history preserve the transport representation. Native Trash and application
lookup use raw CFURL filesystem representations and check roundtrip preservation;
clipboard file URLs avoid lossy Foundation String conversion. Tests cover invalid
wire values and binary path roundtrips. The local filesystem rejects creation of
non-UTF-8 filenames (EILSEQ), so actual operations on such files remain unaccepted.
Native FilePicker acceptance also passed selected Promise/callback reads,
hidden-file reads and rejection of unselected neighbors/forged grants, with
spaces, percent and hash in the selected path. SDK clipboard file roundtrips
passed string, Buffer and file URL inputs including Unicode and those reserved
characters; the acceptance script restores captured bytes for every original
pasteboard type only while it still owns the test clipboard content.
This preserves the existing capability boundary: host-selected exact canonical
paths grant reads; extensions receive no arbitrary filesystem/process capability.

Final automated checks passed: bridge 250/250, parser 4/4 and Rust workspace
180/180 (24 core, 152 desktop, 4 server), formatting, clippy with existing warnings,
79 official export names and 100 nested member paths without missing names, and
the ad-hoc development bundle. An independent review found and drove fixes for
clipboard history restore, ordinary HTTPS URL handling, native URL byte loss and
FilePicker focus callbacks; final review found no further concrete issues.

Only one usable Space and one display were available. Cross-Space acceptance
was explicitly skipped, and a reversible attempt to expose Mission Control's
add-desktop control did not succeed. Multi-display and complete comparative
visual-combination acceptance remain open. Phase B is not complete, so Store,
SaaS production hardening and release phases have not begun. The development
bundle is not Developer ID signed or notarized.


## 2026-11-06 — Grid content geometry and visible label ellipsis

Grid now separates the aspect-ratio content tile from its labels/accessories.
Section aspect ratios override the root; the default is square. Selection
outlines the content tile. Titles and subtitles stay on one line within their
column, and accessory icons trail the title. Native inspection exposed GPUI
nowrap measurement caching that clipped labels without an ellipsis; normal
whitespace plus a one-line clamp fixes the visible result.

[Committed evidence](evidence/2026-11-06-grid-layout/README.md) records eight
square tiles, eight long-label 3:2 tiles, 24 eight-column 16:9 section items,
three 3:4 section items, exact keyboard selection/scrolling across sections and
back, real List-item/Grid-root Cmd+G counts, and List/Grid content/accessory
hover tooltips. Review also caught and corrected an unintended legacy List
accessoryIcon placement change; its original below-title position and tooltip
passed native regression on the rebuilt final bundle. Final desktop tests passed 153/153; build, ad-hoc bundle,
formatting and clippy passed with existing warnings. Independent read-only
review is recorded in the archive. The official Raycast comparison is the
preceding archive's fixed reference; it was not rerun. Previous bridge and
workspace counts remain historical, not new checks from this increment.

The earlier claim that small Grid labels showed ellipsis is superseded by the
current inspected screenshots. Complete Raycast visual parity, cross-Space
movement, multi-display and real non-UTF-8 filesystem operations remain open.
Phase B remains open; no Store, SaaS production or release work was started.
Git delivery is local only; no GitHub Actions run is claimed.

## 2026-11-06 — List detail pane and Metadata alignment

`List.isShowingDetail` now keeps the list on the left and the selected item's
detail in a separate right pane, replacing the previous below-list rendering.
Each item's detail scroll container uses its item ID; SDK-generated IDs cover
items that omit an explicit ID. Metadata titles use a muted left column, while
icons, values and wrapping tags align to the right. Separators use a real line,
and metadata links attach their handler to the value region.

[Committed evidence](evidence/2026-11-06-metadata-layout/README.md) records four
long details (two explicit IDs, two generated IDs) starting at the top and
scrolling to the bottom without moving the left list or changing selection.
An item without detail clears the right pane; returning restores metadata.
Accessory tooltip, non-clickable/clickable tags, root/empty callbacks, action
panel, controlled List/Grid and navigation into standalone Detail passed native
regressions. Final desktop tests passed 153/153; build, ad-hoc bundle, formatting
and clippy passed with existing warnings. Independent review found no concrete
production-path issue with omitted IDs; the SDK assigns them before publication.

The official Raycast app was not rerun; the preceding archive remains the fixed
comparison reference. This closes the stacked-layout defect, not complete
typography, hit-target or visual-combination parity. Native link opening was not
rerun in this increment. Phase B remains open, including cross-Space movement,
multi-display and actual non-UTF-8 filesystem operations; later phases have not
started. Delivery remains local only, with no GitHub Actions run claimed.


### 2026-11-06 — ActionPanel compact overlay and pointer scrolling

ActionPanel renders as a 350-point lower-right overlay with a 320-point maximum
height, leaving the main List/Grid layout in place. Short submenus shrink to
content and use the current submenu title. Rounded rows show modifier symbols,
a default Return hint, submenu chevrons, destructive color and one-line title
ellipsis. Outside clicks dismiss the panel; Up/Down and Tab/Shift-Tab wrap and
keep the selected row visible. Automatic scrolling now runs on opening,
keyboard navigation and submenu snapshots instead of every render, fixing
pointer scrolling that snapped back to the selected action.
The Return hint follows the selected action when it has no explicit shortcut,
and the fallback key handler
dispatches declared shortcuts before plain panel navigation. Native acceptance
checks Cmd-Shift-Return both with the panel closed and open, with exact callback
counts and no selected-action misfire.

[Committed evidence](evidence/2026-11-06-action-panel-layout/README.md) retains
isolated native screenshots, synthetic fixtures and callback counts, plus the
controlled List/Grid regression. Desktop tests pass 154/154; build, ad-hoc
bundle, formatting and clippy pass with existing warnings. An earlier full run
hit the existing browser replacement/disconnection test once; its targeted
retry and subsequent full runs passed without changing browser code.

The official Raycast app was not rerun; the retained 2.11.1.0 screenshots are
the reference. Independent action search, exact typography/material, all icon
combinations, screen-reader behavior and complete pixel parity remain open.
Phase B is still open; cross-Space movement remains unsupported, and real
multi-display and non-UTF-8 file-operation acceptance remain pending. Store,
SaaS production and release phases have not started. Local commits only;
GitHub Actions has not run.


### 2026-11-06 — ActionPanel independent search and input preservation

The compact ActionPanel now has its own editable search field. Title filtering
is case-insensitive and retains original action indices, so selecting a filtered
result executes the correct callback. Empty results ignore Return/navigation
and replace the stale Return action hint with an empty-state/Escape hint;
Up/Down and Tab/Shift-Tab wrap matching rows. Opening clears the query and keeps
the previous action selection; entering a submenu resets the query for its scope.
The existing IME-aware TextInput is reused at compact size. Plain/Shift typing
and Cmd-A/C/X/V take precedence over declared actions while searching; other
modified action shortcuts retain their dispatch behavior.

[Committed evidence](evidence/2026-11-06-action-panel-search/README.md) records the
final isolated native ActionPanel run, including filtering, empty results,
global-hotkey focus, reopening, submenu transitions, mouse/keyboard/scroll and
dynamic override regressions. The List query remains unchanged during action
search, an edited Form draft submits through the filtered second action, and
typing after action/Escape/outside dismissal proves main-input focus restoration.
Desktop tests pass 156/156; the development bundle, formatting, clippy and fixture
syntax checks pass with existing warnings. Controlled List/Grid regression is
recorded in the same archive.

Acceptance calibration removed screenshot shadows for stable OCR coordinates
and re-raises the owned window after pointer movement before clicking. Earlier
runs failed mouse/outside-click checks; a focused five-click run and the final
full run pass with that calibration. This is not evidence that all earlier
failures had the same cause, or proof of an application mouse bug.

The official Raycast app was not rerun; the retained comparison remains the
reference. Real IME composition, exact typography/material, all icon/visual
combinations and complete pixel parity remain unaccepted. Phase B remains open,
including unsupported cross-Space movement, real multi-display acceptance and
native operations on actual non-UTF-8 filenames. Store, SaaS production and
release work have not started. Local commits only; GitHub Actions has not run.

## 2026-11-06 — Native visual polish, real Pinyin and cross-Space hardware acceptance

The main window now uses a compact 750×475 layout with neutral dark surfaces,
smaller extension header, footer and action popup, a 38% List detail pane,
Metadata columns, labels outside Grid tiles and preserved narrow-row accessories.
Selection resets when the component kind changes. Marked-text selection converts
UTF-16 offsets relative to replacement text, with a regression for a non-ASCII
prefix and replacement.

[Durable evidence](evidence/2026-11-06-phase-b-native-polish/README.md) retains
eight final-bundle captures against the unchanged synthetic fixture and earlier
official Raycast 2.11.1.0/API 2.11.1 reference. The official app was not rerun.
ActionPanel search/submenus/scroll/focus, Metadata callbacks/detail switching,
native calendar plus editable text, controlled List/Grid, small Grid ellipsis
and aspect ratios, and List/Grid/Detail/Form loading/callbacks passed native
regressions. Tall Grid tiles require scrolling to inspect lower labels.
MenuBar title/help, primary/Option alternate callbacks, exact tooltip OCR and
native toolTip/image properties passed. The observer records initial/replacement
template images at 18×18 and 12×18. MenuBar OCR now scales AX point coordinates
to Retina screenshot pixels; the preceding unscaled attempt failed. Personal
desktop screenshots and OCR crops are excluded from the archive.

Real system Pinyin passed composition, commit, Escape cancellation, backspace
and no unintended actions in main search, action search and Form. Selecting a
TIS input source alone did not activate the focused NSTextInputContext; physical
Ctrl+Space after focusing the owned window did. The original source is restored.
This is evidence for the tested system Pinyin path, not every IME.

Cross-Space movement is implemented using a guarded private SkyLight bridged
operation. SDK-driven moves to the external display's active Space and a
temporary inactive Space on the same display passed independent destination
screenshots/OCR, native membership and return-to-source checks. AX may omit
inactive-Space windows, so desktop-only movement permits an absent AX handle
after Accessibility authorization and window/PID/layer/user-Space validation.
Nil and empty bounds requests are treated as desktop-only moves. The temporary
Space was removed after acceptance and the original desktops were restored.
These results supersede the preceding unsupported cross-Space statements.

Physical dual-display acceptance passed a built-in `(0,0,1800,1169)` 2x display
and left external `(-2560,0,2560,1440)` 1x display, including negative origins,
positions below the built-in display, edge positions and roundtrip restoration.
Screen assignment uses greatest intersection with CGDisplayBounds. AppKit
ignored the tested straddling rectangle `(-400,100) 600×300` despite AX success;
an independent AppKit reproduction agreed. Arbitrary straddling geometry is
unaccepted. The private movement ABI is verified only on macOS 27.2 (26B123).
A three-second timeout may precede late completion; combined Space/bounds
changes can move the window successfully before a later AX error.

Desktop tests passed **157/157**, production build, ad-hoc bundle, fmt and clippy
passed (existing warnings), and native self-checks passed all four geometry and six bounds
assertions. Independent read-only review found no new definite
blocker after the empty-bounds/AX permission fixes. Fixture syntax, local evidence
links and diff whitespace were checked. The bridge/parser/workspace full suite
was not rerun this round; the preceding complete result remains historical.

Full visual parity remains open: materials, fonts/keycaps, icon/Metadata spacing,
hit targets and remaining combinations. Native operations on actual non-UTF-8
filenames remain unaccepted because this filesystem rejects fixture creation
with EILSEQ; binary-safe transport and CFURL byte roundtrips passed earlier.
Phase B remains open; Store/C/D have not started. Delivery is local only;
GitHub Actions has not run. This is not release signing or a parity certificate.

## 2026-11-06 — Verified bounds, editable date drafts and actual byte-path probes

[Durable evidence](evidence/2026-11-06-phase-b-bounds-byte-paths/README.md) retains
the final bundle's eight visual states and seven normalized retained-reference
comparisons. Shortcut key badges, footer Actions, Grid selection, Metadata links
and the shared IME-capable input inside the selected Form row are improved.
Choice-only/empty Forms keep keyboard focus. Materials, font weights, Form offsets,
Metadata/accessory spacing, submenu/footer and MenuBar combinations still differ;
complete visual alignment is not accepted.

Date/DateTime text editing now emits user changes without echoing host resets.
Composition must end and complete text must parse canonically within inclusive
min/max bounds. Invalid drafts remain visible across field switches and snapshots,
with inline errors and no date callbacks. All actions, including custom reset
actions, are blocked until correction; direct text correction and Calendar remain
available. Removed date fields and navigation clear obsolete drafts. Option+Return
opens the native calendar, preserving ordinary DateTime spaces. Native date,
calendar, direct Action.PickDate, Form reset and physical Pinyin main/action/Form
acceptance pass on the final bundle.

Window bounds now require four consecutive requested-field readbacks (50 ms,
1.2-second deadline). Failure restores original position/size and reports whether
restoration was confirmed. Native x-only/width-only updates and SDK dual-display
requests pass independent AX checks. The actual `(-400,100) 600×300` straddling
request is rejected on this macOS/Spaces configuration, with original
`(240,661) 520×288` geometry independently confirmed restored. This closes the
false-success behavior, not arbitrary cross-screen spanning support. Combined
Space/bounds requests remain non-atomic; restoration geometry is captured after
the Space move. Earlier accepted active/inactive Space movement remains historical.

An actual filename containing byte `ff` was created in an owned OrbStack volume.
Native macOS listing/stat worked; read/create/rename returned EINVAL, and unlink
returned success without deleting the file according to an independent Linux
oracle. Linux read/rename/unlink passed. SDK Buffer clipboard bytes roundtripped
exactly and original clipboard content was restored; application metadata returned,
but Trash failed. Overall native byte-path acceptance remains **incomplete**.
The pasteboard server may discard `public.file-url` for an unrepresentable file;
an additional private `dev.xcast.file-url` flavor preserves SDK byte-URL reads.
This is transport evidence, not proof that a native app can open the file. No SDK
filesystem permission expansion or Linux execution proxy was introduced.

Desktop tests **157/157**, development bundle, fmt, clippy (existing warnings),
Python syntax and native geometry/bounds self-checks **4/12** pass. Independent
static review found no definite new blocker after the date range/draft/IME fixes.
Bridge/parser/full-workspace suites were not rerun. Phase B remains open for full
visuals, arbitrary straddling rectangles and true native non-UTF-8 operations.
Delivery is local only; Store/C/D and GitHub Actions have not started.

## 2026-11-06 — Visual alignment and calibrated native regression

[Durable evidence](evidence/2026-11-06-phase-b-visual-alignment/README.md) retains
eight final-bundle visual states and seven normalized pairs with the unchanged
official reference. Compact shortcut badges, semibold List/Grid/action labels,
neutral Grid/action surfaces, Form header/control geometry, submenu ellipsis and
nested Return-badge treatment now follow the reference more closely. Footer
command pills resolve the command manifest icon before the extension icon and
clear cached icons when leaving the extension or entering host views. Extension
root canonicalization handles `/tmp` aliases while retaining path confinement.

The retained comparison icon has an invalid PNG IDAT checksum; its blank image
is not evidence against the icon renderer. A separate valid synthetic PNG fixture
verifies command override and extension fallback (1296 sRGB pixels each) and
clearing on host Diagnostics (zero). Screenshot pixel assertions convert the
embedded display ICC profile to sRGB. Image validation was not weakened.

A minimized native mouse loop reproduced an intermittently dropped synthetic
zero-duration click on attempt 4. Changing only the down/up interval to 80ms
passed 12 consecutive callbacks. The shared acceptance helper now includes that
press interval; no production handler or callback assertion was weakened. The
full ActionPanel regression then passed with three independent single-click
callbacks, keyboard, search, List/Form input preservation, submenu/scroll,
override, choice-only/empty Form focus and footer checks. Final-bundle date
text/calendar/draft guards, Form reset and physical system Pinyin main/action/Form
regressions also pass, run serially.

Desktop tests **157/157**, development bundle, fmt, clippy (existing warnings),
Python syntax and available ActionPanel/Form static fixtures pass. Only selected
synthetic owned-window captures, result JSON and logs are archived. Complete
visual parity remains open for materials/font metrics, Metadata/accessory spacing,
footer and MenuBarExtra combinations; the user-selected numeric date input plus
native calendar differs from the reference's expression entry.

The preceding bounds/byte-path evidence still applies: AppKit relocates the
tested straddling rectangle, which XCast explicitly rejects and restores;
actual byte filenames exposed through OrbStack permit macOS list/stat and SDK
clipboard roundtrip, but native read/write/rename/delete/Trash remain unaccepted.
The temporary volume was removed; no Linux proxy or new filesystem permission
was added. Cross-Space and ordinary multi-display evidence remains valid within
its recorded scope. Phase B remains open. Store/C/D and GitHub Actions were not
started; delivery is local only.

## 2026-11-06 — Metadata alignment and shared action shortcut submission

[Evidence](evidence/2026-11-06-phase-b-action-metadata/README.md) retains the
Metadata alternating rows, compact labels/tags, semibold link and narrow List
accessory clipping alongside the unchanged retained reference. Root action
search uses “Search for actions...”; submenus use “Search...” and an ellipsis.
Separate default keycaps reflect List/Grid/Detail Return + Cmd+Return and Form
Cmd+Return + Cmd+Shift+Return; explicit alternative shortcuts remain available.

Shortcut dispatch now passes a temporary index to the same submit path as
click/Return. This reaches native PickDate and SaaS/MCP host handlers, retains
date/IME guards and avoids stale selection when a secondary callback emits no
React snapshot. ActionPanel native counters independently verify secondary,
ordinary primary Return and subsequent primary Cmd+Return. PickDate custom and
default shortcuts cancel/accept correctly; invalid date drafts cannot dispatch.
Account login/register shortcuts produce exact loopback HTTP bodies. The SaaS
harness now targets inline field rows rather than overwriting its first field;
request assertions were preserved.

Desktop **158/158**, development bundle, fmt, clippy (existing warnings), syntax
and available static fixtures pass. Metadata, dates, physical Pinyin and visual
samples pass serial native regression on the final bundle. The full ActionPanel
run preceded only the final keycap string normalization; final visual capture
covers those keycaps. Independent read-only review found no remaining definite
issue in this increment. Full workspace/bridge/parser and all SaaS surfaces were
not rerun; this increment covers isolated Account host actions.

Phase B remains open: exact materials/fonts and all footer/MenuBarExtra visual
combinations are incomplete. Earlier AppKit spanning rejection/restoration and
actual OrbStack byte-filename operation failures remain authoritative; no global
Spaces change, filesystem proxy or permission expansion was introduced.
Store/C/D and GitHub Actions remain unstarted. Delivery is local only.

## 2026-11-07 — Shared-Space spanning acceptance

The user disabled Displays have separate Spaces; the agent changed no global
setting. The existing bundle passed serial `--straddling` and `--multi-display`
acceptance on the 2x built-in/1x left external displays. The harness now reads
the effective AppKit configuration and checks a shared Space identity when
separate Spaces are off; per-screen Space membership remains required when on.
Both modes retain bounds checks. Straddling now also asserts SDK result geometry
and cleanup restoration. The prior harness's per-screen membership assertion
failed under shared Spaces; that failed attempt and its confirmed cleanup are
retained in the [archive](evidence/2026-11-07-phase-b-shared-spaces/README.md).

Only acceptance scripts changed: their Swift helpers were rebuilt and Python
syntax/native acceptance passed. Desktop/bridge/workspace suites were not rerun.
Complete visual parity and native operations on real non-UTF-8 files remain open;
no supporting new filesystem was supplied, installed or mounted. Phase B remains
open, and Store/C/D and GitHub Actions were not started.

## 2026-11-07 — Header/footer/Grid implementation checkpoint

The [checkpoint archive](evidence/2026-11-07-phase-b-footer-grid/README.md)
records centered embedded chevrons for extension headers, neutral footer label
colors with less duplicate horizontal padding, and Grid border colors that
retain card geometry. Existing pointer/navigation and input/action logic remain
unchanged. Reference-based pixel measurements convert ICC profiles to sRGB;
self-comparison passes and the old bundle's seven local differences are detected.

Desktop **158/158**, build/ad-hoc bundle, fmt, clippy (existing warnings), Python
syntax and ActionPanel static fixture pass. Independent read-only review found
no definite interaction issue. New native visual/interaction acceptance is
**pending**, because the current macOS console is locked
(`CGSSessionScreenIsLocked=Yes`): owned windows cannot be inspected through System
Events and Core Graphics captures remain at startup. Failed attempts are retained;
no final-bundle screenshot or complete parity is claimed. Unlock, then rerun
visual and full ActionPanel suites serially and inspect their output.

Phase B remains incomplete, including materials/font/visual combinations and
native real non-UTF-8 file operations. Shared-Space geometry retains its recorded
scope. No new filesystem or permission boundary was introduced; Store/C/D and
GitHub Actions remain unstarted. Delivery is local only.

## 2026-11-08 — Unlocked final-bundle native regression and Detail header

The [unlocked archive](evidence/2026-11-08-phase-b-unlocked/README.md) supersedes
the preceding locked-console pending result. Footer primary text is semibold
white with a 6pt child gap. Actual header-click acceptance exposed that Detail
had no back button and retained an unnecessary mode label/search field. Detail
now uses the existing back handler and Form-style 45pt no-search header; hidden
attached input focus preserves action shortcuts.

Desktop **158/158**, build/ad-hoc bundle, fmt, clippy (existing warnings), Python
syntax and diff checks pass. The final bundle passes serial visual, navigation,
full ActionPanel, physical system Pinyin and component/loading/callback suites.
Navigation checks Detail Cmd-K/Escape, header click/onPop, a second push and
Cmd-B/useNavigation.pop. Main/action/Form Pinyin composition, commit, cancel,
backspace and dispatch guards pass. Nine visual states and seven inspected
reference pairs pass unchanged sampled List/Grid tolerances. The archive retains
initial failures and fixes for panel readiness, label brightness and Detail back.

Full visual parity remains open, including materials, exact fonts, spacing/
keycaps and Metadata/MenuBarExtra combinations. Shared-Space geometry and
native non-UTF-8 filesystem restrictions retain their preceding scoped evidence;
neither was rerun in this increment. No dependency, filesystem or permission
boundary changed. Bridge/workspace suites were not rerun for the desktop-only
change. Phase B remains incomplete; Store/C/D and Actions were not started.
Delivery is local only.

## 2026-11-08 — Native material, Metadata divider and MenuBarExtra combinations

The [material archive](evidence/2026-11-08-phase-b-material/README.md) records
native blurred window backing with translucent extension surfaces, tighter
keycap spacing/padding/radii while preserving the measured 18pt height, and a
Metadata divider extending beneath its independently scrolling body. The main
launcher retains its opaque surface; local SDK features require no account.

MenuBarExtra native acceptance now includes sections, images, disabled root and
submenu items, actual Cmd-Shift-J activation, nested callbacks and both primary
and Option-alternate tooltip OCR. The observer reads actual recursive NSMenuItem
properties; enabled callbacks and disabled click guards use extension state.
The final bundle passes the complete menu suite, but earlier tooltip tracking/
capture failures remain archived; this does not establish deterministic tracking.

Visual-comparison and menu captures use ScreenCaptureKit's owned-window allowlist
and an owned opaque backdrop. Full-desktop diagnostics were removed from this
menu harness. Capture resolution follows the actual display backing scale;
logical SCDisplay widths otherwise change text rasterization on Retina. Filtered
captures flatten behind-window NSVisualEffectView and cannot prove live blur
response or whole-window parity. A separate external-display live probe passes
dark/light/dark medians **28.80 → 59.22 → 28.80**. It is cropped before capture,
retained only as a median, and rejects foreign-window overlap. Its pre/post
checks cannot rule out transient interference; the rejected built-in-display
sample remains unaccepted. This proves background response, not blur-kernel
equivalence. Desktop **158/158**, build/bundle, fmt and clippy (existing warnings)
pass. The final bundle also passes visual, ActionPanel, physical Pinyin,
loading/components, Metadata, DatePicker and navigation acceptance. Navigation's
second push failed once before two unchanged passes; no root cause is claimed.
See the archive for metrics and all relevant failed attempts.

Full visual parity and real non-UTF-8 native filesystem operations remain open.
Prior shared-Space spanning and cross-Space evidence retains its recorded scope;
neither a new filesystem nor broader permissions were introduced. Phase B is
incomplete. Store/C/D and Actions remain unstarted; delivery is local only.


## 2026-11-08 — Measured component alignment, scroll edges and mounted USB

The latest [measured-alignment/USB evidence](evidence/2026-11-08-phase-b-metadata-usb/README.md)
records Markdown heading/divider, DatePicker radius and ActionPanel row/keycap
alignment, plus native empty-section and separator-placement fixes. A new
scroll-edge assertion first fails, then passes after moving top padding into the
scroll viewport; root/submenu/last-row measurements remain unchanged. Desktop
**159/159**, build/ad-hoc bundle, fmt and clippy (existing warnings) pass.
Ten serial native batches pass on the pre-scroll-edge bundle; the final bundle
then passes the focused panel comparison, full ActionPanel and real system
Pinyin suites. This is a debug development bundle, not distribution signing.
The synthetic wheel helper now lives 100ms after asynchronous HID posting;
48/48 first-event trials passed before the final padding-only change, and the
full ActionPanel wheel check passes afterward. This is a tested mitigation,
not an established macOS root cause or physical-trackpad guarantee.

The mounted `/Volumes/test` is Journaled HFS+: valid-name operations pass, but
invalid filename bytes become ASCII percent sequences in actual directory
entries. It cannot validate real non-UTF-8 native operations; no disk or
permission change was made. The connected REA server is Linux/arm64 and cannot
access the Mac target or perform native macOS observation; no REA rendering
conclusion is claimed. Full material/font/spacing/footer and all-combination
visual parity remain open. Prior cross-Space/shared-Space geometry acceptance
retains its recorded scope. Phase B is incomplete; Store/C/D and Actions remain
unstarted, with local-only delivery.

The native menu fixture verifies recursively empty untitled sections are absent,
separators precede headings, no extra separator follows each section, and
callbacks still run. Metadata heading/divider, selected keycap contrast and
root/submenu/last-row bounds have fixed measured assertions. The new preceding-
row fragment assertion covers bright-pixel presence and y bounds in one retained
fixture, not row identity or arbitrary view sizes. The separate read-only review
found no definite new defect and records those limits. No dependency, account
requirement or extension permission boundary changed. Bridge/workspace tests
were not repeated for this desktop-only increment. All failed attempts, wheel
investigation results, bundle hashes and owned captures are archived.


## 2026-11-08 — Phase B deferral and Extension Store S1

The user explicitly requested deferring whatever remains in Phase B and starting
its successor. The [deferred-work ledger](phase-b-deferred-2026-11-08.md)
preserves incomplete visual parity, native menu combinations, arbitrary
cross-screen rectangles, real non-UTF-8 native file operations, synthetic-wheel
root-cause/physical-trackpad acceptance and OS-version coverage limits. This
supersedes the earlier strict phase-order gate; Phase B is not marked complete.

Phase B3 S1 adds a registry wrapper manifest and strict Ed25519 signed-index
verification to `xcast-core`. The wrapper requires the roadmap's seven fields,
uses UUID and exact SemVer types, and validates namespace/hash/size and
root-relative tarball paths. `verify_store_index` verifies exact raw bytes with
a caller-supplied trusted public key; JSON reformatting invalidates the signature.
No network, registry route, signing-key configuration, installer, discovery UI,
account requirement or extension sandbox change is included. Signature validity
does not establish index freshness, tarball integrity or extraction safety;
those remain later Store gates.

[Durable S1 evidence](evidence/2026-11-08-store-s1/README.md) records 32/32 core
tests (eight new Store tests), core build, workspace fmt and core all-target
Clippy with `-D warnings`, all passing with the locked dependency graph. Tests
include valid/tampered/wrong-key signatures, malformed inputs, a weak-key
forgery and an RFC 8032 independent vector. An initial fixture-transcription
failure is retained alongside the passing final run. The separate read-only
review found no definite blocker within S1 and did not independently rerun tests.
No full workspace/bridge or native GUI acceptance was repeated for this core-only
increment. S2 registry reads are next; SaaS production, release readiness and
GitHub Actions remain unstarted. Delivery is through local commits only.

## 2026-11-08 — Mac Extension Store interface first

The user prioritized the native Mac interface ahead of registry/backend work.
“Browse Extension Store” now opens a searchable, read-only browser of locally
registered packages, grouped by directory, with metadata, commands and location.
Online discovery and install/update are explicitly unavailable. Return cannot
execute an extension from this view, and Cmd-K does not open an action panel.
Browsing needs no account, starts no extension worker and changes no sandbox.
Local publisher metadata remains unverified plain text.

Manifest reads run in a background thread with a 256 KiB read bound and
nonblocking open/regular-file validation. Missing, corrupt and unsupported
manifests retain visible registrations. A stalled ordinary file on a network
mount can still delay the background load; no timeout is implemented.

[Evidence](evidence/2026-11-08-store-mac-ui/README.md) records desktop **162/162**,
fmt, all-target Clippy with existing warnings, build/ad-hoc bundle and serial
native acceptance. Empty/populated catalogs, keyboard/mouse selection, details,
command search, no matches, clear, read-only behavior and Escape/reopen pass;
an extension-execution marker remained absent. The separate review's blocking
manifest-read finding was fixed; final review found no definite blocker.

This is the local UI subset, not completion of S5's search/install acceptance.
Registry, publishing and install/update/remove remain pending. Phase B's
unfinished work remains deferred; Phase C/D and Actions have not started.
Full workspace/bridge tests and production signing were not repeated. Delivery
is through local commits only.

## 2026-11-09 — Mac Store local extension actions

The native Store now supports **Add Local Extension…**, **Show Extension Folder**
and **Refresh Local Extensions** through its existing action panel and footer.
Global actions remain available with no matching results. Refresh keeps the
query, and Finder reveals and selects the package directory without launching
app bundles. Local addition uses a
native directory picker and trust confirmation, then reuses atomic registration
on a background thread. Invalid packages leave existing registrations intact.
Commands become available in root search without immediate execution. Local
features require no account.

The confirmation describes the actual boundary: local packages are unverified;
restricted workers can still request host-mediated actions/data, file read
isolation depends on Node permissions, and background/menu commands may run
after restart. This UI adds no sandbox or publisher verification guarantee.
Approved registration can finish after navigation; completion refreshes the
current Store/root search without reopening the Store. A repeated Add waits
while registration is pending. Refresh during registration preserves its result.
An explicitly selected package can stall its background manifest read; no
registration timeout is implemented.

Long plain/link metadata values now stay on one line and expose their full text
in a hover tooltip, preventing folder paths from overlapping neighboring rows.

[Evidence](evidence/2026-11-09-store-local-management/README.md) records desktop
**162/162**, formatting, desktop all-target Clippy with existing warnings,
build/ad-hoc signature verification and native acceptance scope.

This completes another local UI increment, not the online Store. Registry,
publishing, online search/install, update/remove and full S5 acceptance remain
pending. Phase B's unfinished work stays deferred; production SaaS/release
readiness and GitHub Actions have not started. Full workspace/bridge tests,
production signing and OS-version coverage were not repeated. Delivery is local
only.

## 2026-11-09 — Signed Store native UI acceptance

The Store supports signed online catalog/search/install/update/remove and offline
installed management without an account. Registry publishing and workspace/bridge
validation are recorded in the [online delivery](evidence/2026-11-09-store-online/README.md).
Both serial native Store scenarios now pass on the same final ad-hoc bundle on
macOS 27.2 arm64; [native evidence](evidence/2026-11-09-store-native-acceptance/README.md)
includes owned-window screenshots, OCR, results, logs and the accepted binary hash.

Native execution exposed duplicate managed/local rows: canonical registration
paths differed from receipt aliases, leaving the local row mislabeled and
selected without Update. Receipt reconciliation now keeps one actionable Store
row, retains package-title/command search online and offline, and counts only
remaining local packages. A symlink regression covers both catalog states.

Acceptance covers signed online search, install cancellation/approval, update
confirmation/approval, installed command search, offline management, removal
cancellation/approval and saved-data preservation. Local acceptance covers empty
and populated catalogs, keyboard/mouse navigation, details/search, Finder reveal
without app-bundle execution, picker/trust cancellation, approved addition,
repeated Add while pending, Refresh during registration, location tooltip,
query-preserving refresh, invalid addition, source-preserving unregistration and
root command discovery. Extension execution markers remained absent.

Desktop **172/172**, desktop all-target Clippy with existing warnings, formatting,
Python compilation, build and ad-hoc signature verification passed. Untouched
workspace/bridge/registry suites were not repeated for this UI follow-up.
Signatures authenticate registry metadata, not extension safety; restricted
workers can request host-mediated actions/data and file read isolation depends
on Node permissions. Local use remains account-free.

The Store native UI gate is complete within these scenarios. Production Developer
ID signing/notarization is deferred for the selected local-use scope, as are
Gatekeeper, hardened-runtime execution, clean-Mac/cross-version coverage and
unrelated compatibility gaps. Delivery remains local only; no push, Actions run
or live registry deployment was performed.


## 2026-11-09 — Local Mac, Docker and team sharing

The selected delivery scope is local Mac use with a Docker API and both sharing
paths: signed extension registry distribution and explicit team Quicklink/Snippet
snapshots. [Self-hosting instructions](self-hosting.md) cover setup, client
configuration, permissions and backup. Local launcher features remain usable
without an account. Paid Apple Developer membership, App Store release,
Developer ID signing and notarization are deferred for this scope.

Compose now builds the API, runs it as UID 10001 after PostgreSQL becomes
healthy, mounts the persistent registry seed as a file secret and binds both
ports to loopback by default. Migrations and registry packages, accounts and
shared snapshots live in PostgreSQL. The signing seed remains outside the image.
Remote access requires an operator-provided HTTPS reverse proxy.

The native **Shared Items** command selects a team and supports title/target
search, explicit publication, refresh, import and removal. Imports create fresh
local IDs and preserve existing entries; snippets receive no expansion keyword.
Publishing sends only the selected item's snapshot. The CLI supports the same
operations. The API accepts only Quicklinks/Snippets, validates size and URL
schemes, requires team membership, limits each team to 500 snapshots, and permits
removal only by the publisher or team owner/admin. New imports are tracked;
explicit **Sync tracked imports** cleans up unchanged imports after remote
removal or membership revocation. Older independent and locally edited copies
remain. The server operator can read shared content; this is not end-to-end
encryption.

Native screenshot review exposed an unfiltered host-rendered list despite text
in its search bar. Host SaaS lists now filter from their original snapshot,
reset selection and preserve the matching row's actions. A regression verifies
URL filtering, empty results and restoration. Native acceptance asserts the
imported URL as well as its title so duplicate titles cannot mask a wrong import.

Validation and owned-window evidence are recorded in
[local sharing acceptance](evidence/2026-11-09-local-sharing/README.md). Core
**35/35**, desktop **175/175**, server **4/4**, and bridge **250/250** tests pass.
Workspace all-target Clippy passes with existing warnings; the development app
builds and its ad-hoc signature verifies. The earlier Store native acceptance
remains recorded in its own evidence directory; its scenarios were not repeated
for this sharing change. Unrelated Phase B compatibility gaps remain deferred.
Delivery is local only; no remote deployment, push or GitHub Actions run.

## 2026-11-09 — Shared import revocation

New Quicklink/Snippet imports retain local provenance for the server, verified
account, team, source item and imported snapshot. **Sync tracked imports** (or
`xcast-desktop sharing sync`) checks memberships and catalogs, then removes
unchanged copies whose source share or team access has disappeared. It is
available from team selection even when no teams remain. Edited content,
Quicklink metadata and snippet keywords preserve the copy and detach its
tracking. Older independent imports remain untouched. Deletions create private
sync tombstones; provenance itself stays on the importing device.

Each request sequence pins its server and credentials. Network, authentication,
HTTP and malformed-response failures abort before local cleanup; a successful
membership listing is required to establish lost membership. Sharing API
responses send `Cache-Control: no-store`. UUID spelling differences do not imply
lost membership.

[Revocation acceptance](evidence/2026-11-09-sharing-revocation/README.md) records
core **37/37**, desktop **176/176**, server **4/4**, Docker registry/sharing and
native publish/import/remove/sync checks. The development bundle builds and its
ad-hoc signature verifies; all-target Clippy passes with existing warnings.
The bridge is unchanged and its tests were not repeated. Cleanup is explicit:
offline, older independent, edited and exported copies cannot be forcibly
recalled. Apple distribution signing, remote deployment, push and Actions remain
outside the selected local-use scope.

## 2026-11-09 — Separator sections and persistent local Docker acceptance

Actual Raycast preserves explicit leading/trailing/adjacent separators in
separator-only MenuBarExtra sections. XCast matches; no production rendering
change was needed. The extended native suite asserts the exact menu topology
and passes callbacks, Cmd-Shift-J, disabled guards, template images and tooltips.
[Reference/native evidence](evidence/2026-11-09-domain-completion/README.md)
retains fixtures, observations, screenshots and OCR. This closes this named
combination only; full visual parity and other Phase B limits remain deferred.

The requested local Compose service is running on `127.0.0.1:8787`, with private
PostgreSQL, a persistent volume and stable signing seed. Both containers use
`restart: unless-stopped`. Authenticated sharing, two-desktop private sync,
desktop signed-catalog verification, both-container restart persistence and
backup restoration into a separate database passed. Owned fixture data was
removed; no permanent user account was created. Secrets/backups remain private
and ignored. The current ad-hoc desktop bundle passes signature verification;
no desktop or bridge implementation changed. Local use remains account-free.

The service is local-only. Hosted SaaS and Apple distribution are deferred.
Private sync still requires `XCAST_SYNC_TOKEN`; sharing/SaaS use Keychain with
an environment fallback. Extension workers remain untrusted, use Node
restrictions and request host-mediated actions; no OS sandbox guarantee is added.

## 2026-11-09 — Opt-in background private sync and Keychain authentication

Private sync now shares SaaS/sharing's Keychain-first credentials and falls back
to `XCAST_SYNC_TOKEN` only when no item exists. **Private Sync** adds a manual run
and persisted, default-off automatic checks while XCast is open. Each completion
or failure schedules the next check one minute later. Disabling sync or logging
out stops future automatic runs; in-flight work may finish.

Server/account-ID binding permits token rotation for the same account and
refuses another account without changing local data or cursors. Legacy token
bindings promote only with the original matching token. Cross-process locking,
consistent pending snapshots and atomic merge/conflict/cursor transactions
protect synchronization alongside native local edits.

[Delivery evidence](evidence/2026-11-09-private-sync/README.md) records **225
workspace tests**, Docker-backed Keychain/two-desktop/deletion/error checks and
actual native scheduler observations through CLI settings, network requests and
SQLite. The scheduler uses the production interval and covers disabling across
a full interval plus opted-in restart. The full native-control attempt stopped
at the locked-session preflight; visible controls and screenshots remain
unaccepted. The rebuilt development bundle and ad-hoc signature pass. The bridge
is unchanged and its suite was not repeated. Device/session management,
end-to-end encryption and production distribution remain open. Extension
permissions are unchanged: untrusted Node workers and host-mediated actions,
without an OS sandbox guarantee.


### 2026-11-09 — Local sync controls, E2EE and device sessions

The [current evidence](evidence/2026-11-09-sync-security/README.md) supersedes the
preceding locked-session result. Native Private Sync controls and screenshots
passed on the unlocked Mac: default-off launch without network, real 60-second
offline retry/recovery, a full disabled interval and enabled restart. A shared
SaaS action-dispatch fix now closes/resets the action panel after invocation.

Opt-in, one-way E2EE encrypts private synced contents and original IDs with
ChaCha20-Poly1305 and separate derived HMAC identities. Keychain stores the random
recovery key scoped to server/account. Atomic full-snapshot migration refuses
stale/partial upgrades; encrypted tombstones retain recoverable IDs. Missing or
wrong keys retain local edits/cursors, verified import rebases revisions, identical
rebased records avoid duplicate conflicts, and pinned clients refuse downgrade.
Native encryption settings offer enable confirmation and masked recovery import.
The server enforces strict encrypted envelopes after upgrade.

Device Sessions lists named logins, current/creation/last-use/90-day expiry and
revocation state. CLI/native controls rename the current login, revoke one or all
others, refresh and log out. Authentication rejects expired/revoked tokens;
account-scoped revocation cannot affect another account. Logout disables automatic
sync, attempts remote revoke and clears local Keychain auth even offline.

E2EE does not cover local SQLite, sharing or AI. The server sees account,
collection, ciphertext size, timing and deletion flags. Old backups/WAL may retain
plaintext. Losing all recovery copies is irreversible, including after password
reset; key rotation/disable are absent. Sessions are logins, not attested devices;
revocation cannot erase downloaded content/keys or cancel authorized in-flight
requests. Extension permission boundaries remain unchanged: untrusted workers
and host-mediated access, not an OS sandbox guarantee. Local use needs no account.


### 2026-11-11 — Store safety and OCI distribution policy

Store operators can disable a version or suspend a publisher/package across all
current and future versions, with mandatory reasons, revision conflict checks,
independent restoration and audit. This is separate from withdrawal. The signed
safety feed binds desktop receipts to the store origin/key and retains monotonic
revision/time checks. Store launch/update/rollback/recovery and active worker/
container monitoring enforce restrictions; stopped containers retain volumes and
are not restarted automatically on restoration. A denied rollback checks the
retained version before stopping the current container. Terminal worker failures
clear the interactive view and controls while displaying the reason.
Valid offline snapshots last up
to 24 hours; manual local tools remain usable without an account.

Compose routes both public API/OCI ports through the server gateway and exposes
no raw registry port. Publisher-scoped authenticated push/review and approved-only
anonymous manifest/config/layer reads prevent known-digest download bypasses.
Different versions of one package require different image digests. Existing raw
`/xcast/...` repositories need publisher-namespace migration; legacy Store installs
need signed receipts, and arbitrary external legacy runtime provenance may require
reinstallation from the catalog.

See [safety evidence](evidence/2026-11-11-ecosystem-safety/README.md) for real Docker,
browser and native acceptance. Refresh is periodic (60 seconds; GUI checks every
five seconds), not immediate. Downloaded copies, old clients and host users running
images manually cannot be revoked. In-flight external requests cannot be recalled.
The existing Docker/Node permission boundary remains; this is not an OS sandbox
or security certification. Public TLS hosting, notarization and human/hardware
accessibility acceptance remain separate.


### 2026-11-11 — Native navigation publication timing

AX publication now waits for GPUI input observers to synchronize form values and
filtered lists. Visible windows publish semantics with rendered geometry; periodic
semantic publication remains available for hidden/minimized windows. This fixes
reproduced cases where an immediate Save was rejected against a stale scene, or
a newly exposed Back button had no rendered bounds. Scene validation is unchanged:
old index-based actions still expire when content/filter/selection changes.

The old standalone Release fails the native timing regression; the corrected
Release passed 100 rapid mixed mouse/AX navigation rounds, hidden edit/save plus
10 visible rounds, the native publication contract, and the original full
interface fixture. Desktop build, 257 tests and standalone packaging passed.
See [timing evidence](evidence/2026-11-11-navigation-timing/README.md). The original
wrong-hub incident lacks a complete event trace, so these reproduced races are
not asserted to be its unique cause. Physical keyboard, IME, human VoiceOver and
notarization remain separate. Local use and extension permission boundaries are
unchanged.


### 2026-11-12 — Local operations, independent SDK and configurable AI

Local Docker rehearsal now supports repeatable publisher/reviewer/user workflows,
including report, withdrawal, restoration and managed safety disable/restore.
Verdaccio hosts `@xcast/sdk@0.1.0`; clean external installation, main-entry type
checking, React hooks and offline container rendering are verified. Scaffolded
extensions can pin the SDK and lockfile. Utils runtime exports remain untyped;
this is not complete Raycast API parity or public npm publication.

Account-free AI Commands use a user-edited, private local configuration, supporting
OpenAI Chat Completions and Anthropic Messages streaming protocols. No endpoint
or model is preconfigured, and no automatic provider checks occur. Both protocol
fixtures run only on loopback; real service acceptance is deliberately left to the
user. Commands support explicit input previews, follow-ups, retry, cancellation,
encrypted history and selected text attachments. Tools are opt-in, bounded, and
limited to calculation and shared-document search. No arbitrary shell/network/file
write tools are exposed. Citation markers are model-generated and not factual
verification; retrieval uses lexical chunks, not embeddings. Network cancellation
may leave the background HTTP read alive until its timeout.

See [local setup](local-ecosystem.md), [AI configuration](local-ai.md) and
[validation evidence](evidence/2026-11-12-local-ecosystem-ai/README.md).
Existing extension process permissions are unchanged and are not an OS sandbox.

### 2026-11-12 — Application icons before first launch

Application icons now read `CFBundleIconFile` resources directly, accepting both
names with and without an extension. NSWorkspace remains the fallback for asset
catalogs and other file types. Disk cache keys include bundle/plist/icon resource
metadata and bypass the former path-only cache; exact generic application fallback
icons are not persisted. Search rows publish each resolved icon immediately.

The existing 60-second application scan also invalidates changed in-memory icons
and retries failed lookups. Cold-cache native acceptance verified Sublime Text and
IntelliJ IDEA, plus a never-launched fixture whose icon changes without restarting
XCast. The original user incident for those two real applications could not be
replayed against their already populated macOS caches. The stale-placeholder bug
was reproduced with an isolated fixture before the fix. All 276 desktop tests,
standalone Release packaging and strict deep signature verification passed.
See [application icon evidence](evidence/2026-11-12-application-icons/README.md).

XCast's own macOS bundle now also declares and embeds its original application
icon in every packaging mode. Previously the bundle had neither an icon resource
nor `CFBundleIconFile`, so fixing lookup caches alone could not provide its icon.
The packaged ICNS contains all ten standard 1x/2x representations. See
[XCast icon evidence](evidence/2026-11-12-xcast-app-icon/README.md).

### 2026-11-12 — Native Dock/Finder window lifecycle

Native application, Edit and Window menus now expose Close, Minimize, Hide, Show
Main Window and Quit. Closing hides the launcher and retains its view; Dock/Finder
reopen restores the existing window, draft and focus, including after minimizing.
Cmd-W/M/H/Q are reserved ahead of extension actions. Saved language changes refresh
the native menus in English, Simplified Chinese, Traditional Chinese and Japanese.
Quit requests extension closure and stops native helpers.

Local acceptance covers 60 search/form recovery cycles, repeated Finder opens,
menu/Dock Quit and actual Dock/Finder icon captures. Desktop tests passed 277/277.
See [Dock/Finder evidence](evidence/2026-11-12-dock-finder/README.md) for scope and
screenshots. Hardware keyboard/IME, human VoiceOver, clean-Mac and notarization
acceptance remain deferred; this does not establish full Raycast parity.


### 2026-11-13 — Windows/Linux local AI conversations

The separate `xcast-launcher` now exposes account-free AI Commands and an
`ai-provider init|models|ask` CLI on Windows/Linux. The macOS client retains its
existing templates and native adapter while sharing the OpenAI Chat Completions
and Anthropic Messages protocol, bounded tools, granted text attachments,
history and encryption implementation. The old macOS Keychain names and
encryption domains/AAD are unchanged; a known-answer fixture covers the old
history envelope. Linux protects its history key with a mode-0600 file and
Windows uses current-user DPAPI.

Opening the command or configuration makes no request. Sending and Check Models
are explicit network actions. Provider/model/protocol drift requires a new
conversation; private mode keeps new conversations in memory. Output is plain
text, and tools remain limited to opt-in calculation and search within explicitly
shared attachments. Acceptance uses owned loopback stubs only. See
[configuration](local-ai.md) and [cross-platform AI evidence](evidence/2026-11-13-cross-platform-ai/README.md).
Real provider behavior, native Windows picker/window behavior, Wayland, physical
IME and assistive technology remain outside that acceptance.


### 2026-11-14 — Quicklink snippet references and field encoding

Both Quicklink clients now prepare named leaf snippets before prompting, retain
that snapshot across edits, and include child arguments in the shared three-input
limit. Supported snippet context tokens also work in targets. Child content
renders with plain snippet semantics before reference modifiers and one automatic
URL-component encoding; reference `raw` bypasses that final encoding. Root
arguments/context are encoded individually. Explicit `percent-encode` remains an
additional transform, and inserted data stays literal. This is the chosen XCast
layering policy pending native Raycast comparison.

Portable template validation uses inert markers without resolving names, reading
a clock/clipboard, or generating UUIDs; execution validates references and the
final HTTP(S) URL. macOS retains its broader OS-open target behavior and existing
privacy-aware clipboard reads; portable clipboard placeholders fail explicitly.
Account-free local use and extension permission boundaries are unchanged. AI
Command reference quoting remains open. See the
[field-reference evidence](evidence/2026-11-14-r3-field-references/README.md) for
checks and platform gates.


### 2026-12-02 — R1 cross-platform Action Panel, lifecycle/tray/autostart and core performance budgets

The portable `xcast-launcher` entry now implements a searchable `Ctrl+K` / `Cmd+K`
Action Panel overlay (`actions.rs`) in Root Search and Emoji Picker modes alongside
an `Actions` button and four-language UI strings (`messages.json`). Per-profile
lifecycle preferences (`lifecycle.json`) support close-to-background (default on:
`cx.hide()` on macOS, `window.minimize_window()` on Windows/Linux) and login
autostart (`~/.config/autostart/cc.corrin.xcast.desktop` on Linux,
`~/Library/LaunchAgents/cc.corrin.xcast.launcher.plist` on macOS, and bounded
PowerShell `Startup\XCast.lnk` on Windows), plus `xcast-launcher lifecycle status |
background-close on|off | autostart on|off`. Optional system tray backends
(`tray.rs`) expose `org.kde.StatusNotifierItem` over session D-Bus with a 2-second
bounded fallback on Linux and `Shell_NotifyIconW` with a `Show XCast` / `Quit
XCast` menu on Windows, while macOS keeps the existing `xcast-desktop` lifecycle
path.

`xcast-core` adds a deterministic 10,000-entry release benchmark (`examples/perf_budget.rs`)
passing at 33.063 ms indexing P95 (budget 100.0 ms) and 27.055 ms search P95
(budget 45.0 ms) on macOS arm64 (Apple M2 Max). `scripts/acceptance/performance-ax.swift`
and `scripts/acceptance/local-performance.py` add warm-activation timing, RSS/CPU
sampling, and `--check-budget` enforcement (compile-checked; live GUI AX run not
executed in this session). Clean-machine acceptance, human screen-reader verification, native Windows execution,
live Linux tray/autostart GUI checks, and live macOS AX budget runs remain open; see
[R1 foundations evidence](evidence/2026-12-02-r1-foundations/README.md).

### 2026-12-02 — R2 macOS app/file actions, system commands, Keep Awake and Run Command

Added macOS built-ins and launcher actions in `xcast-desktop` while preserving
account-free local operation and leaving `Cargo.lock` unchanged:

- Running application actions ([`app_actions.rs`](../crates/xcast-desktop/src/app_actions.rs)):
  added native-confirmed **Force Quit Application**, **Hide Other Applications**,
  **Copy Path**, and **Copy Bundle ID** (`plutil` XML/binary `Info.plist` read).
- File actions, metadata, recent files and folder browsing
  ([`file_actions.rs`](../crates/xcast-desktop/src/file_actions.rs),
  [`file_search.rs`](../crates/xcast-desktop/src/file_search.rs)): added 7-day
  Spotlight recent files on empty File Search, directory browsing with parent/Spotlight
  navigation, relevance/name/modified sorting, metadata **Show File Info** detail view,
  **Copy Path**, **Copy Name**, **Open in Terminal**, collision-safe **Duplicate**,
  UTF-8 **Ask AI About File**, and confirmed **Move to Trash**.
- System commands ([`system_commands.rs`](../crates/xcast-desktop/src/system_commands.rs)):
  added 18 macOS commands for display/system sleep, screen lock/saver, Finder hidden
  files, Light/Dark appearance, mute/volume steps, and confirmed **Log Out**,
  **Restart**, **Shut Down**, and **Empty Trash**.
- Timed Keep Awake ([`keep_awake.rs`](../crates/xcast-desktop/src/keep_awake.rs),
  [`window_lifecycle.rs`](../crates/xcast-desktop/src/window_lifecycle.rs)): added
  **Keep Awake** preset/custom duration parser and **Toggle Keep Awake** backed by an
  owned `/usr/bin/caffeinate -di [-t <secs>]` child process reaped on expiration, Drop,
  and quit.
- General Run Command ([`run_command.rs`](../crates/xcast-desktop/src/run_command.rs)):
  opens existing local `~`/absolute paths and HTTP(S) URLs directly, and runs `/bin/sh -c`
  commands only after native confirmation with 15 s timeout and 256 KiB per-stream capture.
- Added 157 `[zh-CN, zh-TW, ja]` entries to `messages.json` (1,030 total keys). Verified
  all unit suites (`xcast-desktop` 356 passed including 32 targeted R2/i18n/lifecycle
  tests, `xcast-launcher` 102 passed, `xcast-core` 271 passed). Live macOS GUI AX
  acceptance, Windows/Linux preview R2 ports, Calendar, Contacts, Screenshots OCR/gallery,
  Camera, Hyper Key, Auto Quit and dedicated Translator UI remain open; see
  [R2 evidence](evidence/2026-12-02-r2-native-utilities/README.md).

### 2026-12-02 — R3 clipboard enhancements, tag UI, {calc} placeholders, custom themes and local backup/restore

Added R3 local capabilities across `xcast-core`, `xcast-desktop`, and shared
`xcast-launcher` theme loading without an account and without changing `Cargo.lock`:

- Clipboard history ([`clipboard.rs`](../crates/xcast-core/src/clipboard.rs),
  [`desktop clipboard.rs`](../crates/xcast-desktop/src/clipboard.rs)): added type filters
  (`All`, `Text`, `Images`, `Links`, `Files`, `Pinned`), custom title/text editing,
  plain-text copy/paste, FIFO paste queue (`[Q#]` badges and next/clear controls),
  searchable `⌘K` Action Panel, detail preview pane, validated AI handoff, and
  confirmed **Delete unpinned** retention of pinned entries; clipboard OCR/QR and
  arbitrary non-text pasteboard representations remain open.
- Tags and `{calc}`/`{calculator}` placeholders ([`content.rs`](../crates/xcast-core/src/content.rs),
  [`arguments.rs`](../crates/xcast-core/src/arguments.rs)):
  added `parse_tags_csv`, `Store::all_content_tags`, `Store::set_content_tags`,
  Snippet `Tags` input, Root Search `Edit Tags…`, non-mutating visual `#tag` badges,
  2-level **Filter by Tag** (`xcast:browse-tags`), and inline/quoted `{calc}`/`{calculator}`
  evaluation with modifiers in snippets and AI templates; rich snippet editing,
  Quicklink library presets, and active-tab autofill remain open.
- Custom themes ([`theme.rs`](../crates/xcast-desktop/src/theme.rs)): added `CustomTheme`
  with zero-dependency CSS hex/`rgb`/`rgba` parsing, WCAG `>= 3.0` text contrast
  checks, four presets (`Midnight Indigo`, `Nord Frost`, `Warm Paper`, `Solarized Dark`),
  64 KiB JSON import/export, live editor (`xcast:themes`), and `custom-theme.json`
  loading in both desktop binaries.
- Selective local backup and restore ([`backup.rs`](../crates/xcast-core/src/backup.rs)):
  added strict v1 `BackupDocument` (`snippets`, `quicklinks`, `notes`,
  `launcher_preferences`, `favorites`), atomic `0o600` export, 16 MiB validated import,
  pre-restore count review UI, and transactional restore deferring snippet keyword
  collisions; secrets, tokens, clipboard history, and AI history are never included.
- Appended 130 `[zh-CN, zh-TW, ja]` entries to `messages.json` (1,160 total keys). Verified
  all unit suites (`xcast-core` 276 passed, `xcast-desktop` 358 passed, `xcast-launcher`
  103 passed); see [R3 evidence](evidence/2026-12-02-r3-clipboard-tags-themes-backup/README.md).

### 2026-12-02 — R4 offline dates/calculator history & R5 macOS window workflows

Added local account-free R4/R5 features across `xcast-core`, `xcast-launcher`, and
`xcast-desktop` without changing `Cargo.lock`:

- Offline date, workday, and timezone calculator
  ([`calculator_dates.rs`](../crates/xcast-core/src/calculator_dates.rs)): integrated
  into shared `search::calculator_entry` before dimensional/unit parsing to support
  relative dates/times/workdays (`in N workdays`), weekday offsets (`next`/`last`),
  date/workday differences, calendar queries (`week number`, `day of year`, `days in`),
  DST-aware timezone conversions (IANA names, abbreviations, 70+ cities), and Unix
  epoch timestamps; weekday-only workday math excludes regional public holidays.
- Preview Launcher Calculator History
  ([`xcast-launcher/src/main.rs`](../crates/xcast-launcher/src/main.rs),
  [`xcast-launcher/src/actions.rs`](../crates/xcast-launcher/src/actions.rs)):
  added `xcast:calculator-history` (`Calculator History`) with automatic recording on
  copied calculations, live search filtering, `Ctrl+D` item removal, `Ctrl+Shift+D`
  clear, searchable `Ctrl+K` Action Panel, and `Esc` root state restoration; currency
  rate fetching remains macOS-only in `xcast-desktop`.
- Native macOS window workflows
  ([`window_management.swift`](../crates/xcast-desktop/src/window_management.swift),
  [`window_workflows.rs`](../crates/xcast-desktop/src/window_workflows.rs),
  [`xcast-desktop/src/main.rs`](../crates/xcast-desktop/src/main.rs)):
  added visible display work-area `"frame"` reporting and `"focus"` (`AXRaiseAction` +
  `NSRunningApplication.activate`) guarded by `AXIsProcessTrusted()` and XCast/helper
  PID exclusions; wired all 21 positioning commands (`WindowPreset::ALL`), per-window
  bounded undo/restore (`xcast:win-restore`), configurable outer/inner gaps (`0..=64` px
  in `window-gaps.json`), live searchable Window Switcher (`xcast:window-switcher`) with
  background-window tiling actions, and multi-app Window Layouts (`xcast:window-layouts`
  in `window-layouts.json`, capped at 50) with normalized per-display bounds and
  disconnected-monitor modulo fallback.
- Appended 122 `[zh-CN, zh-TW, ja]` entries to `messages.json` (1,282 unique keys total).
  Verified all test suites (`xcast-core` 280 passed, `xcast-launcher` 104 passed,
  `xcast-desktop` 365 passed), `clippy`, `cargo check`, and JSON validation; live GUI AX
  window positioning sessions and Windows/Linux `xcast-launcher` window management remain
  open; see [R4/R5 evidence](evidence/2026-12-02-r4-r5-dates-windows/README.md).

### 2026-12-02 — R5 rich pinnable Notes & sleep-aware Focus sessions

Added local account-free R5 Notes (`CORE-10`) and Focus (`CORE-11`, `CORE-41`) without
modifying `Cargo.toml` or `Cargo.lock`:

- Core Rich Notes & Floating Notes Window
  ([`notes.rs`](../crates/xcast-core/src/notes.rs),
  [`notes_window.rs`](../crates/xcast-desktop/src/notes_window.rs)):
  added lossless `note_metadata` migration for existing `EntryKind::Note` entries, note
  pinning/sorting/manual reordering, fenced-code-aware checklist parsing/toggling,
  magic-byte + `5 MiB`/`50 MiB` + path-containment validated local image/GIF attachments
  (`note-assets/`), and an independent movable/resizable `"XCast Notes"` window with
  macOS `NSFloatingWindowLevel` pin-on-top, Split/Edit/Preview modes, clickable tasks,
  autosave, and Root Search live sync (`xcast:notes`, `xcast:new-note`).
- Sleep-Aware Focus Sessions & Enforcement
  ([`focus.rs`](../crates/xcast-core/src/focus.rs),
  [`focus_enforcer.rs`](../crates/xcast-desktop/src/focus_enforcer.rs),
  [`service-worker.js`](../browser/chrome/service-worker.js)):
  added 5 offline categories (`social`, `news`, `video`, `messaging`, `shopping`),
  `Block`/`Allow` modes with subdomain boundary checks and localhost/XCast/system-app
  exemptions, UTC wall-clock sleep-expiry sessions (`focus-session.json` + 100-entry
  `focus-history.json`), optional Focus-owned `caffeinate` Keep Awake with cleanup on
  pause/stop/expiry/`Drop`, non-destructive app hiding via `NSRunningApplication`, and
  optional paired Chromium tab blocking (`close_tab`); live GUI AX interaction, Safari
  tab blocking, and Windows/Linux ports remain open.
- Appended 90 `[zh-CN, zh-TW, ja]` entries to `messages.json` (1,372 unique keys total).
  Verified `browser/chrome` (6 passed), `xcast-core` (285 passed), `xcast-launcher`
  (104 passed), `xcast-desktop` (368 passed), `clippy`, `cargo check`, and JSON
  validation; see [R5 Notes & Focus evidence](evidence/2026-12-02-r5-notes-focus/README.md).

### 2026-12-02 — R6 AI conversation workspace, saved commands, profiles & floating chat

Added local account-free R6 AI Workspace capabilities (`AI-01`–`04`, `AI-11`, `AI-13`–`14`,
`AI-18`–`20`) without modifying `Cargo.toml` or `Cargo.lock`:

- Conversation Lifecycle, Compaction & Rewind
  ([`ai_history.rs`](../crates/xcast-core/src/ai_history.rs)):
  raised history limits (`MAX_CONVERSATIONS = 200`, `MAX_MESSAGES = 200`, `8 MiB` encrypted
  store with priority eviction preserving pinned chats), added 60-day recoverable Trash
  (`soft_delete`, `restore`, `purge_expired_trash`), pin/archive/rename, full-text search
  across message content, `edit_and_truncate` branch rewind, `compact_conversation`
  context summarization, `to_markdown` export, and read-only cross-chat snippet retrieval
  (`search_sources_for_query`, disabled in private mode and excluding trashed chats).
- Multi-Provider Profiles, Reasoning Effort & Transparent Auto Routing
  ([`ai.rs`](../crates/xcast-core/src/ai.rs)):
  added `ReasoningEffort` (`off`/`low`/`medium`/`high` mapped to OpenAI `reasoning_effort`
  and Anthropic `thinking` budgets with tolerant `reasoning_content`/`thinking_delta` SSE
  parsing), atomic `0o600` `ai-profiles.json` (`ProviderProfile`/`ProviderCatalog`) with
  loopback/HTTPS validation and Ollama/LM Studio/OpenAI/Anthropic starter presets,
  heuristic `route_model` (`Auto` fast/reasoning model selection with visible route rationale),
  `ModelCapabilities` context-window metadata, and read-only opt-in `search_conversations`
  tool inside `RunOptions`/`run_with_options`. Credentials never leave private `0o600`
  configs and never appear in conversation history or UI JSON.
- Saved AI Commands & Floating AI Chat Window
  ([`ai_commands.rs`](../crates/xcast-core/src/ai_commands.rs),
  [`ai_views.rs`](../crates/xcast-desktop/src/ai_views.rs),
  [`ai_chat_window.rs`](../crates/xcast-desktop/src/ai_chat_window.rs),
  [`main.rs`](../crates/xcast-desktop/src/main.rs)):
  added 6 built-in AI command presets + `0o600` custom command CRUD (`xcast:ai-library`),
  provider profile catalog & editor (`xcast:ai-profiles`), Quick AI handoff (`xcast:quick-ai`),
  and independent pinnable `"XCast AI Chat"` GPUI window (`xcast:ai-chat`) with sidebar
  search/filters, live streaming, follow-up queueing (`Enter` while streaming), turn edit &
  resend, compaction + token indicator, Markdown transcript copy, and completion HUD notifications.
- Appended 131 `[zh-CN, zh-TW, ja]` entries to `messages.json` (1,503 unique keys total).
  Verified `browser/chrome` (6 passed), `xcast-core` (294 passed: 285 unit + 9 integration),
  `xcast-launcher` (104 passed: 36 lib + 68 bin), `xcast-desktop` (371 passed), `clippy`,
  `cargo check`, and JSON validation; multimodal/MCP/agent/voice workflows (`R7`), live GUI
  provider sessions, and Windows/Linux `xcast-launcher` UI parity (`R8`) remain open. See
  [R6 AI Workspace evidence](evidence/2026-12-02-r6-ai-workspace/README.md).

### 2026-12-02 — R7 MCP execution, SSRF-safe web fetch, Agents, Projects, Memory, Skills & Automations

Added account-free R7 AI tools, agents, projects, controllable memory, read-only local skills,
and sleep-coalescing automations (`AI-05`, `AI-06`, `AI-07`, `AI-12`, `AI-15`, `AI-17`, `AI-22`,
`AI-23`) without modifying `Cargo.toml` or `Cargo.lock`:

- Hardened MCP Client & Explicit Per-Tool Approvals
  ([`mcp.rs`](../crates/xcast-core/src/mcp.rs),
  [`ai_history.rs`](../crates/xcast-core/src/ai_history.rs)):
  supports stdio (kill-on-drop `ChildReaper`, `FORBIDDEN_ENV_KEYS` guard, `512 KiB` RPC frame cap)
  and HTTP / Streamable HTTP / SSE (`Mcp-Session-Id` + SSE/JSON-RPC 2.0 `list_tools` and `call_tool`),
  combined user (`0o600` `mcp-servers.json`) + extension server loading, explicit per-`(server, tool)`
  approvals in `0o600` `mcp-approvals.json`, agent server-scope enforcement, `32,000`-byte result cap,
  and persistent `ToolCallRecord` logs (`<= 50` per conversation) rendered in Markdown exports and UI cards.
- SSRF-Guarded Web Fetch & Tool Loop ([`ai.rs`](../crates/xcast-core/src/ai.rs)):
  added HTTPS-only, DNS-rebind-pinned `fetch_url` (`Policy::none()` redirect refusal, private/loopback/
  link-local/CGNAT IP rejection, `256 KiB` download cap, `8,000`-byte stripped-text excerpt) and unified
  OpenAI/Anthropic `RunOptions` dispatch with live `tool_log` recording.
- Agents, Projects, Memory, Read-Only Skills & Sleep-Coalescing Automations
  ([`ai_workspace.rs`](../crates/xcast-core/src/ai_workspace.rs),
  [`ai_views.rs`](../crates/xcast-desktop/src/ai_views.rs),
  [`ai_chat_window.rs`](../crates/xcast-desktop/src/ai_chat_window.rs),
  [`main.rs`](../crates/xcast-desktop/src/main.rs)):
  added 3 built-in + custom `AiAgent` profiles (`xcast:ai-agents`), `AiProject` workspaces with up to
  8 validated UTF-8 attachments (`xcast:ai-projects`), controllable `MemoryStore` + personalization with
  Private-Mode suppression (`xcast:ai-memory`), symlink-safe `skills/*.md` (`<= 32 KiB`, word-boundary
  `@slug` mentions, `xcast:ai-skills`), `Once`/`Hourly`/DST-aware `Daily` automations coalescing missed
  sleep runs atomically (`xcast:ai-automations`), `xcast:mcp-servers` discovery/approval UI, and Workspace
  / `Web` / `MCP` controls in `"XCast AI Chat"`.
- Appended 148 `[zh-CN, zh-TW, ja]` entries to `messages.json` (1,651 unique keys total). Verified
  `git diff Cargo.lock Cargo.toml` (empty), `browser/chrome` (6 passed), `xcast-core` (304 passed:
  295 unit + 9 integration), `xcast-launcher` (104 passed: 36 lib + 68 bin), `xcast-desktop` (373
  passed), `clippy`, `cargo check`, and JSON placeholder parity; live GUI MCP OAuth/restart runs,
  extension-tool AI bridge (`R9`), dictation/browser-pairing/contacts/vision/CLI-subscription items
  (`AI-08`, `AI-09`, `AI-16`, `AI-21`, `AI-24`), and Windows/Linux `xcast-launcher` UI parity (`R8`)
  remain open. See [R7 evidence](evidence/2026-12-02-r7-mcp-agents-memory-automations/README.md).

### 2026-12-02 — R8 Cross-platform game discovery (`CORE-18`) & `xcast-launcher` parity

Added local, account-free R8 game-library discovery (`CORE-18`) across `xcast-core`,
`xcast-desktop`, and `xcast-launcher`, shared `WorkspaceContext`, and Windows/Linux launcher
UI/utility parity without modifying `Cargo.toml` or `Cargo.lock`:

- Cross-Platform Game Library Discovery ([`games.rs`](../crates/xcast-core/src/games.rs),
  [`xcast-desktop/src/main.rs`](../crates/xcast-desktop/src/main.rs),
  [`xcast-launcher/src/main.rs`](../crates/xcast-launcher/src/main.rs)):
  bounded readers discover installed games across `Steam` (`libraryfolders.vdf` +
  `appmanifest_*.acf`), `Epic` (`Manifests/*.item`), `HeroicLegendary`, `HeroicGog`, and
  `Lutris`; reports unmounted/unavailable libraries via `GameEntry.available == false` and
  `UnavailableLibrary`; enforces strict allow-listed URI validation (`validate_game_launch_uri`)
  before launching; and exposes `xcast:games` in both desktop clients.
- Shared AI Workspace Context & R6/R7 `xcast-launcher` Parity
  ([`ai_workspace.rs`](../crates/xcast-core/src/ai_workspace.rs),
  [`ai_views.rs`](../crates/xcast-desktop/src/ai_views.rs),
  [`xcast-launcher/src/ai.rs`](../crates/xcast-launcher/src/ai.rs)):
  moved `WorkspaceContext` / `compose_workspace_context` behind `#[cfg(feature = "ai")]` in
  `xcast-core`; upgraded `xcast-launcher` AI with `resolve_launcher_settings`, profile cycling +
  Ollama/LM Studio presets, `AiMode::Workspace` (Memory, Skills, MCP discovery & per-tool
  approvals, Automations), `ReasoningEffort`, `Auto` routing, `Agent` / `Project` selectors,
  `Web` toggle, Saved Commands (`expand_command_snippet`), `Compact`, `Export MD`, `Active` /
  `Pinned` / `Archived` / `Trash` tabs, inline `Tool Calls & Results`, and Private Mode isolation.
- Cross-Platform Utilities, Clipboard, File Search, Focus, Themes, Tags & Backup
  ([`platform_ops.rs`](../crates/xcast-launcher/src/platform_ops.rs),
  [`actions.rs`](../crates/xcast-launcher/src/actions.rs),
  [`xcast-launcher/src/main.rs`](../crates/xcast-launcher/src/main.rs)):
  wired `SubView` navigation (`CalculatorHistory` and R8 subviews), 10 Root Search commands
  (`xcast:games`, `xcast:clipboard-history`, `xcast:file-search`, `xcast:system-commands`,
  `xcast:run-command`, `xcast:themes`, `xcast:browse-tags`, `xcast:backup-export`,
  `xcast:backup-import`, `xcast:focus`), opt-in 500ms clipboard polling (`clipboard.capture_enabled`),
  100ms Focus session expiry polling, `#tag` editing/filtering, Note pin & `[done/total]`
  checklist badges, confirmed destructive system commands and bounded `/bin/sh -c` / `cmd.exe /C`
  shell execution (256 KiB cap + timeout kill), and selective v1 backup export/import.
- Appended 94 `[zh-CN, zh-TW, ja]` keys to `messages.json` (`1,745` keys total) with matching
  placeholders. Verified `git diff Cargo.lock Cargo.toml` (empty), `browser/chrome` (6 passed),
  `xcast-core` (308 passed: 299 unit + 9 integration), `xcast-launcher` (`--no-default-features`
  39 passed; GPUI 39 lib + 70 bin = 109 passed), `xcast-desktop` (373 passed), `clippy`, and
  `cargo check`; native Windows and Linux X11/Wayland GUI runtime acceptance, Wayland global
  hotkeys/raising, OS Focus blocking on Windows/Linux, and system text expansion remain open. See
  [R8 evidence](evidence/2026-12-02-r8-launcher-parity-games/README.md).

### 2026-12-05 — Phase 1: Native macOS Productivity, Color Picker, Browser Data & My Schedule Menu Bar

Added local, account-free macOS native utilities across `xcast-core` and `xcast-desktop` without
modifying `Cargo.toml` or `Cargo.lock`:

- **System Settings Panes & Expanded System Commands** ([`system_settings.rs`](../crates/xcast-desktop/src/system_settings.rs), [`system_commands.rs`](../crates/xcast-desktop/src/system_commands.rs)):
  added 28 curated macOS System Settings panes opened via validated `x-apple.systempreferences:` URLs
  and 13 validated non-destructive system commands (`xcast:sys-toggle-desktop-icons`,
  `xcast:sys-toggle-dock-autohide`, `xcast:sys-toggle-stage-manager`, `xcast:sys-open-trash`,
  `xcast:sys-brightness-up`, `xcast:sys-brightness-down`, `xcast:sys-night-shift`,
  `xcast:sys-low-power-mode`, `xcast:sys-confetti`, `xcast:capture-area`, `xcast:capture-window`,
  `xcast:capture-screen`, `xcast:ocr-screen`). No private frameworks or `sudo` are used.
- **Apple Shortcuts, Reminders & Apple Notes** ([`shortcuts.rs`](../crates/xcast-desktop/src/shortcuts.rs), [`native_apple.swift`](../crates/xcast-desktop/src/native_apple.swift), [`native_apple.rs`](../crates/xcast-desktop/src/native_apple.rs), [`p1_views.rs`](../crates/xcast-desktop/src/p1_views.rs)):
  added `xcast:shortcuts` (bounded `/usr/bin/shortcuts list` and `/usr/bin/shortcuts run` with private
  `0o600` temp file input and zero shell interpolation), `xcast:reminders` and `xcast:create-reminder`
  (EventKit `EKEntityType.reminder` listing, toggling, and creation), and `xcast:apple-notes`
  (bounded read-only AppleScript search + reveal by ID). Added required TCC usage descriptions to
  [`packaging/macos/Info.plist`](../packaging/macos/Info.plist).
- **Color Picker & Color Organizer** ([`colors.rs`](../crates/xcast-core/src/colors.rs), [`color_picker.rs`](../crates/xcast-desktop/src/color_picker.rs)):
  added `xcast:pick-color` (`NSColorSampler` on AppKit main runloop) and `xcast:organize-colors`
  (live swatch preview in rows and detail banner, multi-format copy for HEX/RGB/HSL/CSS/SwiftUI,
  pinning, renaming, literal parsing, and atomic local JSON persistence).
- **Browser Bookmarks & Open Tabs** ([`browser_data.rs`](../crates/xcast-desktop/src/browser_data.rs)):
  added `xcast:browser-bookmarks` (read-only Chromium JSON for Chrome/Arc/Brave/Edge/Vivaldi, Safari
  `Bookmarks.plist` via `plutil` with graceful Full Disk Access warning on `EPERM`, and Firefox
  isolated temp snapshot of `places.sqlite`) and `xcast:browser-tabs` (live tab listing & focus).
- **My Schedule Menu Bar** ([`main.rs`](../crates/xcast-desktop/src/main.rs), [`settings_window.rs`](../crates/xcast-desktop/src/settings_window.rs)):
  added opt-in `xcast:schedule-menubar` and Settings -> General toggle persisted in `0o600`
  `schedule-menubar.json`, refreshing upcoming Calendar events every 60 seconds in the background
  with countdown title, 1-click Join Meeting, Open My Schedule, Refresh, and Hide actions.

### 2026-12-05 — Phase 2: Compact Mode, Inline Root Search Arguments & Window Management Extras

Added account-free Root Search UX and Window Management enhancements across `xcast-core` and
`xcast-desktop` without modifying `Cargo.toml` or `Cargo.lock`:

- **Compact Mode** ([`window_lifecycle.rs`](../crates/xcast-desktop/src/window_lifecycle.rs), [`main.rs`](../crates/xcast-desktop/src/main.rs), [`settings_window.rs`](../crates/xcast-desktop/src/settings_window.rs)):
  added `compact_mode: bool` (`compactMode` in `window-settings.json`), `xcast:compact-mode`
  command, Settings -> General toggle, and top-edge-anchored dynamic `set_launcher_height(68.0 vs 520.0)`
  collapsing empty Root Search to a single bar until typing or pressing `↓`.
- **Inline Root Search Arguments** ([`main.rs`](../crates/xcast-desktop/src/main.rs)):
  added `InlineArgsSession` rendering up to 3 `Tab`/`Shift+Tab`-navigable compact `TextInput` pills
  inline in the Root Search header when selecting a Quicklink or Script Command with 1–3 arguments,
  allowing direct `Enter` execution without a secondary argument form.
- **Window Management Extras & Repeated Cycling** ([`window_layouts.rs`](../crates/xcast-core/src/window_layouts.rs), [`window_workflows.rs`](../crates/xcast-desktop/src/window_workflows.rs), [`main.rs`](../crates/xcast-desktop/src/main.rs)):
  added 18 new `WindowPreset` commands (Sixths, Maximize Width/Height, Make Wider/Narrower/Taller/Shorter,
  Move Left/Right/Up/Down, Next/Previous Desktop — 39 presets total) and `WindowCycleState` wired via
  `apply_preset_with_cycle` (`LeftHalf -> FirstTwoThirds -> FirstThird`, `RightHalf -> LastTwoThirds -> LastThird`,
  `Center -> ReasonableSize -> AlmostMaximize`, 3-second repeat window).

### 2026-12-05 — Phase 3: Clipboard History Power Features & File Search Engine Upgrades

Added account-free Clipboard History and File Search power features across `xcast-core` and
`xcast-desktop` without modifying `Cargo.toml` or `Cargo.lock`:

- **Clipboard History Disk Images, Background Vision OCR, Color Swatches & Transforms**
  ([`clipboard.rs`](../crates/xcast-core/src/clipboard.rs),
  [`clipboard_watcher.swift`](../crates/xcast-desktop/src/clipboard_watcher.swift),
  [`clipboard.rs`](../crates/xcast-desktop/src/clipboard.rs), [`main.rs`](../crates/xcast-desktop/src/main.rs)):
  raised local image capture cap to 12 MiB stored atomically (`0o600`, no symlinks) in
  `<data_dir>/clipboard-images/` with orphan image pruning on delete/clear/prune while keeping all 8
  pasteboard privacy exclusions; added background Vision OCR indexing (`ocr_text` SQLite column,
  searchable in Clipboard History, detail pane display, and `Copy Extracted Text`); rendered live
  14×14 color swatch badges via `xcast_core::colors::parse_color_literal`; and added `Paste as Plain Text`,
  `Edit / Rename Item…`, and 5 `Transform Text` actions (`Uppercase`, `Lowercase`, `Title Case`,
  `Trim`, `Pretty-Print JSON`).
- **File Search Scope, Spotlight Metadata Filters, Inline Folder Drill-Down, Multi-File Buffer & Safe Archives**
  ([`file_search.rs`](../crates/xcast-desktop/src/file_search.rs),
  [`file_actions.rs`](../crates/xcast-desktop/src/file_actions.rs),
  [`main.rs`](../crates/xcast-desktop/src/main.rs),
  [`settings_window.rs`](../crates/xcast-desktop/src/settings_window.rs)):
  added `SearchScope` (`ConfiguredRoots` vs `EntireMac`) toggled via `⌘⇧S` or Settings -> Advanced
  (preserving backward-compatible `file-search.json` array reads); safe Spotlight metadata filters
  (`kind:`, `ext:`, `modified:`, `content:`) with strict allowlisting; inline directory drill-down
  (`→`/`Tab` enter folder, `←`/`⌘↑` parent folder, clickable breadcrumb pill); multi-file buffer
  (`⌘⇧B` toggle, `[✓]` row markers, count pill); and off-UI-thread single/batch `Compress (.zip)`,
  zip-slip & symlink-checked `Extract (.zip)`, `Move to Folder…`, and `Copy to Folder…`.

### 2026-12-05 — Phase 4: Streaming Dictation, AI `@mention` Autocomplete, Community GitHub Extensions & Portable `.rayconfig`

Added account-free streaming dictation, unified AI `@mention` scoping, community GitHub extension
installation, and expanded portable `.rayconfig` support without modifying `Cargo.toml` or `Cargo.lock`:

- **Continuous Streaming Dictation** ([`native_apple.swift`](../crates/xcast-desktop/src/native_apple.swift),
  [`native_apple.rs`](../crates/xcast-desktop/src/native_apple.rs),
  [`p1_views.rs`](../crates/xcast-desktop/src/p1_views.rs),
  [`main.rs`](../crates/xcast-desktop/src/main.rs)):
  added `dictate-stream` (`AVAudioEngine` + `SFSpeechAudioBufferRecognitionRequest` emitting NDJSON
  `ready`/`partial`/`final` events with a hard 5-minute cap) and `Start Streaming Dictation` /
  `Stop & Insert` toggle in `xcast:dictate`, live partial transcript updates, style formatting and
  optional AI post-processing, local `0o600` history recording, and automatic paste into the captured
  target app.
- **Unified `@mention` Autocomplete & Tool Scoping in AI Chat and Quick AI**
  ([`ai_workspace.rs`](../crates/xcast-core/src/ai_workspace.rs),
  [`ai_chat_window.rs`](../crates/xcast-desktop/src/ai_chat_window.rs),
  [`main.rs`](../crates/xcast-desktop/src/main.rs)):
  added `parse_at_mentions` (excluding emails) and `active_at_mention_query` driving keyboard-navigable
  (`↑`/`↓`/`Tab`/`Enter`/`Esc`) `@` autocomplete popovers across enabled Skills (`@<skill>`), installed
  Extensions with AI tools (`@<ext>`), and approved MCP servers (`@<mcp>`), automatically scoping
  mentioned tools and skill instructions for that turn while preserving MCP approval gates and worker
  tool confirmation.
- **Community Extensions Installer (GitHub)** ([`extension_community.rs`](../crates/xcast-desktop/src/extension_community.rs),
  [`extension_store_ui.rs`](../crates/xcast-desktop/src/extension_store_ui.rs),
  [`main.rs`](../crates/xcast-desktop/src/main.rs)):
  added account-free `store:browse-community` (6h cached GitHub catalog) and `store:install-github`
  (strict HTTPS `github.com` URL validation rejecting HTTP, non-GitHub hosts, and `..` traversal),
  read-only `package.json` manifest preview (commands, AI tools, dependencies) with untrusted warning,
  and staged installation under `~/Library/Application Support/XCast/community-extensions/` with
  symlink/traversal rejection and `npm install --ignore-scripts --no-audit --no-fund`.
  **Permission boundary:** community extensions are untrusted third-party code; npm lifecycle scripts
  are never executed during install and runtime commands execute inside XCast's restricted Node.js
  worker process (not a full OS sandbox).
- **Expanded Portable `.rayconfig` Export/Import** ([`rayconfig.rs`](../crates/xcast-core/src/rayconfig.rs),
  [`main.rs`](../crates/xcast-desktop/src/main.rs),
  [`settings_window.rs`](../crates/xcast-desktop/src/settings_window.rs)):
  extended backward-compatible JSON `.rayconfig` bundles with optional `colors`, `window_gaps`,
  `window_layouts`, `compact_mode`, and `schedule_menubar` fields while preserving fail-closed
  rejection of encrypted/binary `.rayconfig` archives.










