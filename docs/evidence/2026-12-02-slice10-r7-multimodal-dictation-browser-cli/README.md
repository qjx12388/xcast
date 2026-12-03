# Slice 10 Evidence — R7 Completion: Multimodal Input, Host Tools & Citations, CLI Providers, Dictation, MCP OAuth PKCE & Multi-Client Browser Bridge (2026-12-02)

Date: `2026-12-02`
Status: **Implemented & Automated Tests Verified (`R7` complete at unit/integration/build level; live OS TCC/microphone/screencapture, live GUI, and external CLI/OAuth/image provider endpoints remain open acceptance gates)**

## 1. Summary of Changes

### `xcast-core`
- **Multimodal attachments & bounded PDF extraction (`crates/xcast-core/src/ai_attach.rs`, `ai.rs`):** Added magic-byte-verified image attachments (`png`/`jpg`/`jpeg`/`webp`/`gif`, max `5 MiB` per image, `4` per message, `10 MiB` total decoded cap) and pure-Rust PDF text extraction (`extract_pdf_text_bytes` using `flate2::read::ZlibDecoder`, capped at `2 MiB` per decompressed stream and `16 MiB` total decompressed bytes to fail loudly on zip bombs), unified via `read_attachments`. Added `ImageAttachment`, `validate_images`, Anthropic/OpenAI multimodal message serialization, and OpenAI-compatible `generate_image` / `save_generated_image`.
- **Host tool callbacks & verified citations (`crates/xcast-core/src/ai.rs`):** Added opt-in `HostToolSpec` / `HostToolExecutor` wiring on `RunOptions` (preventing collision with built-ins or `mcp__*`, logging `server_name: Some("host")` into `ToolCallRecord`) and deterministic `extract_verified_citations` parsing `[Dx:Ly-Lz]` references against shared attachments to distinguish verified excerpts from out-of-range/missing citations.
- **Official CLI subscription providers (`crates/xcast-core/src/ai_cli_providers.rs`, `ai.rs`, `lib.rs`):** Added `CliProviderKind` (`claude-cli` / `codex-cli`), local binary availability probes (`detect_cli_providers`), option-injection-safe `validate_cli_model_flag`, and bounded non-shell subprocess execution (`run_cli_binary`, `45,000`-byte stdout cap, clean timeout/cancel kill) plus `starter_presets()` profiles (`cli://claude`, `cli://codex`) routed cleanly through `run_with_options`. Never scrapes cookies or external auth files.
- **Dictation engine (`crates/xcast-core/src/dictation.rs`, `lib.rs`):** Added `DictationStyle` (`Default`, `Clean`, `Email`, `Note`, `CodeComment`), `DictationSettings`, atomic `0o600` `DictationHistory` (`dictation-history.json`, capped at 100 entries), deterministic offline cleanup `format_transcript_offline`, and delimited `post_process_transcript` (`#[cfg(feature = "ai")]`).
- **Reviewable memory candidates (`crates/xcast-core/src/ai_workspace.rs`):** Added local secret-filtering, duplicate-skipping `extract_memory_candidates` (suppresses API keys/tokens/secrets and existing memory duplicates; caps 3 candidates per turn).
- **MCP OAuth 2.0 PKCE (`crates/xcast-core/src/mcp.rs`):** Added `generate_pkce` (`ring::rand::SystemRandom` + `sha2` `S256` challenge), `build_oauth_authorize_url` (loopback HTTP / `xcast://` redirect enforcement), `exchange_oauth_code` / `refresh_oauth_token` (proxy-free HTTPS/loopback POST), atomic `0o600` `mcp-oauth-tokens.json` store, and automatic Bearer header injection in `http_rpc_post` when no static `Authorization` header is configured.

### Browser Extension & Multi-Client Bridge (`AI-09`)
- **Chrome MV3 extension (`browser/chrome/manifest.json`, `service-worker.js`, `service-worker.test.mjs`):** Added `"optional_permissions": ["history", "bookmarks"]` and handlers `open_tab` (`http:`/`https:` scheme allow-list), `focus_tab`, `search_history` (strict permission + `<= 40,000` byte guard), and `search_bookmarks`.
- **Multi-client socket bridge (`crates/xcast-desktop/src/browser_bridge.rs`):** Replaced single-slot `CLIENT` with `BTreeMap<u64, ClientEntry>`, exposing `BrowserClientInfo`, `connected_clients()`, `select_client(id)`, `request_for_client`, and automatic failover to the most recent healthy connected browser client upon disconnect.

### `xcast-desktop` (macOS)
- **Swift 6 helper (`crates/xcast-desktop/build.rs`, `src/native_apple.swift`, `src/native_apple.rs`):** Linked `PDFKit` and `Speech`; added `pdf-text`, interactive `screen-capture` (`/usr/sbin/screencapture -i -x` into `0o700` temp file read & deleted via `read_image_attachment`), `audio-inputs`, and timed `dictate-once` (`AVAudioEngine` + `SFSpeechRecognizer` using `ResultBox` concurrency wrappers).
- **Floating AI Chat (`crates/xcast-desktop/src/ai_chat_window.rs`):** Added `build_desktop_host_tools` (opt-in `Browser`, `Contacts`, and `Voice Tools` defaulting `false`, unit-tested), multimodal PDF/image attachments (`ai_views::attachments` with verified regular-file `PDFKit` fallback), `"Capture Screen"` and `"Dictate"` buttons, verified `"Source Citations"` panel, and reviewable `"Save Memory"` / `"Dismiss"` chips (suppressed in Private Mode).
- **Root Search & Views (`crates/xcast-desktop/src/ai_views.rs`, `p1_views.rs`, `main.rs`):** Added `xcast:dictate`, `xcast:generate-image`, `xcast:cli-providers`, CLI profile presets in `profiles_list`/`profile_form`, and MCP OAuth PKCE Connect / Disconnect forms and handlers.

### `xcast-launcher` (Windows / Linux / Portable GPUI)
- **Inline & Pop-Out AI (`crates/xcast-launcher/src/ai.rs`, `popout_windows.rs`):** Wired `ai_attach::read_attachments` (text, `.pdf`, and PNG/JPEG/WebP/GIF images), `images` forwarding through `build_chat_run_options`, `"Claude Code CLI"` & `"Codex CLI"` setup presets, `"Source Citations"` verification bar, and reviewable `"Save Memory"` / `"Dismiss"` candidates in both inline `AiState` and `PopoutAiChatWindow`.
- **Commands & SubViews (`crates/xcast-launcher/src/actions.rs`, `main.rs`):** Added `xcast:dictate` (`SubView::Dictation`), `xcast:cli-providers` (`SubView::CliProviders`), and `xcast:generate-image` (`SubView::ImageGeneration`), plus unit tests covering offline dictation styles, CLI presets, citation verification, and `save_generated_image`.

### Localization
- Merged **95** new Slice 10 `[zh-CN, zh-TW, ja]` entries into [`crates/xcast-desktop/locales/messages.json`](../../../crates/xcast-desktop/locales/messages.json) (**2,037** unique keys total) and verified via Python audit (`I18N_VERIFIED_OK total=2037 scanned_files=79` with zero duplicates and 100% `{...}` placeholder parity).

## 2. Security & Privacy Boundaries
- **No account required:** Multimodal local PDF/image attachments, offline dictation formatting & history, citation verification, memory review, MCP OAuth PKCE config/storage, and local CLI adapters require no XCast cloud account.
- **Explicit consent defaults:** Host AI tools (`Browser`, `Contacts`, `Voice Tools`) all default to `false` per session; screen capture always runs `/usr/sbin/screencapture -i -x` interactively; model/tool/page output cannot escalate permissions or add host tools.
- **No credential scraping:** `claude-cli` and `codex-cli` adapters only spawn allow-listed binaries with validated `--model` flags and never inspect browser cookies or external CLI credential files.
- **Zip-bomb & scheme hardening:** PDF `FlateDecode` inflation aborts above `2 MiB`/stream or `16 MiB`/doc; image decode enforces magic-byte header parity; Chrome `open_tab` allows only `http:`/`https:`; MCP OAuth tokens and dictation history write atomically with `0o600` permissions.

## 3. Verification Results (Observed)

All checks ran cleanly on macOS after final code & localization edits (`Cargo.toml` and `Cargo.lock` untouched):

| Command | Result |
| --- | --- |
| `git diff --exit-code Cargo.lock Cargo.toml` | Exited `0` |
| `node --test browser/chrome/service-worker.test.mjs` | **7 passed**, 0 failed |
| `cargo check --locked -p xcast-core --quiet` | Exited `0` |
| `cargo test --locked -p xcast-core --all-features --quiet` | **331 passed** (322 unit + 9 integration), 0 failed |
| `cargo test --locked -p xcast-launcher --no-default-features --quiet` | **42 passed**, 0 failed |
| `cargo test --locked -p xcast-launcher --features gpui/runtime_shaders --quiet` | **116 passed** (42 lib + 74 bin), 0 failed |
| `cargo test --locked -p xcast-desktop --features gpui/runtime_shaders --quiet` | **377 passed**, 0 failed |
| `cargo clippy --locked --no-deps -p xcast-core --all-features --tests --quiet` | Exited `0` |
| `cargo clippy --locked --no-deps -p xcast-launcher --features gpui/runtime_shaders --tests --quiet` | Exited `0` |
| `cargo check --locked -p xcast-desktop -p xcast-launcher --features gpui/runtime_shaders --tests --quiet` | Exited `0` |

## 4. Open / Explicit Acceptance Boundaries
- Live macOS hardware/TCC sessions (`SFSpeechRecognizer` microphone dictation, interactive `screencapture -i -x`, live Contacts/Chrome extension IPC roundtrip across multiple Chromium profiles).
- Live Windows/Linux GUI runtime acceptance and OS speech/screenshot adapters beyond portable draft dictation and file attachments.
- Live external third-party MCP OAuth PKCE logins, live `claude`/`codex` CLI subscription accounts, and live OpenAI-compatible `/images/generations` endpoints.
- General non-MCP extension-tool AI dispatch (`R9`), multi-device Cloud Sync (`R10`), Mobile (`R11`), and Enterprise policy/SSO (`R12`).
