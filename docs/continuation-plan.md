# XCast continuation status — 2026-11-09

The current delivery target is a local Mac app backed by a **local Docker
service**. Work proceeds in domain order: compatibility, local service, release
checks, then documentation. Delivery is through local commits; no push, GitHub
Actions run or remote deployment has been performed. This replaces the obsolete
pre-git roadmap. The [compatibility summary](compatibility.md) is authoritative;
dated evidence limits each acceptance claim.

## 1. Compatibility

The signed Extension Store and native online/offline management are implemented
and accepted. Team sharing and cooperative revocation cleanup are implemented;
the [latest implementation delivery](evidence/2026-11-09-sharing-revocation/README.md)
records 217 workspace tests, Docker acceptance and serial native acceptance.

Separator-only MenuBarExtra sections now have actual Raycast comparison and
native XCast acceptance, preserving leading, trailing and adjacent separators.
No production behavior change was needed. The
[remaining Phase B acceptance](phase-b-deferred-2026-11-08.md) stays deferred:
full visual combinations/materials, real native non-UTF-8 filesystem operations,
arbitrary display/Space configurations, cross-version behavior and physical
trackpad reliability. Current samples do not close these broader requirements.

## 2. Local service

Compose project `xcast` is running with the API on `http://127.0.0.1:8787`,
PostgreSQL on `127.0.0.1:5432`, persistent volume `xcast_postgres_data`, stable
registry signing seed and `restart: unless-stopped` for both services.
[Local acceptance](evidence/2026-11-09-domain-completion/README.md) passed
authenticated sharing, a two-desktop private-sync round trip, signed catalog
verification, restart persistence and backup restoration in a separate database.
Only disposable fixture accounts were used and removed. Provision a real account
when needed, following [self-hosting](self-hosting.md).

Local features and catalog browsing need no account. Private sync now uses
Keychain-first authentication with missing-item-only environment fallback.
**Private Sync** offers a manual run and persisted, default-off background sync
while XCast is open. It checks one minute after each completion/failure. Logout
disables future automatic runs. Account-ID binding permits new tokens for the
same account; legacy token binding upgrades conservatively. Atomic conflict/cursor
merges and cross-process exclusion protect concurrent edits.
The [sync-security delivery](evidence/2026-11-09-sync-security/README.md) supersedes
the earlier locked-console gate with native controls and screenshots, including
the real one-minute retry, disabled interval and enabled restart.

Opt-in E2EE now encrypts synced private contents and original IDs, including
atomic migration and recovery-key import. Named expiring login sessions support
rename, individual/all-other revocation and remote logout. Keys stay in Keychain;
local SQLite, sharing and AI are outside E2EE. Recovery backup is essential;
there is no disable or key rotation control.
Hosted multi-tenant operation, public HTTPS,
email delivery and live Stripe/AI-provider operation remain outside this local
deployment acceptance.

## 3. Release checks

The accepted development bundle passes ad-hoc signature verification. It requires
this checkout and Node on PATH for extensions. The Docker server image was built
and verified in the running local stack. The private-sync phase rebuilt the
development bundle and passed all 230 workspace tests; the unchanged bridge
suite passed 250/250.

[Production packaging](macos-release.md) exists, but Developer ID signing,
notarization, Gatekeeper distribution and clean-Mac execution are unverified and
deferred for local use. GitHub Actions has not run. Do not require an Apple
account to use the local app or service.

## 4. Documentation and evidence

The [domain continuation archive](evidence/2026-11-09-domain-completion/README.md)
retains the Raycast reference, XCast native observations/screenshots and sanitized
local-service results. The [private-sync evidence](evidence/2026-11-09-private-sync/README.md)
records the preceding checks; [sync-security evidence](evidence/2026-11-09-sync-security/README.md)
records the current checks. README and self-hosting instructions describe
Keychain-first sync, opt-in controls, legacy account binding and backup/restore.
Credentials, signing seeds, database dumps and runtime SQLite files are excluded.

Extensions remain untrusted: Node restrictions and host-mediated actions are the
permission boundary, not an OS sandbox guarantee. Registry signatures authenticate
metadata and do not certify code safety.
