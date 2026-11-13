# Third-party ecosystem operations — 2026-11-11

Historical record: its remote-disable/anonymous-registry limitations are
superseded by the [safety pass](../2026-11-11-ecosystem-safety/README.md).

Completed locally on macOS with Docker Desktop. The Docker `xcast-server` now
serves the developer/operator console at <http://127.0.0.1:8787/store>.

## Delivered behavior

- New archive and immutable OCI submissions start pending. Independent operator
  review gates signed discovery and public archive downloads; self-review is denied.
- Public publisher name and HTTPS website/support links, without exposing email.
- Approve/reject, developer withdrawal, operator takedown/restoration, status filters,
  50-row cursor pagination, counts, and mandatory decision reasons.
- Private reports with resolution/dismissal, quota limits, concurrent decision
  protection and application audit. Reports do not automatically withdraw releases.
- Four-language web console: English, 简体中文, 繁體中文, 日本語, or browser language;
  responsive light/dark layout, labelled forms, keyboard dialogs, literal untrusted
  text rendering, CSP, and credentials kept only in tab memory.
- Migration 007 preserves old public records as approved with a legacy reason;
  no account automatically gains operator status.

## Verification

| Check | Result and evidence |
| --- | --- |
| `cargo test -p xcast-server` | 7 passed; [log](server-tests.txt) |
| Native server + isolated PostgreSQL + browser | All passed; [summary](browser-acceptance.txt) |
| Full isolated Compose + browser | All passed; [summary](docker-acceptance.txt) |
| Existing production desktop binary against upgraded Docker API | Passed; [result and executable hash](native-result.json) |
| JS syntax, Python compilation, touched Rust formatting | Passed |
| Local deployment health, migration, unchanged signing key and data counts | Passed; [record](deployment.json) |
| Dedicated local developer/operator password login and role isolation | Passed; verification sessions revoked |

Reproduction:

```sh
cargo test -p xcast-server
python3 scripts/acceptance/store-registry.py --docker --portal-output output/playwright/store-operations
XCAST_ACCEPTANCE_BINARY="$PWD/target/release/bundle/XCast.app/Contents/MacOS/xcast-desktop" \
  python3 scripts/acceptance/local-cloud-native.py --output output/playwright/store-operations/native
```

The native-server acceptance uses a disposable PostgreSQL container; `--docker`
uses a distinct disposable Compose project and removes only its own volumes.
The native GUI check uses the actual local API/registry with uniquely named
accounts, releases and runtime volumes; those API/desktop fixtures are cleaned up.
Pushed test OCI blobs may remain in the local registry pending normal garbage
collection. No existing user data or runtime volumes were removed.

Browser acceptance covers password session revocation, developer profile/submit,
independent approval, report/resolution, takedown, audit, literal XSS payload,
four locales, responsive light/dark, dialog focus/Escape, and web storage without
tokens. API acceptance covers permission denial, role revocation, rejected terminal
state, pending quota under concurrent submissions, two simultaneous decisions
(one success/one 409), reporter privacy, report quota, fallback catalog version,
withdrawn archive 404/no-store, restoration, pagination and legacy migration.
Existing sharing and desktop CLI store flows also pass. The desktop build reports
121 existing warnings; this pass does not claim a warning-free workspace.

Screenshots:

- [English desktop catalog](screenshots/en-light.png)
- [Simplified Chinese dark](screenshots/zh-CN-dark.png)
- [Traditional Chinese mobile](screenshots/zh-TW-light.png)
- [Japanese mobile dark](screenshots/ja-dark.png)
- [Developer pending submission](screenshots/developer-pending.png)
- [Independent approval dialog](screenshots/operator-review.png)
- [Report queue](screenshots/operator-reports.png)
- [Audit log](screenshots/operator-audit.png)
- [Native approved OCI install](screenshots/native-container-install.png)
- [Native extension command](screenshots/native-container-running.png)
- [Native approved OCI update](screenshots/native-container-update.png)

The publisher name containing `<img …>` is an intentional XSS fixture and renders
as text. It is not a real publisher or an installed script. Operator screenshots
show the first viewport of the long pagination/quota fixture queue.

## Local deployment and access

Existing Compose server rebuilt in place; PostgreSQL/OCI volumes and signing seed
retained. A private custom-format `pg_dump` was taken and its table-of-contents
read successfully before migration. It is at:

`~/Library/Application Support/XCast/backups/before-store-operations-20261111-165805/database.dump`

This checks backup readability, not a production disaster-recovery rehearsal.
The previous image and public-key SHA-256 are recorded in `deployment.json`.
The pre-upgrade database contained zero accounts/archive releases/OCI releases;
the separate legacy migration fixture verifies preservation with nonempty data.

After migration and test cleanup, dedicated local `developer@xcast.local` and
`operator@xcast.local` accounts were created. Only the latter has the operator
role. Random passwords are stored outside the repository in the mode-0600 file:

`~/Library/Application Support/XCast/operations/local-accounts.txt`

No passwords or tokens are included in this evidence. Provisioning tokens were
invalidated by password initialization; subsequent role-verification sessions
were explicitly revoked. Existing accounts/passwords were not reset. For future
accounts and operational procedures, see the [handbook](../../ecosystem-operations.md).

## Actual limits

This is a working local developer/reviewer distribution loop. It does not
establish an externally populated marketplace or continuous human operations.
Public TLS, authenticated OCI hosting, automated scanning, independent SDK npm
publication and external developer recruitment remain open.

Withdrawal removes the release from newly generated catalogs and prevents public
archive downloads; it cannot disable installed extensions, erase prior caches,
revoke signed catalogs within the 24-hour window, or block direct OCI digest
pulls from the anonymous loopback registry. Old one-year immutable cache responses
cannot be recalled. Taking down a latest release can expose an older approved
release; all affected versions must be withdrawn for a package incident.

Operators inspect images/packages manually. Review is not a security certificate.
The existing Node/Docker host authorization boundary is unchanged. Audit is
application-append-only, not tamper-proof against the database administrator.
Password-created web sessions survive a tab refresh until explicitly revoked or
expired even though the tab forgets the token. Full VoiceOver, real keyboard/IME
acceptance, human linguistic proofreading and Apple notarization were not part
of this server/console pass.
