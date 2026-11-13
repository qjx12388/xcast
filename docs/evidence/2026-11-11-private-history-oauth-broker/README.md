# AI history and host OAuth hardening

Implemented independent random Keychain-backed encryption for AI history, bounded atomic plaintext migration without a plaintext backup, persistent no-history mode, and clear-all. Key failures preserve existing data and never fall back to plaintext.

Docker extensions use `OAuth.HostClient` by default. The host retains codes/verifiers/tokens, enforces declared scopes/API origins/path prefixes/methods, validates and pins DNS addresses, blocks redirects and bounds bodies. Legacy token APIs require `oauth.raw-tokens` plus separate high-risk consent. Native Extension Authorizations supports local-first disconnect and durable revocation retry; refresh generation checks prevent stale writes restoring disconnected credentials. Credential/index and history-key creation locks span processes.

## Verification

- Workspace Rust tests: 329 passed (54 core, 267 desktop, 8 server).
- JavaScript bridge/runtime/scaffold: 266 passed.
- Standalone Release built and strict deep signature verification passed; signing is ad-hoc.
- [Release AI result](release-ai/result.json): native settings, streaming/follow-up/stop, encrypted restart history, persistent no-history mode, clear-all.
- [Release OAuth result](release-oauth/oauth-result.json): real Docker; native Deny/Allow; PKCE callback/exchange; 401 refresh; raw-token denial; origin/path/method/redirect/token-echo rejection; disconnect blocks calls; pending revocation survives restart; native retry revokes refresh and access tokens.
- See [verification.json](verification.json) for the final artifact and [install.json](install.json) for the running installed application.

An initial full-suite run blocked in `SecItemCopyMatching` / SecurityServer while a rebuilt test binary accessed the shared production OAuth inventory. Other Keychain tests queued behind that authorization. Unit tests now default to an isolated per-process random service; production service identity remains stable. The isolated full suite passed. No production credentials were deleted and Keychain ACLs were not broadened. React renderer deprecation/act warnings remain in test output.

## Trust and unchecked scope

This is internal implementation review and owned-fixture acceptance, not independent security certification or public-provider acceptance. Approved API providers receive credentials; literal echo filtering cannot prevent a malicious provider encoding a credential into its response. An extension can transmit API data it legitimately receives. Raw-token opt-in, copied tokens, same-user host compromise and requests already sent cannot be contained by disconnect.

No-history mode still sends prompts to the selected remote AI and keeps current-session messages in memory. Clear-all cannot erase provider records, prior backups or filesystem snapshots. Losing the independent Keychain key prevents history recovery. Providers without revocation support require website revocation. A successful owned-fixture HTTP response does not establish revocation behavior for a public provider. System DNS lookup precedes the HTTP timeout and is not bounded by it.

Physical keyboard/IME, human VoiceOver, clean-Mac installation, public-provider integration, Developer ID signing and notarization remain unverified. Docker and host-mediated permissions are the actual extension boundary; arbitrary extensions are untrusted and these changes do not establish an absolute OS sandbox guarantee. Local tools remain usable without an account.
