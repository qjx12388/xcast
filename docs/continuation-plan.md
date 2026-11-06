# XCast → complete Raycast replication: continuation roadmap

## Context

XCast (`/Users/corrin/codexProjects/xcast`) is a Rust/GPUI Raycast-clone launcher for macOS, already deep into a multi-session "fully replicate Raycast, with a real SaaS mechanism" effort. This is **not a greenfield plan** — it is the next increment of a project that has already shipped an enormous amount of verified work, and the job here is to sequence what's honestly left, not to re-litigate what's done.

Verified directly in this session (not just taken from docs) before writing this plan:
- **No git repository exists** (`git status` fails; confirmed by the environment too). `.gitignore`/`LICENSE` exist but were never committed. `.github/workflows/ci.yml` exists (test + clippy + bridge npm test) but **has never run** — there's no remote for GitHub Actions to trigger on.
- **Extension Store: zero code anywhere.** Grepped `xcast-server/src` for store/publish/marketplace/license — no matches. `extension.rs`'s `register()` only loads a local directory via `extension-add DIRECTORY`. No package format, registry, versioning, signature verification, or discovery UI exists.
- **Release signing is ad-hoc only.** `scripts/bundle-macos.sh` runs `codesign --sign -` (literally "sign with nothing"), with a comment: "distribution/notarization belongs to Phase D." `packaging/macos/` contains only `Info.plist` — no entitlements, no notarization tooling, no auto-update dependency anywhere in `Cargo.toml`.
- **SaaS client is more done than the oldest status table claims.** A stale row in `docs/compatibility.md` says "tokens are not saved by the client," but `crates/xcast-desktop/src/session.rs` actually stores the SaaS bearer token in the macOS Keychain (`dev.xcast.xcast.saas` service), and `main.rs` has a full native login/register/forgot/reset/Teams/Billing/AI UI (the `xcastSaas` view family) with real isolated-window acceptance recorded in `docs/compatibility.md`. This is a good example of the project's own warning: don't trust an old table row over the dated log.
- **Background sync and device identity are genuinely still absent** (not stale claims — grepped and confirmed): `sync.rs` has only a 15s HTTP timeout, no recurring timer; `"sync"` is still a one-shot CLI branch in `main.rs`; there is no "device" concept anywhere in server or desktop code.

Decisions already settled in earlier sessions (do not re-open): macOS-only for now; the SaaS mechanism is meant to become a genuine hosted multi-tenant product, not just self-hostable; OAuth uses XCast's own registered client/redirect identity, never Raycast's; Script Commands get their own, stricter, opt-in-metadata sandbox distinct from the extension sandbox. The authoritative current-state sources, in priority order, are `docs/sdk-contract-matrix.md`, `docs/sdk-gap-audit-2026-11-05.md` (top section + "Remaining compatibility gaps"), and `docs/compatibility.md`'s top summary plus its most recent dated entries (the file is append-only; later entries win).

Two decisions made by the user for this plan specifically:
1. **Initialize git now**, as the first concrete step — not deferred to Phase D.
2. **Keep the strict original phase order**: finish the remaining Phase B (SDK/extension compatibility) gaps completely, *then* the Extension Store, *then* Phase C (SaaS production hardening), *then* Phase D (release readiness). No reordering toward Store-first or SaaS-first even though both are tempting shortcuts given how much groundwork already exists.

The goal of this document is to be the next actionable handoff: concrete enough to execute immediately, honest about what's genuinely open vs. already done, and structured so a future session (or a future context-compacted continuation of this one) can pick it up without re-deriving any of the above.

---

## Phase 0 — Version control and CI (do this first)

1. `git init`, review `.gitignore` covers `target/`, `.env`, and the SQLite data dir pattern (it predates the repo so verify rather than assume), then one initial commit of the current tree.
2. This alone does **not** make `.github/workflows/ci.yml` run — that needs a pushed remote. Creating/choosing the GitHub remote (visibility, org vs personal) is a separate small decision; ask the user at execution time rather than assuming a destination. Don't force-push or touch any existing remote without asking.
3. **Establish a permanent evidence archive.** Every historical handoff in this project has flagged the same unresolved problem: acceptance screenshots/logs live only under `/tmp` or `/private/tmp` and are not durable. Once git exists, adopt `docs/evidence/<date>-<slug>/` (committed, not gitignored) as the archive location referenced by new `docs/compatibility.md` entries going forward. Don't try to retroactively rescue old `/tmp` artifacts that may already be gone — just stop the bleeding for new work.
4. From here on, a commit (with a message following the existing `docs/compatibility.md`-dated-entry discipline) replaces the `$TMPDIR` handoff-doc pattern as the primary continuity mechanism. Only write a fresh `$TMPDIR` handoff doc for genuinely mid-flight, unapproved, or interrupted state — mirroring how the two prior handoff docs in this project were both written at exactly those moments.

---

## Phase B-finish — close the remaining named SDK/compatibility gaps

This is bounded, enumerable work continuing the exact existing pattern (bridge/host test → real isolated macOS window acceptance with screenshot → dated `docs/compatibility.md` entry distinguishing name-coverage vs. behavior vs. native acceptance). Pulled directly from `docs/sdk-gap-audit-2026-11-05.md`'s "Remaining compatibility gaps" and `docs/sdk-contract-matrix.md`'s closing "明确保持 pending 的边界" list — re-verify each against current code at the start of its own work item rather than trusting this list blindly, consistent with this project's own discipline.

**Group 1 — visual/pixel parity only (protocol and focused native acceptance already pass; only full visual-combination evidence is missing):**
- Metadata: complete native typography/hit-target/combination visuals.
- MenuBarExtra: complete native visual parity (template-image property observation itself is now closed, per the 2026-11-06 entry).
- ActionPanel: complete visual parity across all submenu/scroll states.
- DatePicker: complete visual parity — also worth a product decision here, not just polish: Raycast's DatePicker likely has (or XCast could add) a real calendar popup instead of the current text-field-only implementation; flag this to the user rather than silently deciding it's out of scope.
- Grid/List: remaining pixel-combination cases beyond the already-accepted representative layouts.

**Group 2 — genuinely untested paths (not just "needs a screenshot"):**
- Cross-Space window movement: `getDesktops()`/`setWindowBounds` fall back to screen-based behavior without private Space symbols, and real multi-Space visual acceptance has never been run. Needs an actual multi-desktop test session, not just more unit tests.
- `BrowserExtension`: `browser-install` already installs the native-messaging host manifest for Chrome, Chromium, Edge, Brave, Vivaldi, and Arc, but only Chrome has a live-session acceptance run. Exercise real sessions in at least one more browser family to validate the Chromium-compatible protocol claim, not just manifest installation.
- Window Management: fullscreen-via-Accessibility and multi-display behavior beyond the single-screen case already accepted.
- Quick Look: cleanup after forced host termination (vs. normal session exit) is explicitly untested.
- Non-UTF-8 byte-path support in the JSON bridge: currently a documented hard limitation. Decide whether this gets fixed (binary-safe path encoding end to end) or is formally accepted as a permanent, documented boundary — don't leave it ambiguous.

**Group 3 — re-verify before trusting:**
- Full manifest schema completeness (background refresh scheduling is now actually implemented per a 2026-11-05 dated entry, contradicting an older plan's assumption it was still open — re-read `docs/compatibility.md`'s Manifest row and the actual validation code before scoping any further manifest work, since this area has already seen more churn than the gap-audit doc's phrasing suggests).

---

## Phase B3 — Extension Store

Design grounded in direct reads of `extension.rs`/`main.rs`/`saas.rs`/migrations (not guesses). Guiding bias: reuse existing machinery everywhere the shape already fits — this codebase already has every primitive a store needs except packaging/signing.

**1. Package/manifest format.** No change to the existing `package.json` manifest `register()` (`extension.rs:246`) already validates — a store-installed extension is just that directory, nothing more. New is a **wrapper manifest** the registry publishes per version (`name`, `publisher_account_id`, `version`, `sha256`, `size_bytes`, `min_xcast_version`, `tarball_path`), one level above the extension's own manifest. The tarball is a plain gzipped tar of the extension directory (already-built `dist/` included — same shape `extension-add` expects today).

**2. Registry data model (`xcast-server`).** New `migrations/003_store.sql`, same additive `CREATE TABLE IF NOT EXISTS` style as `001`/`002`: `store_extensions(id, name unique, publisher_account_id → accounts, created_at)` (name claimed first-come, npm/crates.io-style namespace) and `store_versions(extension_id, version, sha256, size_bytes, tarball bytea, manifest jsonb, yanked bool, published_at, pk(extension_id, version))` — versions are immutable, only `yanked` can change. Tarballs live in Postgres `bytea` with a size cap (propose 20 MiB, matching this codebase's existing "cap everything" convention) rather than adding a blob-storage dependency; an external `tarball_url` escape hatch is deliberately **not** built now (YAGNI — revisit only if real packages exceed the cap). New `store.rs` mirrors `saas.rs`'s handler shape: `GET /v1/store/extensions?q=` and `GET /v1/store/index` are public/no-auth (discovery must work pre-sign-in); `GET .../tarball` is public unless gated by §6; `POST .../versions` is authenticated via the existing `account_id(&headers,&db)` convention, hashes server-side (never trusts a client-supplied hash), and enforces the namespace-claim + version-immutability rules.

**3. Versioning / channels.** Plain semver (new `semver` dependency). Deliberately **no separate channel concept** in the data model — a channel is just "which registry index URL you point at," so self-hosted-first already gives this for free via a `XCAST_STORE_REGISTRY_URL` env var (same convention as `XCAST_SYNC_URL`), with zero new server logic.

**4. Trust model — the part that must not weaken the sandbox.** Two independent layers: (a) the registry signs its index JSON with ed25519 (new `ed25519-dalek` dependency); the client ships a pinned trusted public key for the default hosted registry and accepts additional keys via local config for self-hosted ones; the pure verify-function (bytes in, bool out) belongs in `xcast-core` next to `search`/`parse_arguments`. (b) `extension-install` re-hashes the downloaded tarball and compares against the already-verified index entry's `sha256` before touching disk — catches a compromised tarball host even if the index itself was fine. Only after checksum match: extract into a quarantine temp dir with the same tar-slip/symlink-escape guard already decided for Script Commands (A5), then call the **unmodified** `extension::register()` on that directory. This is the key invariant: from `sandbox-exec`'s perspective, a store-installed extension is byte-identical to one the user `extension-add`-ed by hand. No new trust is minted anywhere in `extension.rs`. Before the install confirmation, surface the manifest's declared commands/tools to the user (reusing the existing `confirmAlert`/Tool-confirmation pattern already used elsewhere for "untrusted thing about to do X") rather than installing silently.

**5. Desktop client: CLI + GPUI.** CLI additions in the existing `match command` dispatch style: `extension-search QUERY`, `extension-install NAME[@VERSION] [--registry URL]` (runs the fetch→verify→extract→register pipeline above), `extension-update [NAME]` (installs into a **new** versioned directory and only prunes the old one via `replace_extension_entries(&old_prefix, &[])` — confirmed by reading `xcast-core/src/lib.rs` that an empty slice fully prunes a prefix — *after* the new version registers successfully, so a bad update can't brick a working extension mid-swap), `extension-remove NAME`. New local catalog `{data}/store-installed.json` (same tempfile+rename+0600 atomic-write pattern already used by `mcp_write_registry`) tracks store-managed vs. manually-added extensions. GPUI: new `Mode::ExtensionStore { query, results, selected }`, structurally identical to `Mode::FileSearch` — background thread does the registry HTTP call over the same `mpsc::channel` + `cx.spawn` polling convention, reachable as a normal searchable root command ("Browse Extension Store") alongside MCP Servers/Clipboard History/File Search.

**6. Sandbox and entitlement interaction.** Sandbox: zero changes to `extension.rs`'s spawn/profile code (see §4's invariant). Phase D's planned security review should add store-install-time attacks (malicious tarball, index downgrade/rollback, namespace squatting) as a fourth reviewed surface alongside Node extensions, Script Commands and the store itself. **Entitlements are an open product decision, not resolved here**: either (a) store access as a flat team feature flag on the existing `saas.rs` entitlements JSON (cheapest), or (b) real per-extension licensing via a new `store_licenses` table checked at install/launch, reusing per-team Stripe Checkout the same way team billing already works. The technical hook point is identical either way (gate the tarball route and/or `extension-install`); which model to build changes what publishers can expect to earn, so ask the user when S6 (below) starts rather than defaulting silently.

**7. Build order** (same granularity as Phase A's A1–A7, each closing with a `docs/compatibility.md` entry):
- **S1** — wrapper-manifest schema + the ed25519 index-verify function in `xcast-core` (pure, unit-testable: valid/tampered/wrong-key cases, no network).
- **S2** — registry read path: `003_store.sql`, `store.rs` read routes, hand-seeded data, axum handler tests matching `saas.rs`'s existing test style.
- **S3** — publish path: server-side hashing, namespace-claim enforcement, size cap, immutability/yank; tests cover re-publish rejection and cross-account namespace theft.
- **S4** — install/update/remove on the desktop (the security-critical milestone): tests proving a bad signature, a tampered tarball, and a tar-slip path are each rejected, plus one real local-registry end-to-end run (install → appears in search → update → remove) with a dated `docs/compatibility.md` entry.
- **S5** — `Mode::ExtensionStore` GPUI discovery, with real macOS window acceptance (search → install → entry appears in root search) following the same screenshot-and-dated-entry convention as every other native acceptance in this project.
- **S6** — the entitlement hook from §6, only after the product decision is made; until then S1–S5 ship with every registry extension free/public, since that subset has no open monetization question.

New dependencies this needs: `semver`, `ed25519-dalek`, `tar`, `flate2` — all small, no transitive bloat, no OpenSSL. Exact version pins are a two-minute check at S1, not a design blocker.

Settled constraints this design honors throughout: macOS-only; never more trust than today's local `extension-add`; self-hosted-first (no single centralized always-on service required).

---

## Phase C-finish — SaaS production readiness

Most of this phase's **client and server code already exists** (login/register/reset UI with Keychain session persistence, Teams CRUD UI, Billing checkout/portal UI, AI chat UI, Stripe webhook idempotency/replay handling, Argon2 auth with lockout) — confirmed natively accepted against isolated test data and loopback/local stubs. What's left is a mix of a few genuinely-missing client features and, mostly, turning "passes against a local stub" into "runs as a real hosted product":

- **Background sync** (confirmed absent): replace the one-shot `cargo run -p xcast-desktop -- sync` CLI invocation with a recurring task inside the existing GPUI event loop (a `tokio` interval, not a new Swift helper — this one's pure async Rust), with visible last-synced-at/status in the launcher UI.
- **Device identity + multi-device management** (confirmed absent): generate and persist a per-install device ID; add a device label column to `api_tokens` server-side (additive migration — the table already supports per-token revocation); build a list/revoke screen client-side reusing the existing `xcastSaas` native-UI pattern in `main.rs`.
- **Multi-tenant operational hardening**: per-tenant rate limiting beyond the existing AI quota; wire the already-present `tracing` dependency to real metrics/alerting instead of just logs; an explicit (documented, not assumed) single-region decision; the data-retention/portability policy `docs/roadmap.md` already calls for before onboarding paying customers.
- **Production deployment** (the largest remaining lift here, and mostly non-code): real Stripe production keys with a publicly reachable webhook endpoint; a real transactional email provider swapped in for the current local mail stub (the registration/verification/reset *logic* is already implemented and tested — this is purely a provider-integration swap); real AI provider credentials/contract; a deployed XCast OAuth HTTPS relay actually registered with each supported provider preset (Asana, GitHub, Google, Jira, Linear, Slack, Zoom); TLS + a real domain for `xcast-server`; basic monitoring/on-call.
- Flag explicitly to the user when this phase starts: several of these items (Stripe production approval, each OAuth provider's app-registration review) have external lead times outside agent or user control — sequence other work around them rather than blocking on them.

---

## Phase D — Release readiness

Per `docs/roadmap.md`'s final milestone, confirmed still essentially untouched beyond the ad-hoc dev bundle:

- Real Apple Developer ID signing + notarization (today: `codesign --sign -`, i.e. no identity at all).
- Auto-update mechanism (zero infra today — no Sparkle/Squirrel/equivalent dependency).
- Accessibility/VoiceOver and keyboard-only testing pass (flagged repeatedly throughout `docs/compatibility.md` as needing hands-on verification, never done).
- A formal security review of the untrusted-code execution model, now covering **three** surfaces instead of one: Node extensions (existing `sandbox-exec` + `--permission` boundary), Script Commands (their own stricter opt-in sandbox), and Extension Store installs (Phase B3) — a store raises the stakes since install becomes a much lower-friction way to run unreviewed code than today's explicit local `extension-add`.
- A public-facing compatibility report, distinct from the internal dated journal in `docs/compatibility.md`.
- Only after the above stabilizes: Windows/Linux ports, following the macOS baseline — per the already-settled macOS-only-for-now decision, this starts only once macOS is release-quality, not in parallel.

---

## Execution practice for every phase above

- Build and test the touched package before claiming anything works (`AGENTS.md`'s own rule); update `docs/compatibility.md` (dated entry, existing evidence style), and `docs/sdk-contract-matrix.md`/`docs/sdk-gap-audit-*.md` where the claim being closed is listed there.
- Any UI-visible change gets a real isolated macOS window acceptance run with screenshots archived under the new `docs/evidence/` convention (Phase 0), not left only in `/tmp`.
- Multi-agent pattern: this session's actually-registered subagent types are `Explore`, `Plan`, `Code Reviewer`, `Backend Architect`, `Software Architect`, `Application Security Engineer`, and `general-purpose` — **not** the `planner`/`tdd-guide`/`security-reviewer`-style names the global CLAUDE.md routing table assumes. Approximate that routing with the closest real type (e.g. `Code Reviewer` for review passes, `Plan`/`Software Architect` for new-subsystem design, `Application Security Engineer` for the Phase D security review) rather than expecting those exact names to resolve. Keep review as a separate pass from implementation (never self-approve). Parallelize research/implementation/review across agents freely; **all real native macOS GUI acceptance must run serially**, controlled by one agent at a time — never operate the desktop app from two agents concurrently.
- First concrete action after this plan is approved: Phase 0 (git init), then re-verify the specific first Phase-B-finish item chosen against current code before touching it — this plan's own claims deserve the same skepticism it's asking future work to apply.

## Verification

- `cargo test --workspace` (note the existing documented caveat: `cargo test -p xcast-desktop` spawns a real sandboxed Node worker end-to-end and needs macOS + Node ≥22.15 on `PATH`).
- `cd extensions/bridge && npm test` for the SDK shim surface.
- `node scripts/check-raycast-exports.mjs` / `check-raycast-members.mjs` for declaration-name coverage (name coverage only — never cite this alone as behavioral proof).
- Representative `scripts/acceptance/*.py` native acceptance scripts for anything GUI-visible (50 already exist; add new ones following the same pattern rather than inventing a new harness style).
- `scripts/bundle-macos.sh` for the ad-hoc dev bundle; Phase D replaces its signing step rather than its structure.
- Once Phase 0 lands: confirm `.github/workflows/ci.yml` actually goes green on a real push — this has never been observed to run.
