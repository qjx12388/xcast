# 2026-12-02 — R7 MCP Execution, Web Fetch, Agents, Projects, Memory, Skills & Automations

**Features covered:** `AI-05`, `AI-06`, `AI-07`, `AI-12`, `AI-15`, `AI-17`, `AI-22`, `AI-23`.

## Delivered scope

### 1. Hardened MCP Client, Per-Tool Approval & Tool Result Provenance (`AI-05`, `AI-15`, `AI-22`)
- Created [`crates/xcast-core/src/mcp.rs`](../../../crates/xcast-core/src/mcp.rs) and exported it from [`crates/xcast-core/src/lib.rs`](../../../crates/xcast-core/src/lib.rs):
  - Loads combined extension registries (`extensions/*/mcp-servers.json`) and atomic `0o600` user servers (`mcp-servers.json`) across `stdio`, `http`, `streamable_http`, and `sse` transports, with SSRF/URL validation and `FORBIDDEN_ENV_KEYS` (`LD_PRELOAD`, `LD_LIBRARY_PATH`, `DYLD_INSERT_LIBRARIES`, `DYLD_LIBRARY_PATH`, `DYLD_FRAMEWORK_PATH`) spawn blocking.
  - Wraps child stdio transports in a `ChildReaper` drop guard so spawned processes are killed/reaped on error, drop, or timeout; bounds JSON-RPC 2.0 frames at `512 KiB`, discovered tools per server at `128`, and tool output strings at `32,000` bytes.
  - Manages `Mcp-Session-Id` headers and SSE `data:`/`application/json` payloads across HTTP/Streamable HTTP/SSE `list_tools` and `call_tool`.
  - Enforces explicit per-`(server, tool)` approvals persisted atomically at `0o600` in `mcp-approvals.json`, filtered further by agent `allowed_mcp_servers` scopes (`build_approved_bindings`).
  - Records structured `ToolCallRecord` provenance (`tool_name`, `server_name`, sanitized `arguments_summary`, bounded `result_excerpt`, `is_error`, `duration_ms`, `timestamp_unix`) in [`crates/xcast-core/src/ai_history.rs`](../../../crates/xcast-core/src/ai_history.rs) (`<= 50` records per conversation) and renders executed tool logs in both Markdown transcripts and desktop detail/Floating Chat cards.

### 2. SSRF-Hardened Read-Only Web Fetch & Unified Tool Dispatch (`AI-12`, `AI-22`)
- Extended [`crates/xcast-core/src/ai.rs`](../../../crates/xcast-core/src/ai.rs):
  - Added HTTPS-only, DNS-rebind-resistant `fetch_url` (`is_blocked_ip` blocking loopback/private/ULA/link-local/multicast/CGNAT ranges, `validate_public_https_url` with `ToSocketAddrs`, reqwest `.resolve(host, pinned_addr)`, `Policy::none()` redirect refusal, `256 KiB` body cap, `strip_html_to_text`, and `8,000` byte excerpt cap) exposed only when `allow_tools && options.allow_web_fetch`.
  - Extended `RunOptions` with `system_instructions`, `allow_web_fetch`, `mcp_tools`, and `tool_log`, dispatching OpenAI and Anthropic tool calls across built-in read-only tools (`calculate`, `search_documents`, `search_conversations`, `fetch_url`) and explicitly approved MCP tools while recording every call into `tool_log`.

### 3. Agents, Projects, Memory/Personalization, Local Read-Only Skills & Sleep-Coalescing Automations (`AI-06`, `AI-07`, `AI-17`, `AI-23`)
- Created [`crates/xcast-core/src/ai_workspace.rs`](../../../crates/xcast-core/src/ai_workspace.rs) with atomic `0o600` persistence:
  - **Agents (`ai-agents.json`)**: 3 built-in read-only/helper presets plus custom agent CRUD with system instructions, reasoning effort, built-in tool flag, explicit web-fetch toggle, `memory_enabled`, and `allowed_mcp_servers` allow-list.
  - **Projects (`ai-projects.json`)**: Scoped workspace instructions, optional default agent binding, and up to `8` `validate_documents`-checked UTF-8 reference files per project.
  - **Memory & Personalization (`ai-memory.json`)**: User personalization instructions plus `<= 100` inspectable/deletable memory facts (`pinned` prioritized inside `2,000` char budget) with explicit enable/disable toggle and clear-all control; `format_memory_context` returns `None` when disabled or when Private Mode is active.
  - **Skills (`skills/*.md`)**: Local non-following-symlink Markdown reader (`<= 32 KiB`, optional YAML frontmatter, `skills-state.json` enable/disable toggles) with word-boundary `@slug` resolution (`resolve_mentioned_skills`). Skills remain strictly read-only prompt context and never escalate permissions.
  - **Automations (`ai-automations.json`, `ai-automation-runs.json`)**: `Once`, `Hourly`, and DST-safe `Daily` schedules with `claim_due_automations_at` coalescing missed sleep/downtime occurrences to 1 execution and saving updated `next_run_unix` atomically before spawning work, plus bounded (`<= 100`) run history and conversation delivery.

### 4. Desktop UI, Floating Chat & Scheduler Wiring (`xcast-desktop`) + `[zh-CN, zh-TW, ja]` Localization
- Updated [`crates/xcast-desktop/src/ai_views.rs`](../../../crates/xcast-desktop/src/ai_views.rs), [`crates/xcast-desktop/src/ai_chat_window.rs`](../../../crates/xcast-desktop/src/ai_chat_window.rs), and [`crates/xcast-desktop/src/main.rs`](../../../crates/xcast-desktop/src/main.rs):
  - Added Root Search & Settings commands `xcast:ai-agents`, `xcast:ai-projects`, `xcast:ai-memory`, `xcast:ai-skills`, and `xcast:ai-automations`, alongside upgraded `xcast:mcp-servers` discovery, stdio/HTTP server editors, per-tool approval/revocation list, Agent/Project/Memory/Skill/Automation forms & run history viewers, and `ai_workspace::poll_due_automations` in the 150ms timer loop.
  - Integrated Agent/Project pills, `Web` fetch pill, `MCP: N` active-tool badge, `@skill` resolution, and browsable **Tool Calls & Results** cards inside `"XCast AI Chat"`.
  - Appended 148 `[zh-CN, zh-TW, ja]` translation keys to [`crates/xcast-desktop/locales/messages.json`](../../../crates/xcast-desktop/locales/messages.json) (`1,651` unique keys total).

## Security & permission boundary
- All R7 features operate locally **without an XCast account**; existing Keychain-encrypted chat storage handles conversation persistence on the main thread when non-private, and Private Mode cleanly suppresses persistent history and memory injection (`compose_workspace_context` skips memory and refuses cross-chat/file leakage).
- Model/web/MCP/skill text is always framed as untrusted data and can never grant tools, filesystem writes, shell execution, or new network destinations:
  - MCP execution strictly requires per-`(server, tool)` approval in `mcp-approvals.json`, `tools` enabled on the session, and server inclusion in the active agent's `allowed_mcp_servers` when an agent is selected.
  - Automations strictly enforce `automation.allow_tools`; when `false`, no built-in, web-fetch, or MCP tools are exposed regardless of agent defaults.
  - HTTP MCP configurations and headers stay inside `0o600` files and are omitted from UI list subtitles, conversations, and Markdown transcripts.

## Verification ledger (2026-12-02)
- `git diff --exit-code Cargo.lock Cargo.toml` -> exit `0` (`0` changes).
- `node --test browser/chrome/service-worker.test.mjs` -> **6 passed, 0 failed**.
- `cargo test --locked -p xcast-core --all-features --quiet` -> **295 unit + 9 integration (`1+1+3+1+3`, 304 total) passed; 0 failed** (includes new `mcp`, `ai_workspace`, `ai_history`, and `ai` web-fetch SSRF / MCP tool-log tests).
- `cargo test --locked -p xcast-launcher --features gpui/runtime_shaders --quiet` -> **36 lib + 68 bin (104 total) passed; 0 failed**.
- `cargo test --locked -p xcast-desktop --features gpui/runtime_shaders --quiet` -> **373 passed; 0 failed** (includes `ai_views::tests::workspace_context_enforces_private_isolation_and_project_scoping` and `action_tests::r7_workspace_parsers_handle_csv_kv_and_automation_schedules`).
- `cargo clippy --locked --no-deps -p xcast-core --all-features --tests --quiet` -> exit `0`.
- `cargo check --locked -p xcast-desktop -p xcast-launcher --features gpui/runtime_shaders --tests --quiet` -> exit `0`.
- Python validation on `crates/xcast-desktop/locales/messages.json` -> exit `0` (`1,651` unique keys, `0` duplicates, exact `{...}` placeholder parity).

## Open items remaining in R7 / R8
- Live interactive GUI acceptance against real external MCP servers (`stdio`/`Streamable HTTP` + OAuth/PKCE flows), web pages, and provider models across restart/sleep/DST boundaries, plus bridging independent extension tools (`EXT-01`–`04` in `R9`) into AI tool discovery.
- Unimplemented R7 hardware/external-CLI capabilities: microphone dictation & Dictate-to-AI (`AI-08`), paired browser history/bookmarks/tab AI tools (`AI-09`), contacts & dictation AI tools (`AI-16`), vision/PDF/screen-awareness & image generation (`AI-21`), and official Claude Code / Codex CLI subscription adapters (`AI-24`).
- Windows/Linux `xcast-launcher` UI parity for R7 workspace features (`R8`).
