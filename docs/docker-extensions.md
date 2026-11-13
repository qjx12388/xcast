# Docker-hosted XCast extensions

XCast's extension runtime is separate from the optional account/sync service.
The example runs one extension inside its own container and exposes a local
HTTP API to the desktop client; no XCast account is needed.

```sh
export XCAST_RUNTIME_TOKEN="$(openssl rand -hex 32)"
docker compose -f compose.extensions.yaml up --build
```

Compose binds port 8790 to `127.0.0.1` by default. Set
`XCAST_RUNTIME_PORT` to change the host port. The token must contain at least
32 bytes; keep it private. To configure a client started in the same shell:

```sh
export XCAST_EXTENSIONS_URL=http://127.0.0.1:8790
export XCAST_EXTENSIONS_TOKEN="$XCAST_RUNTIME_TOKEN"
```

The desktop client also supports a persisted runtime configuration under the
XCast data directory in `extension-runtime.json` (mode 0600, plaintext token).
In the launcher, open **Docker Extensions**, add a connection, enter its name,
runtime URL and token, and choose **Save and Connect**. Existing connections can
be edited, refreshed or removed independently. Use **Refresh Docker Extensions**
to rediscover all configured connections. The command line offers
`docker-extensions add NAME URL`, `edit ID NAME URL`, `connections`, `remove ID`,
`refresh`, and `list`; add and edit read the token from standard input, and an
empty edit token retains the existing token. The older `configure URL` command
updates the default connection. Both environment variables together override all
saved connections and disable editing until the override is removed. HTTP connections require
a loopback IP address; other hosts require HTTPS. URLs are origins without
credentials, path, query or fragment. Restarting the example with a different
token requires updating the client configuration.

The example's `package.json` declares `name`, `title`, commands and
`xcastPermissions`; its React view imports the independent `@xcast/sdk`.
`XCAST_EXTENSION` selects an extension path relative to the `extensions`
directory at image build time; it defaults to `examples/docker-demo`.
The named volume at `/data` is exposed to the extension through
`XCAST_EXTENSION_DATA_DIR`. Each extension needs its own service and volume for
container-level isolation. The
renderer reuses existing bridge code; no Raycast SDK compatibility is promised.
`@xcast/sdk` is a repository source entry resolved by the worker, not a
published npm package. An extension declaring npm dependencies must include a
`package-lock.json`; the image installs them with `npm ci --omit=dev
--ignore-scripts`. Packages requiring install scripts or native compilation
are not supported. A container fixture using `is-number@7.0.0` loaded the
dependency in its actual worker; this does not establish support for every npm
package or unrestricted Node filesystem APIs.

## Author and install an extension

For a practical account-free example, see
[GitHub Repository Search](../extensions/examples/github-search/README.md).
It uses the independent SDK, handles loading/errors/retry, and requests browser
and clipboard host capabilities. Real authenticated Docker acceptance covers
GitHub search, result actions and session cleanup in
[the domain evidence](evidence/2026-11-12-domain-completion/README.md).

Open **Docker Diagnostics** from the launcher or the Docker connections page to
check CLI availability and daemon readiness. The overall probe is limited to
eight seconds. Its recovery actions retry the check, open Docker Desktop, open
the installation page or return to connections. A ready daemon does not prove
that a remote runtime, image pull or extension will work.

From this repository root, generate a minimal independent SDK extension:

```sh
node scripts/create-extension.mjs my-tools
```

This creates `extensions/my-tools` with a ready-to-run React List, package
metadata and build/install instructions. It refuses existing directories and
starts with no host permissions. The runtime resolves React and `@xcast/sdk`;
the SDK is bundled repository source, not a published npm dependency.
Generated Node code can access its container filesystem and network. Host
requests retain the documented permission checks; the scaffold adds no
per-API sandbox. A generated extension passed image build, authenticated
discovery and session rendering in [real Docker acceptance](evidence/2026-11-11-gap-completion/scaffold-docker.json).

Start with `extensions/examples/docker-demo`: its `package.json` declares the
extension name, title, command name and `view` mode, and `dist/hello.js` exports
the React view for that command. It also shows an action requesting
`clipboard.write`. Copy the example to a new directory under `extensions/`,
change its metadata and command, and produce the corresponding `dist/` file.
For example, a command named `hello` resolves to `dist/hello.js`. Declare only
the host permissions the extension needs. Follow the existing example for the
currently supported SDK components and actions.

If the extension uses npm dependencies, commit its `package-lock.json` along
with `package.json`. During the image build, the runtime installs production
dependencies from that lockfile without lifecycle scripts. Packages that rely
on those scripts or native compilation cannot currently be installed this way.

With the extension at `extensions/my-extension`, set the build argument via
Compose, then connect using the settings above:

```sh
export XCAST_EXTENSION=my-extension
export XCAST_RUNTIME_TOKEN="$(openssl rand -hex 32)"
docker compose -f compose.extensions.yaml up --build -d
docker compose -f compose.extensions.yaml logs --tail=100 docker-demo
```

The example Compose project has one service and one named data volume. For
another extension, create a separate service or Compose project with its own
extension build argument, host port, token and named volume. Never share the
same data volume if isolation is required. Configure each endpoint separately;
their commands appear together and are distinguished by connection name. A failed
refresh preserves that connection's previously discovered commands.
Commands discovered before an endpoint URL changes cannot be launched until that
connection is refreshed. Older saved commands also need one refresh to record
their endpoint. Removing or editing a connection in another process does not end
an already active session: use **End Extension** to discard its session grant.

## Store safety

Store installations retain receipts binding publisher, package, image/version,
registry origin and pinned key. A signed safety feed independently supports
version disable and whole-package suspension, including future versions. These
checks apply before install, update, rollback and recovery. Active disabled
containers stop on the next safety refresh/check; their data volumes and
configuration remain. Restoration requires a manual **Restart or Recover
Container**. A disabled previous version cannot be restored through rollback.
The normal refresh interval is 60 seconds, with GUI monitoring every five seconds;
this is not an immediate push. A valid cached safety feed works offline for up to
24 hours, after which Store extensions pause. Manual local tools need no account
or safety service. See [operations](ecosystem-operations.md) for distribution vs
execution controls, private OCI gateway rules and legacy migration limits.

## Declared host OAuth

Declare `oauth`, providers, scopes and API destinations in `package.json`:

```json
{
  "xcastPermissions": ["oauth"],
  "xcastOAuth": [{
    "id": "example",
    "clientId": "your-registered-public-client",
    "authorizationEndpoint": "https://example.com/oauth/authorize",
    "tokenEndpoint": "https://example.com/oauth/token",
    "revocationEndpoint": "https://example.com/oauth/revoke",
    "scopes": ["read"],
    "api": [{"origin": "https://api.example.com", "pathPrefix": "/v1", "methods": ["GET"]}]
  }]
}
```

Use the host client from `@xcast/sdk`:

```js
const client = new OAuth.HostClient({ providerId: "example" });
await client.connect();
const { connected } = await client.status();
const { status, body } = await client.request({ url: "https://api.example.com/v1/me" });
// body is a UTF-8 string; parse JSON only when the provider returns JSON.
await client.disconnect();
```

The host keeps authorization codes, PKCE verifiers, access and refresh tokens;
the container receives connection status and API response bodies. Native consent
shows the runtime, extension, client, endpoints, scopes and API rules once per
provider per extension session, with **Deny** as default. Loopback listeners are
reserved, consumed once and expire after 120 seconds. Public clients only; no
client secrets. Providers must accept the chosen loopback redirect port.

API rules match exact origins, segment-boundary path prefixes and declared HTTP
methods. Ambiguous/encoded paths, redirects, private-address destinations and
arbitrary headers/options are rejected. Explicit HTTP `localhost`/`127.0.0.1`
origins support self-hosting; this grants access to that declared local service.
DNS addresses are checked and pinned to the connection. Bodies and UTF-8 responses
are limited to 1 MiB; response headers/cookies are not forwarded. A 401 triggers
one host refresh and retry. Returned scopes must be declared. Known literal
credentials echoed in a response are blocked, including JSON-escaped values.
The approved API provider still receives the bearer token and must be trusted:
an actively malicious server can encode or disclose it; this is not a data-loss
prevention boundary. The extension can read/exfiltrate approved API data within
its container network boundary.

**Extension Authorizations** in Settings/search lists native Keychain grants.
Disconnect durably blocks host credential use before attempting refresh-token
and access-token revocation. Failed revocation retains secrets only for retry,
survives restart and prevents reconnect until resolved. Retry from the manager.
Providers without a revocation endpoint leave a token-free notice directing the
user to revoke on the provider website. Concurrent late refresh/code exchange
cannot overwrite a disconnect. Inventory/credential changes use process and
cross-process locks; network revocation does not hold the inventory lock.

There are at most eight providers, 32 scopes and 16 API rules per provider.
Endpoints require HTTPS or explicit loopback HTTP, and no credentials, query or
fragment. Keychain namespaces bind runtime identity/credential, extension ID and
the entire declaration; changes require new authorization. Old namespaces remain
accessible through the native manager once inventoried. Previously untracked
legacy credentials appear when accessed; they cannot be exhaustively discovered.

Legacy Docker `OAuth.PKCEClient` code/token methods additionally require the
separately declared **`oauth.raw-tokens`** permission and separate high-risk
native consent. Existing extensions using only `oauth` must migrate or explicitly
opt into this risk. Raw-token access can copy credentials outside XCast; disconnect
cannot recall those copies. Local extensions retain their existing trusted-host
compatibility; this change does not sandbox arbitrary local code.

Ending an extension clears session consent, not stored grants. Disconnect cannot
undo a completed/in-flight request or guarantee provider logout. Full same-user
host compromise, provider compromise and exported/previously copied tokens remain
outside this boundary. See the [acceptance record](evidence/2026-11-11-private-history-oauth-broker/README.md).

## Native container management

Open **Docker Extensions** and choose **Install Container…**. Enter a connection
name and a Docker image reference built for the XCast runtime protocol. The app
uses the local Docker CLI and daemon; Docker must already be installed and running.
Images absent locally are pulled from the configured registry. For an extension
authored in this checkout, build its image first:

```sh
docker build -f extensions/runtime/Dockerfile -t my-xcast-extension:1 \
  --build-arg XCAST_EXTENSION=my-extension extensions
```

Use a distinct version tag or digest for each release. The native manager does
not rebuild source or replace a locally cached image tag automatically.
Installation generates a private runtime token, selects an available host port
only on `127.0.0.1`, and gives each runtime its own named `/data` volume. It uses
the same read-only filesystem, resource limits and dropped capabilities as the
example Compose service. It mounts neither host directories nor the Docker socket.
The native app itself can invoke Docker management commands; extension workers
receive no such capability. Failed installations retain a pending connection and
its credentials; choose **Retry Installation…** to continue using the same identity.
Managed connections keep their credentials while their container is managed;
external connections retain separate edit/remove controls.
If Docker status cannot be loaded, edit/remove controls are temporarily withheld
so an unknown managed container cannot lose its credentials. Pending installations
can still be retried. **Restart or Recover Container** restarts a stopped or
running container and repairs unambiguous names left by interrupted upgrades or
rollbacks. Success requires authenticated discovery. Conflicting names are
reported without guessing which container to discard; a failed recovery retains
backup containers and all data volumes.

Select a managed connection to upgrade its image or roll back to the retained
previous container. Operations run in the background. A new container must pass
authenticated discovery before the upgrade succeeds. Before starting the new
image, XCast stops the old container and copies its `/data` into a separate named
volume. The old container keeps its original volume. A failed upgrade attempts
to restart that original container on its original port, without any writes made
by the failed version to its separate copy.

**Roll Back Container** opens a confirmation page. Confirming restores the
previous container together with its data; writes made after the upgrade are no
longer active, but remain in the newer version's separate volume. Cancelling
leaves the running container and data unchanged. Rollback is also available when
the current container has stopped or cannot become ready; only the restored
version must pass authenticated discovery. Reopen extension commands after
an upgrade, recovery or rollback.

This protection applies to upgrades performed by the native manager. Historical
containers that already share one volume cannot recover past data; XCast rejects
their rollback before stopping the current container. A subsequent successful
upgrade establishes a separate volume for future rollback. External storage and
other processes writing to the volume are outside this snapshot. The copy uses
the old image's `/bin/sh` and `cp -a`; missing tools or the 15-minute copy-helper
timeout cause a safe upgrade failure. Ordinary Docker commands retain a 60-second
timeout. Authenticated readiness verification shares a 20-second budget across
Docker status queries, catalog requests (including response bodies), and retries.
Process cleanup and synchronous scheduling can add a small overhead. This is a
readiness budget, not a limit on the complete upgrade, copy, or recovery operation.
Copying requires enough free disk space.
The temporary copy container uses that untrusted old image as root with only
CHOWN, FOWNER and DAC_OVERRIDE capabilities, no network or runtime token, a
read-only root filesystem and a read-only source mount. Its only writable data
mount is the new copy. This preserves file ownership without giving the helper
host paths or the Docker socket.
Unreferenced historical and failed-upgrade volumes are retained. Choose **Manage
Retained Data…** on a managed connection to list volumes unused by any container,
including stopped or external containers. **Permanently Delete Volume…** shows
the full volume name and requires confirmation; Esc cancels. The host repeats
ownership and reference checks before removing only that selected volume, without
force or pruning. Inspect its contents first: it may be needed for manual recovery,
and deletion cannot be undone. Keep independent backups for disaster recovery.

Existing external connections remain independent; adding a connection does not
transfer container ownership to XCast. Environment-controlled connections disable
native configuration changes. Runtime tokens remain in the private local
connection file and in Docker container metadata, accessible to users who can
control that Docker daemon. Container isolation is not a substitute for trusting
the image publisher.

## Manual Compose update and rollback

For the single-service example, save the currently running image before
rebuilding. Keep the same project name and volume so persistent extension data
is retained:

```sh
docker image tag "$(docker compose -f compose.extensions.yaml images -q docker-demo)" xcast-extension:previous
docker compose -f compose.extensions.yaml up --build -d
```

After checking the updated command, retain the previous tag until satisfied.
To roll back the image and recreate the service without building:

```sh
docker image tag xcast-extension:previous "$(docker compose -f compose.extensions.yaml config --images)"
docker compose -f compose.extensions.yaml up --no-build -d --force-recreate
```

These commands roll back the image, not changes the extension made to its data
volume. Back up data separately before an update that changes its format. The
example commands assume the Compose file still contains only its one image.

## Troubleshooting

- Check `docker compose -f compose.extensions.yaml ps` and the logs command
  above if the service exits or a command does not appear. Confirm Docker is
  running, the selected extension path is within the build context, its command
  file exists, and dependency installation completed.
- HTTP 401 means the bearer token was rejected. Confirm that the client and
  running container use the same token, then reconnect; changing the shell
  variable alone does not update a running container.
- HTTP 410 means the session event buffer overflowed or the requested sequence
  is no longer available. Close and reopen the command to create a new session;
  check extension output and repeated events if it recurs.
- For disconnection, check the container status, loopback port, URL and token;
  restart the service if needed, then use **Refresh Docker Extensions** and
  reopen the command. Sessions are temporary and may expire after inactivity.
- If `npm ci` cannot reach the registry, inspect the build output and restore
  registry connectivity. The later default-registry build succeeded, although
  dependency installation took approximately six minutes.

## Protocol and permissions

All endpoints require `Authorization: Bearer <token>`:

- `GET /v1/extensions` lists extension metadata and commands.
- `POST /v1/sessions` takes `extensionId`, `command` and optional `args`,
  starts the command and returns a session `id`.
- `POST /v1/sessions/{id}/messages` sends bridge interaction messages.
- `GET /v1/sessions/{id}/events?after=N` returns ordered events and their
  sequence numbers; `DELETE /v1/sessions/{id}` closes the session.

Sessions expire after ten minutes idle; at most 16 may run. Messages are
limited to 1 MiB; an event buffer holds at most 512 events or 4 MiB and returns
HTTP 410 if exceeded. The client checks event sequence and has request timeouts.

The example runs as a non-root user with a read-only root filesystem, dropped
capabilities, `no-new-privileges`, and CPU, memory and process limits. It mounts
neither the Docker socket nor a host directory; it mounts a named data volume.
The container can use the
network. The extension and gateway share a container: a container boundary is
not a strong process boundary between those components and is not itself an
authorization to use local macOS capabilities.

The native client treats all host calls as denied by default. It supports text
clipboard writes for an extension that declares `clipboard.write`, after a native
prompt grants it for that session. Ending the session discards that in-memory
decision. An extension declaring `browser.open` may request `open('https://…')`;
each request requires a separate native confirmation showing the connection name,
stable ID, endpoint, extension ID and full address in a scrollable text area.
The default is Deny. Only absolute HTTPS addresses up to 4096 bytes are accepted;
credentials, whitespace, control characters, backslashes and custom applications
are rejected. Approval launches the system browser using an argument array.
This validates the initial address only: HTTPS may reach private networks and the
browser may follow redirects. Closing the session cancels pending approval.
An extension declaring `files.read` may call `readFile(path)` from
`node:fs/promises` only for regular
files selected through the native `Form.FilePicker` during that session. The
picker shares paths; each content read still requires a separate **Share**
confirmation showing the connection, extension and complete selected path.
Directories and unselected paths are denied. Reads are limited to 512 KiB and
64 selected paths per session. The host retains a read-only file descriptor:
replacing the selected path does not grant access to its replacement, while
in-place edits to the selected file remain visible. Authorization checks detect
ordinary path replacement; they do not promise protection from an attacker who
can concurrently rewrite the selected file's parent directories.

An extension declaring `clipboard.read` may call `Clipboard.readText()` for the
current plain text, after a separate native **Share** confirmation on every read.
The limit is 128 KiB of UTF-8; history offsets, images, files and HTML are not
available. Reading does not modify the clipboard. Closing the session cancels
pending read approval and drops selected-file handles. There is no remembered
read grant. Arbitrary process/network host calls remain denied.

The `docker-demo` **Host capabilities** command demonstrates selected-file and
unselected-path reads, clipboard text and HTTPS requests, with results or errors
shown in its form. Its runtime tests check the protocol. The
[real-Docker/native acceptance](evidence/2026-11-10-docker-host-capabilities/README.md)
also passed read denial/allowance and repeat prompts, HTTPS denial/allowance,
HTTP rejection and session-close cancellation, with the original clipboard
restored and compared by item, type and byte.
The extension window displays the permission state and provides **End
Extension** even in nested views. Ending a session also requests server-side
cleanup; if the server is unreachable, its idle expiry performs cleanup later.
Remote image/path/link fields and Markdown are restricted before native
rendering. Review third-party code and granted permissions.

Runtime unit tests passed. The formal Dockerfile and Compose build succeeded
using a temporary registry populated from the local npm cache, with each
package checked against the lockfile SHA-512. Its real container exercised
discovery, a view, an action, the `clipboard_copy` host request and response,
session deletion, and non-root data-volume reads and writes. A desktop Rust
integration test also exercised discovery, session creation, view receipt and
session close against a container. A subsequent no-cache Dockerfile build
using the default npm registry passed, followed by authenticated discovery,
view/action/host-response/session checks and non-root persistent-volume writes.
The final native bundle passed connection settings, discovery, permission
denial/allow, visible permission state, ending sessions and disconnect recovery.
Two actual containers with same-name commands also remained distinct in native
search. Native editing, refresh and removal of one connection passed while
preserving the other. An independent container check also verified session and
worker cleanup after the default ten-minute idle timeout plus a sweep interval.
See [integration evidence](evidence/2026-11-10-independent-integration/README.md)
for exact coverage; clean-Mac acceptance remains open.
