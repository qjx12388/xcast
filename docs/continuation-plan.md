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

Local features and catalog browsing need no account. Private sync is manual and
requires `XCAST_SYNC_TOKEN`; sharing/SaaS use Keychain first with an environment
fallback. Background private sync, device/session management and end-to-end
encryption remain open product work. Hosted multi-tenant operation, public HTTPS,
email delivery and live Stripe/AI-provider operation remain outside this local
deployment acceptance.

## 3. Release checks

The accepted development bundle passes ad-hoc signature verification. It requires
this checkout and Node on PATH for extensions. The Docker server image was built
and verified in the running local stack. No desktop source changed in this
continuation, so the accepted bundle was reused.

[Production packaging](macos-release.md) exists, but Developer ID signing,
notarization, Gatekeeper distribution and clean-Mac execution are unverified and
deferred for local use. GitHub Actions has not run. Do not require an Apple
account to use the local app or service.

## 4. Documentation and evidence

The [domain continuation archive](evidence/2026-11-09-domain-completion/README.md)
retains the Raycast reference, XCast native observations/screenshots and sanitized
local-service results. README and self-hosting instructions distinguish Keychain
login from the private sync token requirement and document backup/restore.
Credentials, signing seeds, database dumps and runtime SQLite files are excluded.

Extensions remain untrusted: Node restrictions and host-mediated actions are the
permission boundary, not an OS sandbox guarantee. Registry signatures authenticate
metadata and do not certify code safety.
