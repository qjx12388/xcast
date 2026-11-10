# Local sync controls, E2EE and device sessions — 2026-11-09

Local delivery on macOS with the existing Docker Compose project `xcast` and API
`http://127.0.0.1:8787`. This closes the previous locked-console gate for Private
Sync controls and screenshots. No remote deployment or push was performed.

## Verified behavior

The [Private Sync result](private-sync-result.json) covers Keychain authentication,
account binding, offline retention, cross-process exclusion and native controls.
Native acceptance observed a default-off launch without requests, a real
**60.254-second** retry, recovery, a full disabled interval and enabled restart.

The [security result](sync-security-result.json) covers atomic stale-upgrade
rejection, encrypted contents and opaque identifiers, rejection of plaintext
writes/deletes after upgrade, recovery with retained edits, encrypted
create/edit/delete/conflicts, interrupted migration and downgrade rejection.
Session checks cover naming, current login, expiry, account isolation,
individual/all-other revocation and logout disabling automatic sync.

The [native security result](native-security-result.json) covers enable
confirmation, verified key ID, masked recovery import and sync, session rename,
refresh, individual/all-other revoke and logout. Revocation screenshots wait
for the API result and corresponding native rows; matching an already revoked
row alone is insufficient.

## Screenshots

| Native state | Evidence |
| --- | --- |
| Default-off Private Sync | [Screenshot](sync-default-disabled.png) |
| Automatic offline recovery | [Screenshot](sync-automatic-recovery.png) |
| Disabled after recovery | [Screenshot](sync-disabled.png) |
| Enabled restart | [Screenshot](sync-enabled-restart.png) |
| E2EE enabled and local key verified | [Screenshot](encryption-enabled.png) |
| Masked recovery input | [Screenshot](masked-recovery-key.png) |
| Imported recovery key verified | [Screenshot](imported-key-id.png) |
| Renamed login | [Screenshot](renamed-session.png) |
| Individual session revoked | [Screenshot](revoked-session.png) |
| All other sessions revoked | [Screenshot](revoked-others.png) |
| Logged out | [Screenshot](logged-out.png) |

## Checks and reproduction

```sh
cargo test --workspace --no-fail-fast
npm --prefix extensions/bridge test
scripts/bundle-macos.sh
codesign --verify --deep --strict target/debug/bundle/XCast.app
docker compose up -d --build server
python3 scripts/acceptance/private-sync.py --output /tmp/xcast-private-sync-verified --native
python3 scripts/acceptance/sync-security.py --output /tmp/xcast-sync-security-final2 --native
cargo clippy --workspace --all-targets
git diff --check
```

Workspace tests: **230 passed** (43 core, 182 desktop, 5 server). The unchanged
bridge suite: **250 passed**, zero failed/skipped. The development macOS bundle
built and passed ad-hoc signature verification. The local Docker image rebuilt
with migration `005_sync_security.sql`; the API and PostgreSQL remain healthy.
Ordinary Clippy completed with warnings. Strict `-D warnings` fails on repository
warnings, including Objective-C macro cfg checks, dead code and style diagnostics;
this delivery does not claim a warning-free workspace.

Accepted desktop executable SHA-256:
`86d5b41116f30e35e90ccd71a1d7d7097d3492d06d9821a900545b6136378513`.

Acceptance uses disposable accounts, temporary desktop directories and separate
Keychain services. Owned fixtures were removed and the account count returned to
its initial value of zero. Screenshots capture only the owned XCast window.
This archive excludes recovery keys, tokens, database files, request bodies and
private backups. GUI checks ran serially with an unlocked-console preflight.

## Boundaries and remaining work

E2EE is opt-in and one-way, using ChaCha20-Poly1305 with separate HMAC-derived
content and identity keys. The random recovery key stays in Keychain and can be
explicitly exported. Import verifies the key before storage/rebase. The atomic
upgrade requires a complete unchanged snapshot and has a 64 MiB request limit.
It fails without partial migration when the limit or snapshot check fails.

Local SQLite, sharing and AI are outside E2EE. Account/collection metadata,
ciphertext sizes, timing and deletion flags remain visible to the server. Older
backups/WAL can retain pre-upgrade plaintext. Lost recovery keys cannot be
recovered by password reset. Key rotation/disable are absent, and export currently
requires server authentication. The native settings screen reports the local
key pin; a sync checks remote configuration.

Sessions represent logins rather than attested hardware. Revocation blocks
future authentication but cannot erase downloaded data/keys or cancel requests
already authorized. Keychain does not isolate keys from malicious same-user
desktop code. Extensions remain untrusted; host-mediated access and Node
restrictions do not constitute an OS sandbox.

Developer ID signing, notarization, clean-Mac distribution, public HTTPS, hosted
operation and live email/Stripe/AI providers remain unverified. Broader deferred
Raycast comparisons remain in [the Phase B ledger](../../phase-b-deferred-2026-11-08.md).
