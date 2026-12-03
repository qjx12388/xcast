# R8 Evidence: Cross-Platform Game Discovery (`CORE-18`) & `xcast-launcher` Parity

- **Date:** 2026-12-02
- **Scope:** Local, account-free implementation of [`R8`](../../roadmap.md#r8--cross-platform-parity-windows-linux-and-game-launcher) deliverables across `xcast-core`, `xcast-desktop`, and `xcast-launcher`, without modifying `Cargo.toml` or `Cargo.lock`.

## Delivered Scope

1. **Cross-Platform Game Library Discovery (`CORE-18` — `crates/xcast-core/src/games.rs`)**
   - Multi-launcher discovery for `Steam` (`libraryfolders.vdf` + `appmanifest_*.acf`), `Epic` (`Manifests/*.item`), `HeroicLegendary` (`legendary/installed.json`), `HeroicGog` (`gog/installed.json`), and `Lutris` (`pga.db`/YAML configs via bounded file readers).
   - Reports unavailable/unmounted drives cleanly via `GameEntry.available == false` and `UnavailableLibrary` entries without failing discovery of mounted libraries.
   - Strict launch URI allow-list (`validate_game_launch_uri`) permits only validated launcher URI schemes/IDs/slugs (`steam://rungameid/<digits>`, `com.epicgames.launcher://apps/...`, `heroic://launch/...`, `lutris:rungame/...`), rejecting arbitrary schemes, path traversal, and control/whitespace characters.
   - Exposed `xcast:games` in both `xcast-desktop` and `xcast-launcher` with launcher/status/query filtering (`filter_games`), Unavailable Libraries indicator, and launch/reveal actions.
2. **Shared Workspace Context (`crates/xcast-core/src/ai_workspace.rs`)**
   - Moved `WorkspaceContext` and `compose_workspace_context` behind `#[cfg(feature = "ai")]` in `xcast-core::ai_workspace`, shared by both `xcast-desktop` and `xcast-launcher` with Private Mode suppression and bounded context caps.
3. **Cross-Platform Launcher OS Adapters (`crates/xcast-launcher/src/platform_ops.rs`)**
   - Implemented OS-safe launch/reveal helpers (`open_game_uri`, `open_web_url`, `open_local_path`, `reveal_in_file_manager`), Windows/Linux `system_commands` & `run_system_command`, `default_file_search_roots` / `search_files_in_roots`, `classify_run_target`, and bounded `execute_shell_command` (256 KiB output cap + timeout termination).
4. **R6/R7 AI Workspace Parity (`crates/xcast-launcher/src/ai.rs`)**
   - Brought `xcast-launcher` up to R6/R7 core workspace parity with `resolve_launcher_settings`, profile cycling + one-click `AddOllamaPreset` / `AddLmStudioPreset`, `AiMode::Workspace` (Memory, Skills, MCP server discovery & per-tool approvals, Automations), `ReasoningEffort`, `Auto` routing, `Agent` / `Project` selectors, `Web` toggle, Saved Commands snippet expansion, context `Compact`, `Export MD`, `Active` / `Pinned` / `Archived` / `Trash` views, inline `Tool Calls & Results`, and Private Mode isolation.
5. **Core Utilities, Clipboard, File Search, Focus, Themes, Tags & Backup (`crates/xcast-launcher/src/actions.rs`, `crates/xcast-launcher/src/main.rs`)**
   - Wired 10 Root Search built-ins (`xcast:games`, `xcast:clipboard-history`, `xcast:file-search`, `xcast:system-commands`, `xcast:run-command`, `xcast:themes`, `xcast:browse-tags`, `xcast:backup-export`, `xcast:backup-import`, `xcast:focus`), `SubView` navigation (`CalculatorHistory` and dedicated subviews), `RunCommandDialog`, `BackupTransfer`, Note pin & `[done/total]` checklist badges, Snippet/Quicklink/Note `#tag` editing and two-level Tag Browser, 4 contrast-safe Theme presets + custom theme save/import/export (`custom-theme.json`), 100ms Focus session expiry polling, and 500ms opt-in clipboard polling (`clipboard.capture_enabled`, excluded-app checks).
6. **Localization (`crates/xcast-desktop/locales/messages.json`)**
   - Added 94 `[zh-CN, zh-TW, ja]` R8 keys (`1,745` keys total) with matching `{...}` placeholders across locales.

## Security & Trust Boundaries

- **Account-free offline defaults:** All local discovery, clipboard/file/note/tag/theme/backup, focus timer, and BYOK/local AI features work without an account or SaaS login.
- **Untrusted inputs & process boundaries:** Game manifests, launch URIs, clipboard payloads, file paths, shell inputs, and AI/MCP tool outputs are treated as untrusted:
  - Game launch requires `validate_game_launch_uri` allow-listing and `open_game_uri` validation before invoking the OS URI handler.
  - Destructive system commands (`Log Out`, `Restart`, `Shut Down`, `Empty Trash`) and shell execution (`Run Command`) require explicit confirmation dialogs; shell runs enforce a 256 KiB output limit and process timeout kill.
  - Clipboard polling is opt-in and honors exclusion rules and payload limits; Private Mode AI chats remain in-memory and excluded from persistent history search and Memory injection.
  - Local backups (`v1`) exclude API keys, AI chat history, and clipboard contents; MCP approvals, AI profiles, and AI commands stay in local `0o600` configs.

## Observed Verification (After Final Edits)

- `git diff --exit-code Cargo.lock Cargo.toml` — exited `0` (unchanged)
- `node --test browser/chrome/service-worker.test.mjs` — `6` passed, `0` failed
- `cargo check --locked -p xcast-core --quiet` — exited `0`
- `cargo test --locked -p xcast-core --all-features --quiet` — `299` unit + `9` integration (`308` passed), `0` failed
- `cargo test --locked -p xcast-launcher --no-default-features --quiet` — `39` passed, `0` failed
- `cargo test --locked -p xcast-launcher --features gpui/runtime_shaders --quiet` — `39` lib + `70` bin (`109` passed), `0` failed
- `cargo test --locked -p xcast-desktop --features gpui/runtime_shaders --quiet` — `373` passed, `0` failed
- `cargo clippy --locked --no-deps -p xcast-core --all-features --tests --quiet` — exited `0`
- `cargo clippy --locked --no-deps -p xcast-launcher --features gpui/runtime_shaders --tests --quiet` — exited `0`
- `cargo check --locked -p xcast-desktop -p xcast-launcher --features gpui/runtime_shaders --tests --quiet` — exited `0`

## Remaining Open Gates (Not Certified in This Slice)

- **Native Windows and Linux X11/Wayland GUI execution:** Verified by macOS host compilation and cross-platform unit tests; live native Windows and Linux desktop/compositor acceptance remains open.
- **Compositor / OS-specific parity limits in `xcast-launcher`:** Wayland global hotkeys and compositor window raising; Window Management (`CORE-09`) on Windows/Linux; OS-level Focus app-hiding/site-blocking adapters on Windows/Linux (Focus timer, history, and status work cross-platform); system-wide text-expansion typing daemon; and standalone floating secondary GPUI windows for Notes and AI Chat (implemented as integrated `xcast-launcher` subviews).
- **Upstream R7 & R9–R12 backlog:** `AI-08`, `AI-09`, `AI-16`, `AI-21`, `AI-24`, extension/script portability (`R9`), expanded Cloud Sync & Teams (`R10`), Mobile (`R11`), and Enterprise (`R12`).
