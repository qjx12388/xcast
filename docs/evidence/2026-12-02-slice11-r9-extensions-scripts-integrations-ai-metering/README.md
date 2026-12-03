# 2026-12-02 Slice 11 R9 — Independent Extensions, Portable Script Commands, Curated Integrations & Hosted AI Metering

## Scope Implemented

1. **Portable Script Commands (`EXT-03`)**
   - Added [`crates/xcast-core/src/script_commands.rs`](../../../crates/xcast-core/src/script_commands.rs) and exported `script_commands` plus `Store::remove_script_folder` in [`crates/xcast-core/src/lib.rs`](../../../crates/xcast-core/src/lib.rs).
   - Supports Raycast/XCast v1 metadata headers (`@raycast.*` / `@xcast.*`, `#` / `//` / `::` / `REM ` comment prefixes), `schemaVersion == 1`, modes (`fullOutput`, `compact`, `inline`, `silent`), `needsConfirmation`, `refreshTime`, consecutive `argument1..3` (`text` / `password` / `dropdown` with `optional`, `percentEncoded`, `secure`), `@raycast.platform` (`all` or host OS), and `@xcast.network` / `@xcast.writePaths` declarations.
   - Updated [`crates/xcast-desktop/src/script_commands.rs`](../../../crates/xcast-desktop/src/script_commands.rs) to accept `@raycast.platform = all` alongside `macos`.
   - Wired `xcast:scripts`, `EntryKind::ScriptCommand` root launch, `SubView::Scripts`, `ScriptDialog`, inline `refreshTime` polling, cancellation, and portable bounded execution (`1 MiB` output cap, clean env, isolated storage, hard timeout `SIGKILL`) into [`crates/xcast-launcher/src/actions.rs`](../../../crates/xcast-launcher/src/actions.rs) and [`crates/xcast-launcher/src/main.rs`](../../../crates/xcast-launcher/src/main.rs).

2. **Docker SDK Runtime Tools, Menu-Bar Lifecycle & Extension AI Tools (`EXT-01`, `EXT-02`, `EXT-04`, `AI-05`, `AI-22`)**
   - Extended [`extensions/runtime/server.mjs`](../../../extensions/runtime/server.mjs) to export `tools` in `GET /v1/extensions` and implement `POST /v1/tools` with Node `--permission` sandboxing, clean env, shared session concurrency cap (`MAX_SESSIONS = 16`), bounded timeout + `SIGKILL`, and unconditional denial of `host_call` / `tool_confirmation` during non-interactive tool runs.
   - Documented `MenuBarExtra`, `ToolDefinition`, `CommandInterval`, `XCastPermission`, and `XCastOAuthProvider` in [`extensions/sdk/index.d.ts`](../../../extensions/sdk/index.d.ts).
   - Updated [`crates/xcast-desktop/src/remote_extensions.rs`](../../../crates/xcast-desktop/src/remote_extensions.rs) (`RemoteTool`, `RemoteCommand.interval`/`interval_seconds`, `RemoteTarget.mode`/`interval_seconds`, `Client::invoke_tool`) and added `start_remote_menu_session` + `interval_seconds` refresh without session leaks in [`crates/xcast-desktop/src/main.rs`](../../../crates/xcast-desktop/src/main.rs).
   - Wired opt-in `Ext Tools` (`allow_extension_tools = false` default) into [`crates/xcast-desktop/src/ai_chat_window.rs`](../../../crates/xcast-desktop/src/ai_chat_window.rs), routing local extension tools via `extension::run_tool_value` (Seatbelt) and Docker extension tools via `Client::invoke_tool`.

3. **Curated First-Party Integration Catalog (`EXT-01`, `EXT-02`)**
   - Enhanced [`extensions/examples/github-search/`](../../../extensions/examples/github-search/package.json) with `search-repos` AI tool (`dist/search-repos.js`) without requiring an account.
   - Added [`extensions/examples/npm-registry/`](../../../extensions/examples/npm-registry/package.json) (`search` view, `status` 5-minute `menu-bar`, and `lookup-package` AI tool; account-free).
   - Added [`extensions/examples/linear-issues/`](../../../extensions/examples/linear-issues/package.json) (`search` view and `search-issues` AI tool; personal API key via extension preferences, error redaction preventing credential echo, strict `https://linear.app/` URL validation).

4. **Optional Hosted AI Metering, Credits, Top-Ups & Spending Caps (`AI-10`)**
   - Added [`crates/xcast-server/migrations/009_ai_metering.sql`](../../../crates/xcast-server/migrations/009_ai_metering.sql) (`team_billing.ai_credit_cents`, `team_billing.ai_spending_limit_cents`, `ai_usage.spend_cents`, `ai_usage.input_chars`, `ai_credit_ledger`, `ai_request_meter`).
   - Implemented deterministic unit-tested metering (`IncludedQuota` -> `PrepaidCredits` -> `MonthlyOverage` -> `DeniedQuotaAndLimit`), `Idempotency-Key` retry protection, atomic upstream-failure/non-SSE refund, `POST /v1/teams/{team}/ai/topup`, `PUT /v1/teams/{team}/ai/spending-limit`, `GET /v1/teams/{team}/ai/ledger`, and enriched `/v1/teams/{team}/entitlements` in [`crates/xcast-server/src/saas.rs`](../../../crates/xcast-server/src/saas.rs) and [`crates/xcast-server/src/main.rs`](../../../crates/xcast-server/src/main.rs).
   - Updated [`crates/xcast-desktop/src/saas.rs`](../../../crates/xcast-desktop/src/saas.rs), [`crates/xcast-desktop/src/saas_ui.rs`](../../../crates/xcast-desktop/src/saas_ui.rs), and [`crates/xcast-desktop/src/main.rs`](../../../crates/xcast-desktop/src/main.rs) to attach per-request `Idempotency-Key` UUIDs and expose AI credits, monthly AI spend, spending cap editor, and credit ledger UI while leaving local BYOK 100% account-free.

5. **Localization**
   - Added 35 `[zh-CN, zh-TW, ja]` entries to [`crates/xcast-desktop/locales/messages.json`](../../../crates/xcast-desktop/locales/messages.json) (`2,072` total keys, verified across 79 source files with `I18N_VERIFIED_OK`).

## Security & Permission Boundaries

- **Untrusted Extension & Script Processes:**
  - macOS `xcast-desktop` continues executing local script commands under `/usr/bin/sandbox-exec` (Seatbelt); `xcast-launcher` executes portable scripts across Windows/Linux/macOS with env clearing, per-script `script-storage/<id>` isolation (`0o700` on Unix), argument sanitization, explicit confirmation when `@raycast.needsConfirmation true`, 1 MiB combined output cap, and cancellation/timeout `kill`, without OS-level Seatbelt.
  - Docker runtime `POST /v1/tools` invokes extension tools inside Node `--permission` subprocesses with clean environment and explicitly denies any `host_call` or interactive `tool_confirmation` so headless AI tool calls cannot silently access host clipboard/files/OAuth.
  - Floating AI Chat `Ext Tools` defaults to `false` per window and must be explicitly toggled ON by the user; tool outputs are bounded to 32 KiB.
  - Local BYOK/Ollama/LM Studio/`claude-cli`/`codex-cli` AI workflows require no SaaS account and are never gated by team billing or quotas.

## Verification Results (2026-12-02)

- `git diff --exit-code Cargo.lock Cargo.toml` -> exit `0`
- `node --test extensions/runtime/server.test.mjs extensions/examples/github-search/search.test.mjs extensions/examples/npm-registry/registry.test.mjs extensions/examples/linear-issues/linear.test.mjs browser/chrome/service-worker.test.mjs` -> **27 passed**, 0 failed (12 Docker runtime + 2 `github-search` + 3 `npm-registry` + 3 `linear-issues` + 7 Chrome extension)
- `cargo test --locked -p xcast-core --all-features --quiet` -> **333 passed** (324 lib + 9 integration), 0 failed
- `cargo test --locked -p xcast-server --quiet` -> **12 passed**, 0 failed
- `cargo test --locked -p xcast-launcher --no-default-features --quiet` -> **42 passed**, 0 failed
- `cargo test --locked -p xcast-launcher --features gpui/runtime_shaders --quiet` -> **117 passed** (42 lib + 75 bin), 0 failed
- `cargo test --locked -p xcast-desktop --features gpui/runtime_shaders --quiet` -> **379 passed**, 0 failed
- `cargo clippy --locked --no-deps -p xcast-core --all-features --tests --quiet`, `cargo clippy --locked --no-deps -p xcast-server --tests --quiet`, `cargo clippy --locked --no-deps -p xcast-launcher --features gpui/runtime_shaders --tests --quiet`, and `cargo check --locked -p xcast-desktop -p xcast-launcher --features gpui/runtime_shaders --tests --quiet` -> all exited `0`
- Python i18n integrity & placeholder audit -> `I18N_VERIFIED_OK total=2072 scanned_files=79`

## Open Acceptance Gates (Outside Local Unit/Node Harnesses)

- **Live Docker Daemon & Store Integration:** End-to-end Docker container image build/install/upgrade/rollback/menu-bar session acceptance against a live Docker Desktop daemon remains open.
- **Live PostgreSQL Integration:** `009_ai_metering.sql` and live SQLx query execution for `/v1/teams/{team}/ai/{chat,topup,spending-limit,ledger}` were verified via pure Rust metering unit tests and workspace compilation; live Postgres migration and Stripe/SSE integration tests require a running PostgreSQL instance.
- **Live Multi-OS GUI Acceptance:** Live interactive GUI sessions for `xcast:scripts`, Docker menu-bar tray items, and Windows/Linux native runs remain open (`macos` Swift typecheck/desktop unit harness + Node harnesses verified locally).
