# Cross-Platform AI Conversations Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver account-free OpenAI/Anthropic streaming conversations with attachments, bounded tools, and optional encrypted history on Windows/Linux while preserving macOS behavior and history compatibility.

**Architecture:** Portable protocol, history, key, and attachment logic move behind an opt-in `xcast-core/ai` feature. macOS retains its UI and Keychain adapter; `xcast-launcher` adds a native AI state machine, CLI, picker, and streaming pump. All acceptance uses owned loopback stubs, never real providers.

**Tech Stack:** Rust 1.99.1, reqwest 0.12 blocking/rustls, ring 0.17.14, base64 0.22, GPUI 0.2.2, windows-sys DPAPI, Unix no-follow file handles, Python 3 `ThreadingHTTPServer`, Xvfb/xdotool.

## Global Constraints

- No real OpenAI/Anthropic calls; stubs bind only an ephemeral loopback address.
- No account/team server dependency and no startup/configuration-time request.
- Preserve existing macOS Keychain scope/account and encryption domains/AAD byte-for-byte; use a known-answer fixture.
- Settings: 16 KiB, no symlinks, Unix `0600`, current-user Windows profile; HTTPS or loopback HTTP only, no proxy/redirects/embedded credentials.
- API keys never enter history, attachments, UI, or logs.
- History: at most 20 conversations/40 messages/4 MiB serialized input; corruption is preserved and never overwritten.
- Attachments: at most 8 UTF-8 text files, 256 KiB each, 1 MiB total; only picker/CLI-granted paths and verified file identity.
- Tools default off; only `calculate`/`search_documents`; at most 4 rounds, 6 calls, 32 KiB/tool result, 45,000 output bytes, 180 seconds.
- Leaving/stopping AI invalidates generation; late chunks cannot write. Provider/model/protocol drift requires a new conversation.
- `xcast-server` must not enable the core `ai` feature. Keep `--locked`; no workspace-wide formatting.
- Update compatibility and evidence; do not claim real provider, Windows desktop/picker, Wayland, IME, accessibility, clean-machine, or signing acceptance.

---

## File Structure

- Create `crates/xcast-core/src/ai.rs`, `ai_history.rs`, `ai_key.rs`, `ai_attach.rs`: portable provider, conversation, encryption, and attachment modules.
- Create `crates/xcast-core/src/fixtures/ai-history-v1.json`: known-answer encrypted history fixture captured from the pre-migration implementation.
- Modify `crates/xcast-core/Cargo.toml` and `src/lib.rs`: opt-in feature and exports.
- Create `crates/xcast-desktop/src/ai_views.rs`: existing desktop-only form/list/detail/attachment adapter.
- Modify `crates/xcast-desktop/src/main.rs`, `crypto.rs`, `saas.rs`: use shared core without changing behavior.
- Remove `crates/xcast-desktop/src/local_ai.rs` and `ai_chat.rs` after all logic/tests move.
- Create `crates/xcast-launcher/src/ai.rs`: setup/chat/history state and native UI actions.
- Modify `crates/xcast-launcher/src/main.rs`, `lib.rs`, and `Cargo.toml`: built-in entry, CLI dispatch, picker, streaming pump, DPAPI feature.
- Create `scripts/acceptance/local-ai-launcher.py`: dual-protocol CLI and real-window stub acceptance.
- Update `docs/local-ai.md`, `docs/cross-platform.md`, `docs/compatibility.md`, `docs/remaining-tasks.md`; create `docs/evidence/2026-11-13-cross-platform-ai/README.md`.

### Task 1: Portable provider protocol and generation core

**Files:**
- Create: `crates/xcast-core/src/ai.rs`
- Modify: `crates/xcast-core/Cargo.toml`, `crates/xcast-core/src/lib.rs`

**Interfaces:**
- Produces `Settings`, `Document`, `RunLabels`, `origin`, `validate`, `check_conversation`, `init`, `load`, `models`, `validate_documents`, `retrieve`, `prompt`, `body`, `read_reply`, and `run`.
- `run(settings, history, docs, allow_tools, labels, active, output)` uses `RunLabels { shared_sources: &str, read_only_tool: &str }` instead of desktop i18n.

- [ ] **Step 1: Add the feature and failing shared protocol tests**

Add the optional dependencies without enabling them by default:

```toml
[features]
ai = ["dep:reqwest", "dep:ring", "dep:base64"]

reqwest = { version = "0.12", default-features = false, features = ["blocking", "json", "rustls-tls"], optional = true }
ring = { version = "0.17.14", optional = true }
base64 = { version = "0.22", optional = true }
```

Export `#[cfg(feature = "ai")] pub mod ai;`. Copy the existing protocol tests into `core::ai::tests` with `Message` imported from the new history interface. Add a label-injection test proving `run` appends the supplied shared-source/read-only-tool labels rather than calling desktop i18n.

- [ ] **Step 2: Run the shared tests red**

```bash
cargo test --locked -p xcast-core --features ai ai:: -- --nocapture
```

Expected: FAIL because `ai` and its types are not implemented.

- [ ] **Step 3: Move the protocol and bounded generation implementation**

Move `Settings`, origin/settings validation, private config init/load, bounded client/request/models, document validation/retrieval/prompt, tool definitions/dispatch, body conversion, SSE parser, and generation loop from desktop `local_ai.rs`.

Use the existing exact limits and authentication behavior. Add:

```rust
pub struct RunLabels<'a> {
    pub shared_sources: &'a str,
    pub read_only_tool: &'a str,
}
```

Pass `&RunLabels` to `run`; replace only the two desktop label lookups. `check_conversation` accepts `&ai_history::Conversation`. Keep provider responses and attachment text untrusted.

Implement config permissions with `#[cfg(unix)]` `OpenOptionsExt::mode(0o600)` and permission checks. On Windows, require a nonsymlink regular file inside the current-user data directory and use the platform's current-user ACL; do not silently accept a world-readable config.

- [ ] **Step 4: Run protocol tests and default-feature regression**

```bash
cargo test --locked -p xcast-core --features ai ai:: -- --nocapture
cargo test --locked -p xcast-core
cargo check --locked -p xcast-server
```

Expected: shared tests PASS, default core tests retain existing behavior, and server builds without enabling `ai`.

- [ ] **Step 5: Commit the protocol core**

```bash
git add crates/xcast-core/src/ai.rs crates/xcast-core/Cargo.toml crates/xcast-core/src/lib.rs Cargo.lock
git commit -m "feat: share local AI provider protocols"
```

### Task 2: History, platform keys, and granted attachments

**Files:**
- Create: `crates/xcast-core/src/ai_history.rs`, `ai_key.rs`, `ai_attach.rs`, `src/fixtures/ai-history-v1.json`
- Modify: `crates/xcast-core/src/lib.rs`

**Interfaces:**
- Produces `History`, `Message`, `Conversation`, `history_path`, `validate_messages`, and `Key::{generate, parse, export, id, seal, open}`.
- Produces `platform_history_key(scope, create)` on Linux/Windows; macOS keeps the desktop adapter.
- Produces `read_granted_file(path) -> Result<Document>` and `documents(paths) -> Result<Vec<Document>>`.

- [ ] **Step 1: Capture the pre-migration known-answer fixture**

Using the current desktop `Key::parse` and `seal`, encrypt `{"conversations":[]}` with a fixed 32-byte key and the exact context `("local-ai", "history", "conversations", false)`. Save the resulting envelope JSON and fixed key with the test fixture. The fixture test must contain the actual captured envelope, not generate its expectation with the new implementation:

```rust
#[test]
fn history_v1_known_answer_still_decrypts() {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/ai-history-v1.json")).unwrap();
    let key = Key::parse(FIXTURE_KEY).unwrap();
    assert_eq!(key.open("local-ai", "history", "conversations", false, &fixture).unwrap(), json!({"conversations": []}));
}
```

`FIXTURE_KEY` is the fixed base64 key recorded beside the captured envelope in the fixture test module. Do not use a newly generated random value as the expectation.

- [ ] **Step 2: Add failing history/key/attachment tests**

Move the existing history tests and add:
- Linux key file mode/no-symlink and failure-without-plaintext tests.
- Windows DPAPI roundtrip and wrong-user/unavailable failure behavior that can be tested without another user.
- Attachment extension/UTF-8/NUL/count/size limits, symlink/reparse rejection, and before/after identity checks.
- Existing private-mode, corruption-preservation, retry, provider-binding, and credential-exclusion assertions.

- [ ] **Step 3: Run the new core tests red**

```bash
cargo test --locked -p xcast-core --features ai ai_history:: ai_key:: ai_attach:: -- --nocapture
```

If Cargo rejects multiple filters, run each module filter separately. Expected: FAIL because the modules do not exist.

- [ ] **Step 4: Move history and the compatible encryption primitive**

Move `History` and its data operations without the desktop view/list/action JSON functions. Replace the key type with `ai_key::Key` while retaining the exact domain strings, AAD tuple, envelope fields, and Keychain adapter semantics. Keep plaintext migration and corrupt-file non-overwrite behavior.

Use a uniquely named `create_new` temporary file plus rename for history saves, with `0600` on Unix and current-user protection on Windows. Do not serialize keys or credentials.

- [ ] **Step 5: Implement platform history keys**

Linux stores a random 32-byte key in `ai-history.key` using `create_new`, `0600`, and symlink rejection. Windows uses `CryptProtectData`/`CryptUnprotectData` with `CRYPTPROTECT_UI_FORBIDDEN`, bounded byte buffers, and explicit data-blob lifetime management. Any failure returns an error and prevents history writes.

- [ ] **Step 6: Implement granted text-file reads**

Check the extension allowlist before reading. Unix uses `O_NOFOLLOW`, regular-file checks, and before/after device/inode comparison. Windows uses `CreateFileW` with appropriate sharing and `FILE_FLAG_OPEN_REPARSE_POINT`, rejects reparse points, and compares volume serial/file index before and after. Read within the per-file/total limits, require UTF-8 without NUL, and return only a sanitized file name plus text.

- [ ] **Step 7: Run tests and commit**

```bash
cargo test --locked -p xcast-core --features ai
cargo test --locked -p xcast-core
```

Expected: all PASS. Commit:

```bash
git add crates/xcast-core/src crates/xcast-core/Cargo.toml Cargo.lock
git commit -m "feat: add portable encrypted AI history and attachments"
```

### Task 3: Preserve the macOS desktop adapter and behavior

**Files:**
- Create: `crates/xcast-desktop/src/ai_views.rs`
- Modify: `crates/xcast-desktop/src/main.rs`, `crypto.rs`, `saas.rs`, `Cargo.toml`
- Delete: `crates/xcast-desktop/src/local_ai.rs`, `ai_chat.rs`

**Interfaces:**
- Consumes: `xcast_core::ai`, `ai_history`, `ai_key`, and `ai_attach` from Tasks 1–2.
- Produces desktop `ai_views::{form, field, set_field, attach, documents, settings, view, list}` with the existing JSON contracts.

- [ ] **Step 1: Move desktop-only view and picker code**

Move form/field/attach, native `SessionFiles` document picking, and history view/list/actions into `ai_views`. Keep all existing labels, actions, and view shapes. `crypto::Key::local_history` becomes a thin adapter returning `ai_key::Key` with unchanged Keychain service/scope/account derivation and lock behavior.

- [ ] **Step 2: Update desktop references without changing behavior**

Enable `features = ["ai"]` on desktop’s core dependency. Update main/saas call sites to use `xcast_core::{ai, ai_history}` and `ai_views`. `ai::run` receives desktop labels from `i18n::text("Shared Sources")` and `i18n::text("Read-only Tool")`. Remove the old modules only after all references compile.

- [ ] **Step 3: Run desktop and full-workspace regression**

```bash
cargo test --locked -p xcast-desktop
cargo test --locked --workspace
cargo clippy --locked --workspace
```

Expected: the configured CI suite passes. Compare test names before/after: moved tests may change module paths, but no behavioral assertion may disappear. The known unrelated local `file_icon` baseline failure, if reproduced, is reported separately and never “fixed” by this migration.

- [ ] **Step 4: Commit the compatible desktop migration**

```bash
git add crates/xcast-desktop crates/xcast-core Cargo.lock
git commit -m "refactor: preserve macOS AI behavior on shared core"
```

### Task 4: Launcher provider CLI and configuration actions

**Files:**
- Modify: `crates/xcast-launcher/src/main.rs`, `lib.rs`, `Cargo.toml`

**Interfaces:**
- Consumes: core settings/models/documents/run/history from Tasks 1–2.
- Produces `xcast-launcher ai-provider init|models|ask [--tools] [ATTACHMENT ...]` and a helper for opening the local configuration without a request.

- [ ] **Step 1: Add failing CLI parsing tests**

Factor a pure parser that distinguishes `--list-apps` and the three AI forms. Test empty/unknown arguments, `--tools` placement, attachment paths with spaces, and that `init` contains no provider operation.

- [ ] **Step 2: Implement CLI dispatch before GUI claiming**

After `--list-apps`, dispatch `ai-provider` before single-instance claiming. `init` prints the config path; `models` prints JSON; `ask` reads at most 40,000 prompt bytes, loads only explicit attachment arguments, and streams through core `run` with injected English CLI labels. Return errors nonzero. GUI instance claiming remains unchanged for ordinary launches.

- [ ] **Step 3: Implement open-configuration without network**

`init` creates but never overwrites settings. The UI helper opens the containing file with Windows `explorer.exe` or Linux `xdg-open`, using direct arguments and a bounded background process. Do not open a browser URL or contact a provider.

- [ ] **Step 4: Test and commit**

```bash
cargo test --locked -p xcast-core -p xcast-launcher
cargo clippy --locked -p xcast-launcher --all-targets -- -D warnings
```

Use the Task 6 stub for actual CLI network acceptance. Commit:

```bash
git add crates/xcast-launcher Cargo.lock
git commit -m "feat: add cross-platform AI provider CLI"
```

### Task 5: Native launcher chat, attachments, streaming, and history UI

**Files:**
- Create: `crates/xcast-launcher/src/ai.rs`
- Modify: `crates/xcast-launcher/src/main.rs`, `lib.rs`, `Cargo.toml`

**Interfaces:**
- Produces `AiState`, `AiMode::{Setup, Chat, History}`, and methods for enter/send/stop/retry/follow-up/history/private/attachment actions.
- `AiState` owns history, settings, mode, prompt, attachments, tools, running generation, and the bounded streaming receiver.

- [ ] **Step 1: Add failing AI state tests**

Cover setup without requests, new provider conversation, send/append/retry/follow-up, stop invalidation, stale-chunk rejection, provider drift rejection, private-mode non-persistence, history delete/clear, and attachment preview bounds. Use temporary profiles and injected keys/stubs only.

- [ ] **Step 2: Implement the AI state and streaming lifecycle**

Use a bounded `sync_channel(32)` for streamed chunks and an atomic generation counter. `send` validates settings/conversation, calls `History::send`, and spawns core `run` with active/output callbacks. Stop or leaving chat increments generation and drops the receiver. Completion saves history unless private. Failed sends restore the pre-request message state.

- [ ] **Step 3: Add native picker and preview**

Use GPUI `prompt_for_paths` with multiple selection. Only returned paths go to `ai_attach::documents`. Show `D1: name (bytes)` and the first 240 characters, with remove-all. Tool permission defaults off and is an explicit toggle.

- [ ] **Step 4: Render setup/chat/history and wire the built-in entry**

Add `xcast:ai-commands` as an `EntryKind::Command`. Setup shows path/Open Configuration/Check Models. Chat shows the transcript, multiline prompt, attachments, tools, stop/retry/follow-up/history. History supports open/new/delete/clear/private. Escape steps back and stops active generation; Ctrl+Enter sends; composing input is not intercepted. Use plain text, not executable Markdown.

- [ ] **Step 5: Pump streaming without disturbing existing launcher state**

Use the existing GPUI background/foreground task pattern or the existing 100 ms timer to drain chunks. Do not reset root query, selection, icons, hotkeys, or single-instance activation. Window activation retains any current AI field focus just as it does for other forms.

- [ ] **Step 6: Test and commit**

```bash
cargo test --locked -p xcast-core -p xcast-launcher
cargo clippy --locked -p xcast-launcher --all-targets -- -D warnings
cargo build --locked --release -p xcast-launcher
```

Expected: all launcher/core checks PASS. Commit:

```bash
git add crates/xcast-launcher Cargo.lock
git commit -m "feat: add native cross-platform AI conversations"
```

### Task 6: Owned dual-protocol CLI and real-window acceptance

**Files:**
- Create: `scripts/acceptance/local-ai-launcher.py`
- Modify: `.github/workflows/desktop.yml` only if the existing Ubuntu image needs an additional acceptance invocation.

**Interfaces:**
- Consumes: final launcher CLI/UI from Tasks 4–5.
- Produces: one loopback-only acceptance runner for OpenAI and Anthropic.

- [ ] **Step 1: Implement the owned stub and request assertions**

Use `ThreadingHTTPServer(("127.0.0.1", 0))`. Assert OpenAI `/v1/chat/completions` Bearer authentication and Anthropic `/v1/messages` `x-api-key` plus `anthropic-version: 2023-06-01`; request bodies must not contain the fixture secret. Serve model listing, SSE text, a calculate tool round, and a controllable slow stream. Add a final check that no non-loopback connection was attempted.

- [ ] **Step 2: Verify CLI init/models/ask in isolated profiles**

For each protocol, create an isolated `XCAST_DATA_DIR`, run `ai-provider init`, assert Unix `0600` and no overwrite, write settings pointing to the stub, verify `models`, and run `ask --tools` with an explicit text attachment. Assert the answer, calculate result, request paths, authentication, and secret-free body. Exercise a slow stream and stop without waiting for provider-side work to finish.

- [ ] **Step 3: Verify the real Linux AI window**

Using Xvfb and the owned launcher window, open AI Commands, complete setup without an automatic request, choose an explicit attachment, enable tools, send, observe streamed output, stop the slow case, retry/follow up, open history, restart, and verify saved versus private behavior. Keep screenshot/pixel or native-text assertions tied to the actual owned window.

- [ ] **Step 4: Run both protocols and existing regressions**

```bash
python3 scripts/acceptance/local-ai-launcher.py target/release/xcast-launcher
xvfb-run -a python3 scripts/acceptance/cross-platform-linux.py target/release/xcast-launcher
xvfb-run -a python3 scripts/acceptance/single-instance-linux.py target/release/xcast-launcher
xvfb-run -a python3 scripts/acceptance/single-instance-linux.py --require-dbus target/release/xcast-launcher
```

Expected: all PASS on Ubuntu. Add the AI acceptance to desktop CI if it is not already invoked by an existing script. Windows CI runs non-GUI coverage; do not claim native Windows picker/desktop acceptance.

- [ ] **Step 5: Commit acceptance**

```bash
git add scripts/acceptance/local-ai-launcher.py .github/workflows/desktop.yml
git commit -m "test: accept local AI protocols and native conversations"
```

### Task 7: Documentation and final CI

**Files:**
- Modify: `docs/local-ai.md`, `docs/cross-platform.md`, `docs/compatibility.md`, `docs/remaining-tasks.md`
- Create: `docs/evidence/2026-11-13-cross-platform-ai/README.md`

- [ ] **Step 1: Document actual behavior and platform limits**

Document configuration, manual network actions, streaming/conversation/history behavior, attachments, tools, platform key protection, and CLI/UI commands. State the plain-text output boundary, private mode, provider drift, and actual native/provider limits. Update the feature matrix from AI “Not connected” to the delivered scope.

- [ ] **Step 2: Record exact evidence**

Record test counts by crate after the code moves, known-answer compatibility, platform key/attachment tests, dual-protocol stub results, real Linux UI coverage, existing icon/single-instance regressions, and final CI links. Preserve the unrelated local `file_icon` baseline result separately if encountered.

- [ ] **Step 3: Run final local verification**

```bash
cargo test --locked --workspace
cargo clippy --locked -p xcast-launcher --all-targets -- -D warnings
cargo build --locked --release -p xcast-launcher
git diff --check origin/main..HEAD
git status --short --branch
```

If the known local desktop baseline failure is present, report it exactly rather than claiming local full-workspace green; do not modify it in this project.

- [ ] **Step 4: Push and verify final workflows**

Push the authorized branch to both remotes, using per-command HTTP/1.1 only when needed. Wait for final Desktop Windows/Ubuntu and full macOS CI on the implementation commit. Record actual links, job results, and remaining native acceptance limits.

- [ ] **Step 5: Commit final documentation**

```bash
git add docs/local-ai.md docs/cross-platform.md docs/compatibility.md docs/remaining-tasks.md docs/evidence/2026-11-13-cross-platform-ai/README.md
git commit -m "docs: record cross-platform AI acceptance"
```
