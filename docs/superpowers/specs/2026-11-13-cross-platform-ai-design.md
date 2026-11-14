# Cross-platform local AI conversations

Date: 2026-11-13
Status: Approved design, pending implementation

## Goal

Bring the existing account-free local AI commands to Windows and Linux
`xcast-launcher`, including OpenAI Chat Completions and Anthropic Messages
streaming, attachments, bounded local tools, encrypted optional history, and a
native conversation UI. Users configure protocol, base URL, model, and API key
locally. No real OpenAI/Anthropic access is part of development or acceptance.

This is the third desktop project after single-instance activation and native
application icons. It does not add hosted AI, public operations, mobile UI, or
provider-specific proprietary capabilities.

## Architecture

Add an explicit `ai` feature to `xcast-core`. It contains protocol handling,
conversation state, encryption, attachment validation, retrieval, and tool
execution. The feature is disabled for `xcast-server`; only desktop clients opt
in, so the server does not accidentally acquire the blocking HTTP/provider stack.

The existing macOS `xcast-desktop` retains its GPUI/JSON views, native picker,
and Keychain adapter while calling the shared implementation. Existing behavior
tests move with the code or remain as desktop adapter tests; no assertion is
removed to make the migration easier.

The launcher adds a native AI state machine and `ai-provider init/models/ask`
CLI. It connects directly to the user-configured provider. The account/team
server path is not used.

### Shared protocol and conversations

Move the existing portable logic into focused core modules:

- `ai`: settings, origin validation, bounded client, model listing, OpenAI and
  Anthropic request conversion, bounded SSE parsing, prompt construction,
  document retrieval, tool schema/dispatch, and the bounded generation loop.
- `ai_history`: messages, conversations, persistence, private mode, provider
  binding, retry/append, and corruption-preserving load/save.
- `ai_key`: the existing CHACHA20_POLY1305 key/envelope implementation and
  platform history-key protection.
- `ai_attach`: explicit-path text reading, format/size validation, and file
  identity checks.

Desktop-only form/view rendering and the existing extension-session picker stay
in `xcast-desktop`. Internationalized labels are injected into shared generation
rather than making core depend on the desktop i18n catalog.

### Launcher UI

Add an `AI Commands` built-in entry. The AI state has setup, chat, and history
modes and owns the current history, provider settings, prompt, attachments,
model options, running generation, and streaming channel.

- Setup shows the settings path, **Open Configuration**, and **Check Models**.
  Opening/creating a configuration performs no request. Model checking is manual.
- Chat provides a multiline prompt, attachment picker/preview, an explicit tools
  toggle, streaming plain-text output, stop, retry, and follow-up.
- History opens/deletes/clears conversations and exposes **Do not save history**.
  Private mode keeps new conversations in memory while retaining existing saved
  history until explicit deletion.
- Escape or leaving chat invalidates the active generation. Late chunks are
  discarded. Retry replaces the previous turn instead of duplicating context.
- Changing protocol, base URL, or model requires a new conversation; an old
  conversation cannot silently move to another provider.
- Output and attachments are untrusted plain text. Rich Markdown, audio, images,
  provider-specific thinking blocks, and arbitrary tool execution are excluded.

## Provider and credential boundary

The configuration remains a small user-editable JSON document with `protocol`,
`base_url`, `model`, and `api_key`. It has the existing 16 KiB bound, rejects
symlinks, uses `0600` on Unix, and stays inside the current-user profile with
the platform's current-user access control on Windows. There is no default
server or model and no startup request.

Only HTTPS and loopback HTTP origins are accepted. URLs cannot contain embedded
credentials, query strings, or fragments. The client does not use environment
proxies or follow redirects. OpenAI uses Bearer authentication; Anthropic uses
`x-api-key` and `anthropic-version: 2023-06-01`. The key is never copied into
history, attachments, UI, or logs.

## History encryption and compatibility

The existing key/envelope format and authenticated context strings remain
byte-compatible with macOS. A fixed known-answer envelope test proves that a
pre-migration history record still decrypts after the code move.

Platform key providers are small adapters around the same core key:

- macOS continues using the existing Keychain scope and account derivation.
- Linux creates `ai-history.key` with `create_new`, mode `0600`, and symlink
  rejection. Failure does not produce plaintext history.
- Windows protects the random key with DPAPI using `CRYPTPROTECT_UI_FORBIDDEN`.
  The protected file may be stored in the profile, but an unreadable or failed
  DPAPI operation blocks history writes rather than weakening protection.

Private mode, corruption preservation, bounded history, and explicit clearing
retain their current semantics. API keys are never serialized into history.

## Attachments and tools

Only paths returned by the current native picker or explicit CLI arguments are
read. Accept up to eight UTF-8 text files with the existing extension allowlist,
256 KiB per file, and 1 MiB total. Reject directories, binaries, NUL-containing
text, and symlink/reparse-point substitution.

Unix opens with no-follow semantics and verifies the file identity before and
after reading. Windows uses a file handle, rejects reparse points, and compares
volume/file identifiers before and after reading. Path-only time-of-check/use
acceptance is not sufficient.

Retrieval divides text into 16-line chunks and shares at most six keyword/CJK
matches of at most 1,800 characters each. Only file names and matching excerpts
are sent, not absolute paths. Source labels are not verified factual citations.

Tools default to off. Only `calculate` and `search_documents` are available:
calculator uses the existing core calculator, and document search reads only the
session's explicitly supplied in-memory attachments. Unknown tools/fields and
oversized arguments are rejected. There is no shell, arbitrary file, network, or
write tool. Generation is limited to four model rounds, six tool calls, 32 KiB
per tool result, 45,000 output bytes, and 180 seconds overall.

## Error handling and streaming

Provider, configuration, attachment, key, and history errors appear in the AI
view without exposing credentials. Invalid settings block sending. A stopped
request prevents subsequent UI updates, while a blocking network call may finish
in the background before process cleanup. Retrying restores the prior message
state on setup failure. A failed save never overwrites a known-corrupt history
file.

## Verification

### Shared and macOS tests

Run the moved protocol/history tests on all desktop targets: both SSE formats,
request conversion, authentication headers, bounded/truncated replies, tool
limits, private mode, corruption preservation, and credential exclusion. Add the
known-answer history compatibility test, Linux key permission/symlink tests,
Windows DPAPI roundtrip, and attachment identity/limit tests.

Existing macOS adapter tests must continue to cover picker authorization, UI
forms, conversations, and history actions. Total behavior coverage must not be
reduced by moving tests between crates.

### Owned local stub

Add `scripts/acceptance/local-ai-launcher.py`. A `ThreadingHTTPServer` bound to
an ephemeral loopback port serves both protocols, checks authentication headers,
and verifies that request bodies do not contain the fixture secret. It provides
model listing, streamed replies, and a controllable slow response for stop
behavior. No external provider is contacted.

With an isolated `XCAST_DATA_DIR`, verify CLI configuration creation, model
listing, and both ask protocols. On Linux, use the real X11 harness to open AI
Commands, attach an explicitly selected text file, enable tools, send, observe
streamed text, stop, retry/follow up, restart, and exercise private history.
Windows CI runs non-GUI tests; real Windows picker/desktop behavior remains a
separate native acceptance item.

### Delivery checks

Run core/launcher/desktop tests, strict launcher clippy, release builds, and the
final Windows/Ubuntu/macOS CI workflows. Update `docs/local-ai.md`,
`docs/cross-platform.md`, `docs/compatibility.md`, `docs/remaining-tasks.md`, and
dated evidence with actual results and remaining native/provider limits.

## Explicit limits

- No real provider compatibility claim is made from stub acceptance.
- No real Windows desktop/picker, Wayland, physical keyboard/IME, assistive
  technology, clean-machine, or signing acceptance is implied.
- No hosted account/team AI, public deployment, mobile UI, rich Markdown,
  multimodal input, or arbitrary provider-specific feature is included.
