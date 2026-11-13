# Extension registry

The XCast server can provide an authenticated publishing registry with a public,
Ed25519-signed catalog and public package downloads. Publishing requires an
existing XCast account and bearer token; catalog browsing and installation do not
require an account. Local extensions work when the registry is offline.

## Configure the registry

Provide a PostgreSQL database as described in the main README. Create a persistent
32-byte Ed25519 signing seed on the server, protect it as a secret, and back it up
securely. For example, for a new key only:

```sh
umask 077
( set -C; openssl rand -hex 32 > /secure/path/store-signing-key.hex )
export XCAST_STORE_SIGNING_KEY_FILE=/secure/path/store-signing-key.hex
```

The file contains 64 hexadecimal characters. Restart `xcast-server` with that
environment variable. A missing key disables publishing and signed index access;
an invalid key prevents startup. Never put the seed in a repository, client app,
or user-visible logs. Get the public key with:

```sh
xcast-server store-public-key
```

Distribute that public key to desktop clients through a trusted channel. Expose
only HTTPS to clients outside loopback; configure the existing server or reverse
proxy with suitable request-size and timeout limits. The signing key authenticates
catalog metadata, not publisher code. Changing the key requires updating every
client's trusted key. The server stores archives in PostgreSQL; include its tables
in your backups and plan storage accordingly.

Set the registry origin and public key in **Settings → Cloud Services** (the local
Docker helper can save these automatically), or launch the desktop app with
`XCAST_STORE_URL` set to the registry origin and
`XCAST_STORE_PUBLIC_KEY` set to the trusted 64-character hexadecimal public key.
The client accepts HTTP only on loopback, refuses redirects, and accepts an index
up to 24 hours old with at most five minutes of future clock skew.

## Submit for review

First build an extension containing `package.json`, its declared commands, and
`dist/<command>.js` files. Set the package `name` to a lowercase slug containing
letters, digits, hyphens or underscores, and set its `version` to a SemVer version.
The first publisher owns that slug. Each new version must have a higher SemVer
precedence than all previous submissions, including rejected and withdrawn versions;
submitted versions are immutable. Successful upload (`201`) creates a **pending**
release. A different account with the store operator role must approve it before
it appears in the signed catalog or its archive is publicly downloadable.

Use the four-language **developer/operator console** at `/store` for profiles,
submissions, review, reports and audit. See the [operations guide](ecosystem-operations.md)
for first-time setup and review criteria.

```sh
export XCAST_STORE_URL=https://registry.example.com
# Set XCAST_STORE_TOKEN in your shell or secret manager; do not put it in a command line.
python3 scripts/publish-extension.py /path/to/built/extension --min-version 0.1.0
```

The script archives only `package.json` and regular files under `dist` and `assets`;
inspect those files first so that they contain no private data.
It rejects links and special files and does not run extension code. Packages must
be built without runtime dependencies on excluded files. The server also validates
archive paths, structure, limits, command names, package name and version. Limits
are 64 MiB compressed, 256 MiB of file contents, 264 MiB of total decoded tar data
(including metadata and padding), and 4,096 visible archive entries. Platform and
command interval checks happen during desktop registration, so a published package
can still be rejected by a desktop client. Store signatures
establish catalog integrity; they do not certify the safety of an extension. The
extension worker can request actions and data through XCast, and file read
isolation depends on Node permissions. Background and menu commands may run
after restart. Packages cannot load files excluded by this allowlist.

## Submit Docker extensions

The same signed catalog includes OCI container packages, using a separate slug
namespace from archive packages. Push the runtime image, then submit its immutable
digest for independent review. For the loopback Compose registry:

```sh
# Read your account UUID from /v1/store/portal/me (or the provision output).
# Set XCAST_STORE_TOKEN privately; docker stores the session in its credential store.
printf '%s' "$XCAST_STORE_TOKEN" | docker login localhost:5002 --username xcast --password-stdin
docker tag YOUR_IMAGE localhost:5002/publishers/ACCOUNT_UUID/my-extension:1.0.0
docker push localhost:5002/publishers/ACCOUNT_UUID/my-extension:1.0.0
docker image inspect localhost:5002/publishers/ACCOUNT_UUID/my-extension:1.0.0 --format '{{index .RepoDigests 0}}'
# Copy the printed repository@sha256:... value below; set XCAST_STORE_TOKEN privately.
export XCAST_STORE_URL=http://127.0.0.1:8787
python3 scripts/publish-extension.py --image 'localhost:5002/publishers/ACCOUNT_UUID/my-extension@sha256:DIGEST' \
  --name my-extension --version 1.0.0 --min-version 0.1.0
```

After operator approval, open **Extension Store** in XCast, select the package and confirm its digest-pinned
Docker installation. Later catalog versions open the managed update form for the
same publisher/slug runtime. Upgrades clone data into a separate volume and retain
the previous version for rollback. Reopen the Store to refresh the catalog.

Images must use the configured public registry and the authenticated publisher's
`publishers/<account UUID>/<slug>` repository. Versions of the same package must
use different immutable image digests; digest reuse returns `409`. Publisher-owned
tags can be pushed, but Store installs always use digests. Session revocation also
revokes registry access; `docker logout localhost:5002` clears local login state.

The server validates metadata, publisher ownership and increasing immutable
versions. The OCI gateway validates manifest hashes and graph reachability on
public downloads; it does not scan code or guarantee image availability.
Docker verifies the requested image digest at pull time. Catalog signatures attest
to metadata, not safe code. Containers use the restrictions and host capability
prompts described in [Docker extensions](docker-extensions.md); Docker is not a
complete sandbox against all host or daemon compromise. Archive workers use a
separate Node permission boundary. The local console supports human moderation. Recruiting external developers and
public Internet hosting remain separate work from this local operations loop.

## API

- `GET /v1/store/index` returns JSON `{ "generated_at": <Unix seconds>, "packages": [...], "containers": [...] }`.
  Its `X-XCast-Signature` is the hexadecimal Ed25519 signature of the exact response
  bytes. Verify it against the pinned public key before parsing or trusting the JSON.
  Each slug appears once at its highest approved SemVer version. Pending releases
  do not hide an approved version; withdrawing the latest approved release falls
  back to the highest remaining approved and non-disabled release. Package safety
  suspension hides all versions, including future approvals.
- `GET /v1/store/extensions/{name}/versions/{version}/tarball` downloads an immutable
  gzip tar archive only while that version is approved; otherwise `404`. Responses
  (including errors) use `Cache-Control: no-store`. Check its exact length and SHA-256
  against the verified manifest.
- `POST /v1/store/extensions/{name}/versions/{version}` submits a raw gzip tar
  body with `Authorization: Bearer <token>` and `X-XCast-Min-Version: <semver>`.
  The server derives publisher, size and hash itself. It returns `201` with the
  manifest fields (the release is still pending); a different owner receives `403` and a repeated
  or older version receives `409`.

- `POST /v1/store/containers/{name}/versions/{version}` accepts authenticated JSON
  a full container manifest with `name`, `version`, `image`,
  `min_xcast_version`, and `publisher_account_id` (a placeholder UUID; the server
  overwrites it with the authenticated account).
  The signed index's `containers` manifests contain name, version, publisher,
  immutable image and minimum XCast version. Ownership/version failures follow
  the archive API's `403`/`409` rules. This also creates a pending release.

Each publisher may have at most 20 pending releases across both kinds.
Authenticated portal endpoints, decisions, revision conflicts and report limits
are listed in the [operations guide](ecosystem-operations.md).

## Safety enforcement and private OCI gateway

`GET /v1/store/safety` returns `{generated_at, revision, restrictions}` and an
`X-XCast-Signature` over the exact response bytes, with `Cache-Control: no-store`.
Restrictions identify kind, publisher, name, optional version and reason. A null
version covers the whole package, including future versions. Operators change
rules through the separate safety API in the [operations guide](ecosystem-operations.md).
Restoration keeps the rule's revision history and is independent of approval.

The desktop binds store receipts to the origin and pinned key, verifies signatures,
and persists the highest accepted safety revision and timestamp under a file lock.
Same-revision content changes and older snapshots are rejected. It refreshes at
most every 60 seconds; GUI monitoring runs every five seconds and archive workers
check every second. Active disabled workers and their registered subprocesses are
terminated, managed containers stop with data retained, and launch/update/rollback/
recovery paths recheck safety. Restoring rules does not automatically start stopped
containers. A cached snapshot permits offline Store use for at most 24 hours;
when it expires, only Store extensions pause. Local manual tools remain accountless.

Both Compose public ports route `/v2` through the policy gateway; the raw registry
is reachable only on the private Docker network. Authors may read/write their own
repository, operators may read for review, and anonymous/other accounts may read
only content reachable from approved, non-disabled releases. Manifest, config and
layer digests are checked independently, so a known digest does not bypass a
withdrawal. Layers shared with another public approved release remain accessible.
Tag/catalog enumeration, cross-repository mounts and DELETE are rejected. Revocable
API sessions authenticate Docker through the Bearer challenge/token flow.

Withdrawal alone stops distribution and preserves installed execution; security
disable is the separate execution control. Previously downloaded files/images,
old clients, manually copied code and historical immutable caches cannot be
recalled. Offline machines may run within the 24-hour snapshot window. Already
issued HTTP/OAuth actions cannot be recalled, and native dialogs may remain visible
although their returned actions are checked again. These controls do not add a
complete OS sandbox to Docker or Node workers.

Legacy `/xcast/...` repositories must be re-pushed under the publisher namespace.
Recognized old managed Store containers without signed receipts require reinstall;
arbitrary external legacy registry connections may lack provenance and must be
reinstalled from the signed catalog to obtain these controls.

The current catalog is a single response. Desktop clients reject responses larger
than 4 MiB; the server does not cap catalog growth. Add pagination before a registry
approaches that limit.

For an isolated local end-to-end registry check, with Docker and a cached or
pullable `postgres:17-alpine` image available, run:

```sh
python3 scripts/acceptance/store-registry.py
```

The check starts and removes its own disposable PostgreSQL container and does not
use the user's database.

For full Compose and browser checks, respectively:

```sh
python3 scripts/acceptance/store-registry.py --docker
python3 scripts/acceptance/store-registry.py --portal-output output/playwright/store-operations
```

For real gateway, Docker push/pull and signed safety acceptance:

```sh
python3 scripts/acceptance/store-safety.py --docker --output output/store-safety
```

See [recorded safety acceptance](evidence/2026-11-11-ecosystem-safety/README.md)
for scope and remaining limits.
