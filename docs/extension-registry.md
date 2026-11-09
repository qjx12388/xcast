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

Launch the desktop app with `XCAST_STORE_URL` set to the registry origin and
`XCAST_STORE_PUBLIC_KEY` set to the trusted 64-character hexadecimal public key.
The client accepts HTTP only on loopback, refuses redirects, and accepts an index
up to 24 hours old with at most five minutes of future clock skew.

## Publish

First build an extension containing `package.json`, its declared commands, and
`dist/<command>.js` files. Set the package `name` to a lowercase slug containing
letters, digits, hyphens or underscores, and set its `version` to a SemVer version.
The first publisher owns that slug. Each new version must have a higher SemVer
precedence than all previous versions; published versions are immutable.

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

## API

- `GET /v1/store/index` returns JSON `{ "generated_at": <Unix seconds>, "packages": [...] }`.
  Its `X-XCast-Signature` is the hexadecimal Ed25519 signature of the exact response
  bytes. Verify it against the pinned public key before parsing or trusting the JSON.
  Each slug appears once at its highest published version.
- `GET /v1/store/extensions/{name}/versions/{version}/tarball` downloads an immutable
  gzip tar archive. Check its exact length and SHA-256 against the verified manifest.
- `POST /v1/store/extensions/{name}/versions/{version}` publishes a raw gzip tar
  body with `Authorization: Bearer <token>` and `X-XCast-Min-Version: <semver>`.
  The server derives publisher, size and hash itself. It returns `201` with the
  signed-index manifest fields; a different owner receives `403` and a repeated
  or older version receives `409`.

The server timestamps each signed response. A timestamp allows clients to reject
stale data but is not by itself a monotonic rollback guarantee: a previously
signed response may be replayed within the client's acceptance window. The server
keeps versions immutable, but users should trust the registry operator and verify
the configured public key out of band.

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
