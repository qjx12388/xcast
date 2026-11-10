# Domain continuation acceptance — 2026-11-09

Scope: compatibility acceptance, a persistent **local Docker service**, local
release checks, then documentation. Host: macOS 27.2 (26B123), arm64. No Rust or
bridge implementation changed. Public deployment and Apple distribution remain
deferred; no push or GitHub Actions run was performed.

## 1. Separator-only MenuBarExtra sections

Compared actual Raycast with XCast on the unlocked Mac, serially. Both preserve
explicit separators and section boundaries, including leading, trailing and
adjacent separators. No production normalization change was needed.

The tested submenu topology is:

```text
separator, First, separator, separator, Second, separator,
Separator Heading, separator, Last, separator, separator
```

The [Raycast fixture](menu-reference/src/menu.js),
[native AX rows](menu-reference/native-rows.txt),
[screenshot](menu-reference/separators.png) and
[OCR](menu-reference/separators.ocr.txt) retain the reference. In AX rows,
`missing value` corresponds to separator rows; the preceding lines are the menu
ID and rectangle. Raycast and XCast submenu captures both measure 146×139.

Extended and passed:

```sh
python3 scripts/acceptance/menu-bar-extra-window.py
```

[Result](menu-xcast/result.json), [native observer](menu-xcast/native-status-images.jsonl),
[XCast screenshot](menu-xcast/separator-sections.png) and
[OCR](menu-xcast/separator-sections.ocr.txt) retain independent native structure
and visual evidence. Both separator screenshots were visually inspected.
The full suite also passed primary/alternate callbacks, tooltips with no failures,
initial/replacement template images, disabled guards, sections/submenus and the
Cmd-Shift-J callback. The executed [fixture](menu-xcast/extension/dist/menu.js)
is retained with its assets; observer/helper code lives in the acceptance script.

The suite used an isolated desktop data directory and stopped its owned processes.
The temporary Raycast `ray develop` session was stopped and only its uniquely
named reference registration was removed. Runtime databases, helper binaries,
dylibs and dependencies are excluded from this archive.

## 2. Persistent local Docker service

Executed from the repository root:

```sh
docker compose config --quiet
docker compose up -d --build --wait
curl --fail --silent http://127.0.0.1:8787/health
```

Compose project `xcast` remains running:

| Component | Local address/state |
| --- | --- |
| API | `http://127.0.0.1:8787`, healthy |
| PostgreSQL | `127.0.0.1:5432`, healthy |
| Database | `xcast_postgres_data`, all four migrations applied |
| Restart policy | Both services `unless-stopped`; Docker itself must run |
| Accounts | No permanent account provisioned |

The public registry verification key is:

```text
b8c8a1b473081fe33f03a7b079264a52d3ab4e907783d04dab5eff9cc14d5280
```

The [sanitized result](local-service-result.json) records:

- Authenticated account and team Quicklink publishing/fetch; anonymous rejection.
- Real private-sync round trip between two isolated desktop data directories.
- Desktop verification of the running server's signed catalog against its key.
- Restart of both owned containers, followed by retained-share and stable-key checks.
- `pg_dump -Fc` restored into a separate database, with share/migration assertions.
- Cleanup of only the owned fixture account/team and restore database.

The exact one-off [operational check](local-service-check.py) is retained for
inspection. It was executed as `/tmp/xcast-local-service-check.py` against this
checkout and imports the existing registry acceptance helpers. Running it again
creates temporary fixtures, restarts this Compose project's containers, and
creates a new private backup; it is an execution record, not a passive check.
Short `/tmp/xc-local-*` data paths avoid macOS Unix socket path length limits.

The ignored `.env` is `0600`; `secrets/` is `0700`. The mounted signing-seed file
is `0444` so non-root container UID 10001 can read it, protected on the host by
the private parent directory. An initial clean database dump and matching seed
copy are retained privately in ignored `secrets/backups/` (`0700`, files `0600`).
No credential, private seed, dump or runtime database is archived here. See
[self-hosting](../../self-hosting.md) for setup, desktop environment and restore
instructions. Existing unrelated containers were left untouched.

## 3. Release and final checks

The Docker server image build passed. Native acceptance reused the existing
development bundle, whose executable SHA-256 is:

```text
a07b509757d362912210c965f18f67a4df814b9e328d9e42a9938fb57ff64ce6
```

[Final checks](final-checks.log) record successful Compose validation, both
container health/restart policies, API health, four applied migrations, zero
remaining accounts/shares/restore databases, Python syntax, whitespace checks and:

```sh
codesign --verify --deep --strict target/debug/bundle/XCast.app
```

No desktop rebuild was necessary. Untouched Rust and bridge suites were not
repeated; the preceding [revocation delivery](../2026-11-09-sharing-revocation/README.md)
records 217 workspace tests and Docker/native acceptance. Store confirmations
already passed in the [Store native delivery](../2026-11-09-store-native-acceptance/README.md).

## Limits

This closes separator-only section acceptance and establishes local service
operation at the recorded scope. It does not close full visual parity, native
non-UTF-8 filesystem operations, arbitrary display/Space configurations,
cross-version behavior or physical trackpad reliability; see the
[deferred list](../../phase-b-deferred-2026-11-08.md).

Private sync remains manual and requires `XCAST_SYNC_TOKEN`; Keychain login is
used by sharing/SaaS operations. Background sync, device/session management and
end-to-end encryption remain open. Live email/Stripe/AI-provider operation,
remote HTTPS, production signing/notarization, Gatekeeper and clean-Mac
distribution were not tested. This bundle requires the checkout and Node on PATH.
Registry signatures authenticate metadata, not code safety; restricted Node
workers and host-mediated actions do not provide an OS sandbox guarantee.
