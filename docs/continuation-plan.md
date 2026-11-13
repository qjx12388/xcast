# XCast continuation status — 2026-11-10

The current target is an independently developed local Mac launcher whose
third-party extensions run in Docker and connect to the native client. Raycast
extension or SDK compatibility is not required. Local features remain usable
without an account. The [remaining work inventory](remaining-tasks.md) and
[roadmap](roadmap.md) supersede earlier compatibility-first priorities; dated
evidence below retains its original scope. The existing Docker account API is
not an extension runtime. No push, GitHub Actions run or remote deployment is
claimed by this document.

## 1. Historical comparison and existing features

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

At the time of the recorded acceptance, Compose project `xcast` ran with the API on `http://127.0.0.1:8787`,
PostgreSQL on `127.0.0.1:5432`, persistent volume `xcast_postgres_data`, a
registry signing seed and `restart: unless-stopped` for both services. This is
a historical observation, not a check that the service is running now.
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

The older development bundle passes ad-hoc signature verification and requires
this checkout and Node on PATH for extensions. A newer standalone bundle is
available with `scripts/bundle-macos.sh --standalone`: it includes Node, the
bridge and native helpers, with ad-hoc signing for local use. It passed signature
verification and a copied-bundle run with Node removed from PATH; the source
checkout still existed and a clean Mac and Gatekeeper were not tested. Building
it needs Rust/Xcode, Node and its license, plus npm dependencies. The Docker server image was built
and verified in the running local stack. The private-sync phase rebuilt the
development bundle. The latest [release checks](evidence/2026-11-10-release-checks/README.md)
pass **239 workspace tests** (43 core, 191 desktop, 5 server), **250 bridge tests**
and another development-bundle build/ad-hoc signature verification.

[Automatic updates](automatic-updates.md) are implemented with pinned Sparkle,
build-time feed/key, signed feed/archive enforcement and default-off preferences.
Disposable native acceptance covers installation/relaunch and tampering/failure
cases. [Accessibility acceptance](evidence/2026-11-10-accessibility/README.md)
covers native semantics, real VoiceOver traversal/actions, keyboard navigation,
choosers, Detail links/metadata/previews and account-free local note/argument
forms. It is scoped automated acceptance, with human auditory review and broader
OS/assistive-device coverage still open.

The [security review](security-review-2026-11-10.md) is complete as a source review
with targeted regressions. It fixed six resource/lifecycle/race and host-approval findings.
Independent penetration testing and stronger OS resource/descendant containment
remain open; extensions/scripts still carry the documented trust requirements.

The subsequent independent-launcher delivery passed 258 workspace tests
(46 core, 207 desktop, 5 server), 250 bridge tests and 9 runtime tests, followed
by another standalone debug-bundle build and strict ad-hoc signature check.
See the [integration evidence](evidence/2026-11-10-independent-integration/README.md)
for version-specific GUI coverage and the remaining clipboard-format failure.
The final bundle passed native Docker permissions and lifecycle checks plus
independent edit/refresh/remove with two real containers. A no-cache image build
using the default npm registry also passed authenticated runtime checks,
including a separate production-default ten-minute idle-expiry observation.
The [performance evidence](evidence/2026-11-10-local-performance/README.md) now
includes native GUI startup and search observations with 10,000 synthetic entries.

The subsequent [container/clipboard repair](evidence/2026-11-10-container-clipboard-repair/README.md)
passed 263 workspace tests (46 core, 212 desktop, 5 server), 9 runtime tests and
another standalone build with strict ad-hoc signature verification. Native
container install/retry/upgrade/rollback and failed-upgrade recovery passed on a
real Docker daemon, including persistent-volume preservation. Native PNG and
two-file paste into a separate target and configured source exclusion also passed.
The multi-file
writer now materializes standard URLs before JXA exits, and clipboard acceptance
has durable private backups and guarded, byte-verified restoration. The earliest
lost pre-test clipboard contents remain unavailable. The original 249/250 Bridge
failure has since been recovered from session output: the FilePicker test
mistook its initial autofocus event for a later event. The existing test
correction passes, and a replay of the historical steps fails in isolation;
see [recovered evidence](evidence/2026-11-10-bridge-recovered/README.md).
The current full suite passes 250/250; full-log capture and tested timeout
cleanup remain available. The linked evidence records the scope of the native checks.

The [data rollback repair](evidence/2026-11-10-container-data-rollback/README.md)
then passed 265 workspace tests (46 core, 214 desktop, 5 server) and another
standalone build with signature verification. Native upgrades now stop the old
container and copy its data into a separate volume. Real Docker/native UI
acceptance verified copied v1 data, cancellation preserving v2 writes, confirmed
rollback restoring v1 and excluding v2-only files, and a failed migration writing
only its copy while the original container and bytes recovered. Legacy shared
volumes cannot reconstruct past data and their rollback is rejected. Retained
volumes require disk space; native cleanup is described below. Manual Compose still needs
independent data backups.

The [container recovery acceptance](evidence/2026-11-10-container-recovery/README.md)
then passed 269 workspace tests (46 core, 218 desktop, 5 server) and a standalone
build with signature verification. Native recovery restored a stopped runtime
and a previous-only interrupted rename. A failed recovery retained both backups
and original data; explicit rollback from the bad current version restored
authenticated discovery. Ambiguous container names remain an explicit error.

The [retained-data acceptance](evidence/2026-11-10-retained-volume-slow-copy/README.md)
then verified native listing, permanent-delete cancellation, reference protection
and deletion of only the selected orphan. A controlled 66.82-second snapshot copy
preserved data hashes with the extended 15-minute helper timeout. An earlier
180-second upgrade wait remains unexplained; a subsequent
[diagnostic reproduction](evidence/2026-11-10-upgrade-timeout/README.md) again
timed out with the target image and new volume active while the UI showed
Upgrading. This does not prove backend completion or authenticated readiness.
Seven following attempts passed, including three on the latest text-expansion
build. The upgrade timeout remains unresolved; arbitrary large-volume performance
is not established.

The [host-capability acceptance](evidence/2026-11-10-docker-host-capabilities/README.md)
then passed real Docker/native file and clipboard read denial, allowance and
repeat prompts, HTTPS denial/allowance, rejection of HTTP and session-close
cancellation. File evidence checks the 33-byte length and first 32 bytes, not a
complete digest. Original clipboard items, types and bytes were restored and
compared, and test containers/volumes were removed. The guide and example extension
document the independent host APIs and their actual limits.

The subsequent text-template implementation passes **284 workspace tests**
(49 core, 230 desktop, 5 server). Argument values and current clipboard text are
rendered once, with a bounded result; the helper rechecks the target before AX
replacement. Native [template acceptance](evidence/2026-11-10-text-templates/README.md)
passed Space/Return/Tab for argument and clipboard templates, literal values,
cancellation, changed targets, focus changes and secure fields. A CR-event/LF-editor
mismatch was fixed with a red/green helper regression and native retest. Clipboard
restoration was verified by item, type and byte. Secure Keyboard Entry is disabled;
HID synthetic input still fails its owned control, while explicit session-tap
events pass. The system HID failure is unexplained; physical keyboard input and
marked IME during expansion remain unverified. Broader [native regression](evidence/2026-11-10-native-regressions/README.md)
passed offline search/recovery, script arguments/refresh, Pinyin composition in
search/actions/forms and default accessibility checks. Ordinary expansion passed
the full rerun and five maximum-body repeats, but the first maximum-body case's
15-second timeout's exact cause remains unconfirmed. A subsequent
[controlled diagnosis](evidence/2026-11-10-expansion-timeout/README.md) reproduced
partial insertion caused by redundant configuration while starting. The host now
sends only on helper creation or a real configuration change; the regression
passes, and the workspace now passes 285 tests (49 core, 231 desktop, 5 server).
This controlled partial-output failure does not establish the historical empty
output's cause. A second controlled failure identified transient AX focus-query
errors clearing a partially replayed keyword during consecutive expansion.
The helper now preserves that matcher state while insertion is paused; it still
requires the same field before resuming and clears state on cancellation or the
one-second deadline. The failing self-test and controlled native case pass after
repair, as do all 14 ordinary-expansion native cases on the rebuilt bundle.
Five further maximum-body runs also passed.
A separate observed buffered-input case lost its final character; its cause is
not established. Native post-repair evidence and limits are recorded in the same archive.
See [text expansion](text-expansion.md) for implementation boundaries.

After removing temporary upgrade probes, final validation passed all 285
workspace tests serially and rebuilt the standalone bundle with strict signature
verification. A parallel run failed sync-lock reacquisition after releasing the
first lock; its cause remains unconfirmed and the sync module was not changed.
The [validation record](evidence/2026-11-10-expansion-timeout/final-validation.json)
retains both results. The final helper binary is unchanged from the 14-case and
five-repeat native acceptance above.

The current standalone bundle passed [static preflight](evidence/2026-11-10-standalone-preflight/README.md),
including strict signature verification, arm64 helper/runtime inventory, system
library dependencies and bundled production dependencies. A copied-bundle
[runtime retest](evidence/2026-11-10-standalone-runtime/README.md) also passed
bundled Node/Bridge execution, isolated storage and GUI process liveness. A test
with an unusually deep data directory exceeded the UNIX socket path limit;
using a short private temporary directory passed. This does not establish
clean-Mac operation or Intel support. [Release CLI and GUI measurements](evidence/2026-11-10-release-performance/README.md)
cover 10,000 synthetic entries and a read-only sample of 148 real entries. Each
GUI group passed 10 launches and 20 searches; median startup/search was
277.92/128.10 ms for synthetic data and 267.21/147.20 ms for the real-library copy.
Operating-system caches were not cleared, and GUI timings include AX overhead.
The small real sample does not establish large-library performance.

[Production packaging](macos-release.md) exists, but Developer ID signing,
notarization, Gatekeeper distribution and clean-Mac execution are unverified and
require credentials and a clean Mac or VM. The current machine has no valid
Developer ID Application signing identity; production update hosting and its
signing-key configuration also require setup before online acceptance.
GitHub Actions has not run. Do not require an Apple
account to use the local app or service.

## 4. Documentation and evidence

The [domain continuation archive](evidence/2026-11-09-domain-completion/README.md)
retains the Raycast reference, XCast native observations/screenshots and sanitized
local-service results. The [private-sync evidence](evidence/2026-11-09-private-sync/README.md)
records the preceding checks; [sync-security evidence](evidence/2026-11-09-sync-security/README.md)
records the preceding checks. The dated release/accessibility evidence and security
report above record the latest delivery. README and self-hosting instructions describe
Keychain-first sync, opt-in controls, legacy account binding and backup/restore.
Credentials, signing seeds, database dumps and runtime SQLite files are excluded.

Extensions remain untrusted: Node restrictions and host-mediated actions are the
permission boundary, not an OS sandbox guarantee. Registry signatures authenticate
metadata and do not certify code safety.
