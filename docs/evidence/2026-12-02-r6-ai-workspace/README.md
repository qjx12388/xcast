# 2026-12-02 — R6 AI Conversation Workspace, Saved Commands, Profiles, Reasoning & Floating Chat

**Features covered:** `AI-01`, `AI-02`, `AI-03`, `AI-04`, `AI-11`, `AI-13`, `AI-14`, `AI-18`, `AI-19`, `AI-20`.

## Delivered scope

### 1. Conversation Lifecycle, Search, Rewind & Context Compaction (`AI-11`, `AI-14`, `AI-20`)
- Updated [`crates/xcast-core/src/ai_history.rs`](../../../crates/xcast-core/src/ai_history.rs) while preserving encrypted local Keychain-backed storage (`0o600` on Unix), corrupt-file preservation (`load_preserving_errors`), and private in-memory `.disabled` mode:
  - Replaced legacy caps with `MAX_CONVERSATIONS = 200`, `MAX_MESSAGES = 200`, `8 MiB` encrypted store cap, and priority eviction (`evict_one`: trashed → archived → unpinned active → oldest).
  - Added 60-day recoverable Trash lifecycle (`TRASH_RETENTION_SECS = 60 * 86_400`, `soft_delete`, `restore`, `purge_conversation`, `purge_expired_trash`), conversation `toggle_pin`, `set_archived`, `rename`, and `to_markdown()` export.
  - Added full-text `History::filtered(ConversationFilter, query)` across titles, models, compacted summaries, and message bodies, plus read-only cross-chat snippet retrieval (`search_sources`, `search_sources_for_query`, returning empty when private mode is enabled or chats are trashed).
  - Added `edit_and_truncate` to edit and resend any prior user turn cleanly, and `compact_conversation` to summarize earlier turns into `compacted_summary` (`<= 8,000` bytes) while keeping recent messages and tracking token reduction (`estimate_tokens`).

### 2. Multi-Provider Profiles, Reasoning Effort, Transparent Auto Routing & Read-Only Search Tool (`AI-03`, `AI-11`, `AI-18`, `AI-19`)
- Extended [`crates/xcast-core/src/ai.rs`](../../../crates/xcast-core/src/ai.rs) while keeping `Settings` and `ai::run` / `ai::body` backward-compatible:
  - Added `ReasoningEffort` (`off`, `low`, `medium`, `high`) mapping to OpenAI `reasoning_effort` and Anthropic `thinking` budget (`1024`/`4096`/`8192` tokens) in `body_with_options`, plus tolerant parsing of OpenAI `reasoning_content` and Anthropic `thinking_delta`/`signature_delta` SSE blocks in `read_reply`.
  - Added `ModelCapabilities` (`infer_capabilities`) context-window/reasoning/tool hints and `ProviderProfile` / `ProviderCatalog` stored atomically at `0o600` in `ai-profiles.json` (`resolve_active_settings()` falling back cleanly to `ai-provider.json`), plus zero-account starter presets (`ollama-local`, `lmstudio-local`, `openai`, `anthropic`).
  - Added transparent heuristic `route_model` (`AutoRouteDecision`) selecting configured `fast_model` vs `reasoning_model` and upgrading `Off` → `Medium` on reasoning-capable models for complex/code/attachment prompts, displaying the chosen model and reason in UI.
  - Added `RunOptions` / `run_with_options` injecting `compacted_summary` when non-empty and exposing a third strictly read-only opt-in tool `search_conversations` (`additionalProperties: false`) returning bounded snippets from `search_pool` only when `allow_tools` is explicitly granted and history is non-private.

### 3. Saved Custom & Built-in AI Commands Library (`AI-02`)
- Created [`crates/xcast-core/src/ai_commands.rs`](../../../crates/xcast-core/src/ai_commands.rs) and exported it from [`crates/xcast-core/src/lib.rs`](../../../crates/xcast-core/src/lib.rs):
  - Added 6 built-in presets (`Fix Spelling & Grammar`, `Explain Code`, `Summarize Key Points`, `Translate to English`, `Make Shorter`, `Ask About Selection`) alongside atomic `0o600` user command persistence in `ai-commands.json` (`MAX_USER_AI_COMMANDS = 200`, `upsert_command`, `delete_command` guarding built-ins, `search_commands`).

### 4. Floating AI Chat Window & Desktop Launcher Integration (`AI-01`, `AI-13`, `AI-20`)
- Created independent movable/resizable GPUI window [`crates/xcast-desktop/src/ai_chat_window.rs`](../../../crates/xcast-desktop/src/ai_chat_window.rs) (`"XCast AI Chat"`, default `NSFloatingWindowLevel` pin-on-top toggle):
  - Sidebar live search + `Active`/`Pinned`/`Archived`/`Trash` tabs with 60-day restore and permanent purge controls, plus Private Mode toggle.
  - Header controls for `+ New Chat`, cycling provider profiles, `ReasoningEffort`, `Auto` routing, `Tools`, native text file attachment picker (`ai_views::documents`), manual `Compact` with live `format_token_usage`, `Export MD`, and `Pin Window`.
  - Transcript Markdown rendering (`markdown::blocks`), per-turn `Edit & Resend` branch rewind, `Copy`, saved command quick-apply chips, composer `Enter`-to-queue follow-up (`MAX_QUEUED_FOLLOWUPS = 8`) while streaming with auto-dispatch on completion, and completion HUD notification via `hud_outbox`.
- Updated [`crates/xcast-desktop/src/ai_views.rs`](../../../crates/xcast-desktop/src/ai_views.rs) and [`crates/xcast-desktop/src/main.rs`](../../../crates/xcast-desktop/src/main.rs):
  - Added Root Search & Settings commands `xcast:ai-chat` (`AI Chat`), `xcast:quick-ai` (`Quick AI`), `xcast:ai-library` (`Saved AI Commands`), and `xcast:ai-profiles` (`AI Providers & Models`), Quick-AI-to-Floating-Chat handoff (`open_ai_chat_window`), `HostForm::AiCommandEditor` / `HostForm::AiProfileEditor` editors, live conversation/library/profile search, and 150ms revision + completion HUD polling.

### 5. Localizations (`zh-CN`, `zh-TW`, `ja`)
- Added 131 translation keys to [`crates/xcast-desktop/locales/messages.json`](../../../crates/xcast-desktop/locales/messages.json) (`1,503` unique keys total; JSON duplicate-key and placeholder parity checks passed).

## Security & permission boundary
- All R6 AI features remain completely usable **without an XCast account**, using user-configured local (`Ollama` / `LM Studio` loopback HTTP) or HTTPS API endpoints (`ai::origin` rejects remote plain HTTP, embedded credentials, queries, and fragments).
- API keys live exclusively in private `0o600` local configs (`ai-provider.json`, `ai-profiles.json`); unit tests verify neither `ai-conversations.json`, Markdown exports, tool outputs, nor UI JSON (`ai_views::form`, `ai_views::profiles_list`, `ai_views::profile_form`) ever echo credentials. Blank credential edits preserve saved profile keys without surfacing them.
- `search_conversations` obeys the existing explicit `allow_tools` permission gate, excludes trashed chats, returns empty when Private Mode is enabled, and never authorizes filesystem/shell/network writes.

## Verification ledger (2026-12-02)
- `git diff Cargo.lock Cargo.toml` -> empty (`0` changes).
- `node --test browser/chrome/service-worker.test.mjs` -> **6 passed, 0 failed**.
- `cargo test --locked -p xcast-core --all-features --quiet` -> **285 unit + 9 integration (294 total) passed; 0 failed** (includes new tests across `ai_history.rs`, `ai.rs`, and `ai_commands.rs`).
- `cargo test --locked -p xcast-launcher --features gpui/runtime_shaders --quiet` -> **36 lib + 68 bin (104 total) passed; 0 failed**.
- `cargo test --locked -p xcast-desktop --features gpui/runtime_shaders --quiet` -> **371 passed; 0 failed** (includes `ai_views` secret-free profile checks and `ai_chat_window` queue/token/command helper tests).
- `cargo clippy --locked --no-deps -p xcast-core --all-features --tests --quiet` -> exit `0`.
- `cargo check --locked -p xcast-desktop -p xcast-launcher --features gpui/runtime_shaders --tests --quiet` -> exit `0`.
- Python validation on `crates/xcast-desktop/locales/messages.json` -> exit `0` (`1,503` unique keys, `0` duplicates, placeholder parity verified).

## Open items
- Live interactive GUI session testing `AiChatWindow` streaming, provider switching, `Edit & Resend`, follow-up queue auto-dispatch, and `xcast:ai-library` / `xcast:ai-profiles` forms against live remote/local providers.
- Multimodal vision/PDF attachments and generated images (`AI-21` / `R7`), web search & MCP tool execution (`AI-05`, `AI-12`, `AI-15` / `R7`), Agents/Projects/Memory/Automations (`AI-06`, `AI-07`, `AI-17`, `AI-23` / `R7`), dictation (`AI-08` / `R7`), and official provider-subscription CLI authentication (`AI-24` / `R7`).
- Windows/Linux `xcast-launcher` Floating AI Chat, Saved AI Commands, and Multi-Provider Profiles parity (`R8`).
