# Search settings, AI conversations, recovery export and Docker OAuth

This pass delivers saved Spotlight search roots/diagnostics, streaming AI with
bounded local conversation history and follow-up/stop/delete/restart, native and
CLI recovery-key file export, and manifest-declared host OAuth for Docker extensions.
See [compatibility](../../compatibility.md) for limits and the
[Docker authoring guide](../../docker-extensions.md#declared-host-oauth) for declarations.

## Verification

- `cargo test --workspace`: 326 passed (54 core, 264 desktop, 8 server).
  A final desktop rerun after the AX dropdown-label fix passed all 264.
- Bridge/runtime/scaffold JavaScript suites: 265 passed.
- Real Docker matrix: all six groups passed, including seven dispatches,
  five undeclared-call denials, conflicting image, port-zero rejection,
  missing-shell recovery and cross-process lock serialization.
- `scripts/bundle-macos.sh --release --standalone`: passed; strict ad-hoc
  signature verification passed.
- `scripts/acceptance/config-ai.py` ran against that final standalone release.
  [Result](result.json) covers saved root reset, SSE streaming, follow-up context,
  discarding late chunks after Stop, restart recovery, deletion and readable team
  labels. JSON/PNG captures record the owned native window.
- `scripts/acceptance/docker-oauth.py` ran against the same release and an actual
  read-only Docker container with a disposable loopback OAuth provider.
  [Result](oauth-result.json) covers native Deny then Allow, no provider requests
  on denial, browser PKCE callback/exchange, actual Keychain set/get/remove,
  refresh and best-effort provider revocation. Fixture credentials are random and
  omitted from evidence. Owned containers/images and scoped Keychain items are cleaned.

[Verification summary](verification.json) records counts and executable SHA.
[Installation](install.json) records the running local bundle after replacement.

## Timing and accessibility corrections

Explicit action dispatch now uses the requested action index, fixing callers
whose requested index differs from the highlighted action. AX dropdown values
expose option titles instead of internal IDs. The AI fixture waits for observed
query/selection and completed streaming before its next action; production
stale-scene rejection remains enabled. Earlier failures in this fixture were
selection/stream-completion synchronization failures, and are not reported as
successful runs. Initial OAuth fixture attempts could not read the child NSAlert
through AX. It now waits for modal layout and, when AX is unavailable, uses a
visually calibrated mouse click on only its owned window. Screenshot geometry is
checked before clicking; a changed display/layout requires recalibration. The
successful run used that fallback and sent no synthetic keyboard events.

## Limits

Native directory selection and the recovery-key Save panel were not driven in
this pass; file validation/export safety has package tests. Public OAuth/AI
providers, production cloud deployment and sustained ecosystem operations remain
unverified. Physical keyboard/IME, human VoiceOver, a clean Mac and notarization
remain open. This is scoped completion, not full Raycast parity.

AI conversation history is plaintext (0600), outside private-sync encryption;
only the selected conversation is sent to its original server/team. Approved
OAuth tokens are shared with the extension runtime. Keychain namespaces isolate
runtime credentials, extension IDs and declarations; changing those identities
can leave old scoped items. Cancellation cannot recall already-sent HTTP
requests; revocation is best effort. Local features remain usable without an account.
