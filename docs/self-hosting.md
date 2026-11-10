# Local Mac use and Docker sharing

The current delivery target is a local Mac app with a Docker API and PostgreSQL
for sharing. Local launcher features need no account or paid Apple Developer
membership. Apple distribution signing and notarization are optional future work.

## Start the service

Create `.env` from `.env.example` if you do not already have one. Set
`POSTGRES_PASSWORD` to a long random **hex** string (for example, generate one with
`openssl rand -hex 32`). Hex avoids special-character escaping in the database URL.
Do not commit `.env`; protect it with `chmod 600 .env`. Generate the registry
signing seed once:

```sh
mkdir -p secrets
chmod 700 secrets
(set -C; umask 222; openssl rand -hex 32 > secrets/store-signing-key.hex)
docker compose up -d --build --wait
curl --fail http://127.0.0.1:8787/health
```

The generation command refuses to overwrite an existing seed. Keep its directory
private (`0700`) and its file readable (`0444`): Compose mounts the file directly
as a secret and the container runs as UID `10001`, not root. The private parent
directory protects the host file. Native server runs can instead use a `0600`
file owned by the server user. Set `XCAST_STORE_SIGNING_KEY_FILE` in `.env` to use
another host path. Never put the seed in the image or share it with clients.

The default ports bind to loopback only: API `8787`, PostgreSQL `5432`.
`XCAST_PORT` and `XCAST_POSTGRES_PORT` override the host ports. The database lives
in the Compose `postgres_data` volume; migrations run at server startup. The API
and PostgreSQL both use `restart: unless-stopped`, so they restart when Docker
starts unless explicitly stopped. Docker must itself be running. The existing
`docker compose up -d postgres` workflow remains available for native
server development. Docker downloads public Rust dependencies during image builds.

Create accounts with the operator command, which prints the bearer token once.
The second command prints only the registry's public verification key:

```sh
docker compose exec server xcast-server provision person@example.com
docker compose exec server xcast-server store-public-key
```

Store the token privately. Provisioning is sufficient for a private server and
does not require email delivery, Stripe or an AI provider. Existing account
registration/login also remains available. Sharing and the SaaS account/team
commands use `XCAST_SYNC_URL` and the signed-in Keychain session, falling back to
`XCAST_SYNC_TOKEN` when no session exists. The native **SaaS Account** screen and
CLI `login EMAIL` save the login session in Keychain. Private sync uses the same
Keychain-first credentials; environment fallback occurs only for a missing item,
not for locked, unavailable or invalid Keychain sessions.
Restart XCast with these variables in its process
environment; the desktop does not read `.env` automatically:

```sh
export XCAST_SYNC_URL=http://127.0.0.1:8787
export XCAST_STORE_URL=http://127.0.0.1:8787
export XCAST_STORE_PUBLIC_KEY="$(docker compose exec -T server xcast-server store-public-key)"
# For provisioned-token authentication, set
# XCAST_SYNC_TOKEN privately; otherwise sign in through SaaS Account.
scripts/bundle-macos.sh
target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop
```

The development bundle uses ad-hoc signing and the source checkout/Node on PATH
for extensions. Keep the checkout in place. macOS permissions may need to be
granted again after rebuilding. See [macOS release modes](macos-release.md).

## Private sync

Sign in through **SaaS Account**, then open **Private Sync**. **Sync Now** runs
once; **Enable Background Sync** opts in to uploading/downloading Quicklinks,
Snippets and Notes. Background sync defaults off and runs only while XCast is
open, initially when enabled and one minute after each completion or failure.
The screen shows the latest result. Disabling sync or logging out stops future
automatic runs; an in-flight run may finish. Local features need no account.

The CLI supports `xcast-desktop sync` and `sync enable|disable|status` with the
same data directory. `sync enable` saves the setting; the native app performs
the background work. Concurrent sync runs for a database are rejected.

The database binds to the server URL and authenticated account ID. Signing in
again to the same account can use a new token. Older token-bound databases
upgrade only when the original token still matches. A mismatch retains local
data and refuses sync: use the original token for that upgrade or a separate
`XCAST_DATA_DIR` for another server/account. Do not delete the binding to bypass
the check. Sync has conflict copies and retry retention. Keep local SQLite backups.

## Private sync encryption and sessions

Sign in and open **Private Sync → Encryption Settings → Enable E2EE…**.
Read and confirm the one-way upgrade. It atomically encrypts the full existing
server snapshot (including tombstones), then rebases local revisions and syncs.
An outdated or incomplete snapshot fails without changing server data; sync and
retry. The upgrade request is limited to 64 MiB. Upgrade all clients first:
plaintext writes are rejected after enablement. There is no disable or key
rotation control in this version.

The random 32-byte recovery key stays in macOS Keychain, scoped to server URL
and account. Contents use ChaCha20-Poly1305 with random nonces and authenticated
account/collection/item/deletion context; original IDs use a separate derived
HMAC key. The server stores ciphertext and opaque IDs, never the recovery key.
Back up the recovery key privately before relying on encrypted sync:

```sh
# Set XCAST_SYNC_URL for all commands, or use your usual launcher environment.
xcast-desktop encryption enable
xcast-desktop encryption status
# Export explicitly writes the secret to stdout; redirect only to a private file.
(umask 077; xcast-desktop encryption export > /private/path/xcast-recovery.key)
# On each new device, sign in, then use the masked Import Recovery Key… form, or:
xcast-desktop encryption import < /private/path/xcast-recovery.key
xcast-desktop sync
```

Missing/wrong keys fail without discarding local edits or advancing cursors.
The local database pins the verified key and rejects a plaintext downgrade.
The key is persisted before migration, allowing recovery after interruption.
Losing all copies makes synced data unrecoverable; a password reset cannot help.
The key export requires an authenticated server connection in this version.

Local SQLite, team sharing and AI remain outside E2EE. The server still sees
account, collection, ciphertext size, timing and deletion flags. Existing server
backups and PostgreSQL WAL may retain plaintext from before the upgrade.
Keychain does not protect against malicious desktop code running as your user;
extensions remain untrusted and the existing worker/host permission boundary
still applies. This is not an OS sandbox guarantee.

Open **Device Sessions** directly, or through **SaaS Account**. It lists named
logins, current session, creation/last-use times and expiry. Rename this device,
revoke an individual login, revoke all other logins, refresh, or log out.
Sessions represent logins, not hardware attestation. All tokens expire 90 days
after creation; existing tokens receive 90 days from migration. Sign in again
after expiry. Password changes/reset revoke existing tokens.

```sh
xcast-desktop sessions list
xcast-desktop sessions rename 'My Mac'
xcast-desktop sessions revoke SESSION_UUID
xcast-desktop sessions revoke-others
xcast-desktop logout
```

The API exposes `GET /v1/sessions`, `PATCH /v1/sessions/current` with
`{"device_name":"My Mac"}`, and `DELETE /v1/sessions/{id}` or
`DELETE /v1/sessions/others`. Names must be nonempty, at most 100 UTF-8 bytes
and contain no control characters. Login also accepts optional `device_name`.
Encryption configuration/upgrade use `GET/PUT /v1/sync-encryption`.

Revocation rejects future authentication; requests already authorized may finish.
It cannot remove downloaded/exported data or recovery keys. Logout disables
background sync, tries remote revocation and clears the local Keychain session
even if offline. If remote revocation fails, revoke that login from another
signed-in device. Unset `XCAST_SYNC_TOKEN` separately if configured. Local keys
and library remain available; local features require no account.

## Share extensions

Follow [the registry guide](extension-registry.md) to configure `XCAST_STORE_URL`,
pin the public key with `XCAST_STORE_PUBLIC_KEY`, and publish using
`XCAST_STORE_TOKEN`. **Browse Extension Store** provides catalog search, install,
update and removal. Catalog/download access is anonymous; publishing requires a
token, package ownership and an immutable increasing version. The private seed
stays on the server. A valid signature authenticates the package metadata, not
the safety of extension code. Workers use Node permission restrictions and can
request host-mediated actions; this is not an OS sandbox.

## Share Quicklinks and Snippets

Search **Shared Items**, select a team, then use **Share local item…** and
**Share copy with team**. The form names the audience: every member of that team.
Use **Back to shared items** or **Refresh shared items** to reload. Choose a row
and **Import tracked copy** to save it locally. **Remove shared copy** removes the
server snapshot if you are its publisher or a team owner/admin.

Create teams and manage members through **SaaS Teams**. Only team members can
list, fetch or publish snapshots. Ordinary members cannot remove other people's
shares. Removing membership blocks subsequent access. Owners/admins should only
add trusted recipients.

After a share is removed or team membership is revoked, recipients can choose
**Sync tracked imports** from **Shared Items** (including its team selection
screen when no teams remain). It checks all imports for the current server and
account, then removes unchanged copies of unavailable shares. Copies with edited
content, a snippet keyword, or custom Quicklink metadata are kept and detached
from tracking; the result reports how many copies were removed or preserved.
Network errors, failed login, and invalid server responses do not trigger cleanup.
Sync checks every relevant team before changing local data.

Tracking applies to new imports and persists on the importing device. Older
independent imports remain untouched. Cleanup is explicit, so offline devices
retain their imports until they connect and sync. Tracking is cooperative cleanup,
not a way to erase exported text, backups, or copies saved elsewhere. Tracking
metadata is local; other devices' independently imported copies need their own sync.
Normal private account sync may propagate deletion of the same local entry ID.

These are explicit snapshots, separate from private account sync. Publishing
does not upload the whole local library. Import assigns a fresh ID and appends
` (shared copy)` to the title, preserving existing entries and leaving snippet
keywords unassigned. Later edits are independent and preserved during revocation
cleanup; publish again to share changes.
Only Quicklinks and Snippets are accepted. Shared Quicklinks allow `http://`,
`https://` and `mailto:`; imports never execute them. Custom icons and preferred
applications are not included. Each team may retain 500 snapshots, each with a
target of at most 64 KiB, title of 512 bytes and subtitle of 4096 bytes.

The same operations are available through the desktop CLI:

```sh
target/debug/xcast-desktop list
target/debug/xcast-desktop sharing publish TEAM_ID LOCAL_ID
target/debug/xcast-desktop sharing list TEAM_ID
target/debug/xcast-desktop sharing import TEAM_ID SHARE_ID
target/debug/xcast-desktop sharing remove TEAM_ID SHARE_ID
target/debug/xcast-desktop sharing sync
```

The API uses `GET/POST /v1/teams/{team}/shared` and
`GET/DELETE /v1/teams/{team}/shared/{item}`. POST accepts an `Entry` with `kind`,
`id`, `title`, `subtitle`, and `target`; the server replaces its ID. Sharing is
not end-to-end encrypted: the server operator can read stored items. Sharing
responses, including errors, send `Cache-Control: no-store`.

## Backup and remote access

Back up PostgreSQL and the signing seed together. Keep the seed off public storage.
From the repository root, create a private timestamped pair:

```sh
mkdir -p secrets/backups
chmod 700 secrets/backups
backup_stamp=$(date +%Y%m%d%H%M%S)
(umask 077; docker compose exec -T postgres pg_dump -U xcast -d xcast -Fc > "secrets/backups/$backup_stamp.dump")
cp secrets/store-signing-key.hex "secrets/backups/$backup_stamp-store-signing-key.hex"
chmod 600 "secrets/backups/$backup_stamp-store-signing-key.hex"
```

If you configured another signing-key path, copy that file instead. A backup on
the same disk is only a local recovery copy; retain a private copy elsewhere for
disk failure. Check restoration in a new database before using a backup:

```sh
restore_db=xcast_restore_$(date +%Y%m%d%H%M%S)
docker compose exec -T postgres createdb -U xcast "$restore_db" &&
  docker compose exec -T postgres pg_restore --exit-on-error --no-owner -U xcast -d "$restore_db" < "secrets/backups/$backup_stamp.dump"
docker compose exec -T postgres psql -U xcast -d "$restore_db" -c 'SELECT version, success FROM _sqlx_migrations ORDER BY version'
# After verifying the restored data, delete only this check database:
docker compose exec -T postgres dropdb -U xcast "$restore_db"
```

The [2026-11-09 local acceptance](evidence/2026-11-09-domain-completion/README.md)
verified authenticated sharing, two-desktop private sync, signed-catalog trust,
both-container restart persistence, and restoration into a separate database.
The local service remains running; no permanent user account was provisioned.
Its initial private backup pair is under ignored `secrets/backups/`.

Use `docker compose stop` to stop the service. `docker compose down` retains the
named volume; **`docker compose down -v` deletes the database**. Do not regenerate
the signing seed during upgrades; clients pin its public key. Restarting the API
preserves accounts, registry packages and team snapshots in PostgreSQL.

To share with people on other machines, put an HTTPS reverse proxy in front of
the loopback API and configure clients with that URL. Remote plain HTTP is
rejected. Expose the API through the proxy; keep PostgreSQL private. No remote
server or TLS certificate is provisioned by this local setup.

## Reproduce acceptance

```sh
cargo test --workspace
python3 scripts/acceptance/store-registry.py --docker
# Requires an unlocked Mac and GUI permissions, plus a current development bundle:
python3 scripts/acceptance/store-registry.py --docker --native-output /tmp/xcast-sharing-native
```

Acceptance creates a randomly named disposable Compose project, its own database,
seed, tokens, desktop directory and Keychain service name. It removes only that
project and volume. It does not change the user's account or registry.

For the already running local Compose project, rebuild the desktop bundle, then:

```sh
python3 scripts/acceptance/private-sync.py --output /tmp/xcast-private-sync --scheduler-only
# Run serially on an unlocked Mac for visible controls and screenshots:
python3 scripts/acceptance/private-sync.py --output /tmp/xcast-private-sync-native --native
```

These private-sync checks create and remove only their own disposable accounts,
Keychain item and desktop directories. They leave the existing service running.
`--scheduler-only` observes the running native app through requests and SQLite
using CLI settings; it does not accept native controls or visuals. Both scheduler
modes wait for the real one-minute retry and a full disabled interval.

For E2EE and sessions against the local service, run:

```sh
python3 scripts/acceptance/sync-security.py --output /tmp/xcast-sync-security
# Serially, unlocked Mac; includes native enable/import/session screenshots:
python3 scripts/acceptance/sync-security.py --output /tmp/xcast-sync-security-native --native
```

These checks remove only their own disposable accounts, Keychain keys and local
data directories. Recovery keys stay in process memory and stdin; evidence does
not include tokens, recovery keys or databases.
