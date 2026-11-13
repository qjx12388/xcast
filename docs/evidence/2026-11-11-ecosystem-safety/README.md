# Store distribution and execution safety — 2026-11-11

This pass separates ordinary withdrawal from security disable. Withdrawal stops
new distribution; version disable and package suspension also stop execution on
updated clients. Package suspension applies to future versions. Restoring one
restriction does not remove independent restrictions.

## Service and distribution acceptance

Both [native-server](native-server.json) and [real Compose](compose.json) runs
passed the reproducible acceptance:

```sh
python3 scripts/acceptance/store-safety.py --docker \
  --output docs/evidence/2026-11-11-ecosystem-safety
python3 scripts/acceptance/store-registry.py \
  --portal-output docs/evidence/2026-11-11-ecosystem-safety/portal
```

Checks include real Docker login/push/anonymous approved pull; known pending and
withdrawn manifest/config/layer denial; private layer isolation; author and
operator access; denied cross-repository mounts/deletion; role/reason validation;
concurrent safety revision conflict; exact-byte Ed25519 safety signature;
version disable/restore; package suspension covering a newly built future image;
independent restoration; blocked desktop archive execution; and accountless
offline local commands. Reusing a published image digest for another version
returns 409. The raw registry has no published host port.

Browser acceptance also covers operator version disable/restore and package
suspend/resume, review, reports, audit, logout/revocation, XSS, keyboard dialogs,
mobile layout and all four console locales. Captures are in [portal](portal/).

## Desktop acceptance

The optimized standalone bundle is used by the native acceptance:

```sh
XCAST_NODE_PATH=/Users/corrin/.nvm/versions/node/v22.23.1/bin/node \
  scripts/bundle-macos.sh --release --standalone
XCAST_ACCEPTANCE_BINARY="$PWD/target/release/bundle/XCast.app/Contents/MacOS/xcast-desktop" \
  python3 scripts/acceptance/local-cloud-native.py \
  --output docs/evidence/2026-11-11-ecosystem-safety/native
```

The complete run passed on the final optimized bundle. The script checks four persisted locales, cloud settings, real signed OCI
install/update/restart, denied rollback without interrupting the active version,
running archive process termination and removal of its stale view, running
container suspension, blocked recovery, retained data, and manual recovery after
restoration. Its final result and executable hash are in [native/result.json](native/result.json);
[worker-process.json](native/worker-process.json)
records actual child process exit.

Native testing exposed two lifecycle bugs fixed here: rollback previously stopped
the current version before checking the retained image, and a terminated worker
left a stale interactive view. Rollback now checks first; terminal worker errors
clear the view and its controls while preserving the error reason.

The [test summary](tests.json) records 54 core, 255 desktop and 8 server tests passing. After the final
view cleanup change, all 255 desktop tests passed again. Python compilation,
portal JavaScript syntax, bundle shell syntax, local-cloud helper self-test and
actual local-cloud startup passed. The bundle passes strict deep code-signature
verification using ad hoc signing.

The local app at `target/release/bundle/XCast.app` was replaced and launched with
the user's normal data directory. The [installed smoke check](installed-smoke.json)
confirms the running executable matches the accepted bundle hash and exposes the
root search/settings controls. No Git commit or push was made.

## Local deployment

The existing database, signing identity and volumes are retained. A database
backup was made before service replacement. API/console use loopback port 8787;
OCI uses loopback port 5002 through the same policy gateway. The
[deployment record](deployment.json) confirms service health and port bindings. Only that gateway
can reach the raw registry. Credentials remain in the existing private operations
file and are not copied into evidence. Fixture accounts, containers and volumes
are cleaned by the acceptance scripts; pushed image layers await ordinary GC.

## Actual limits

- Safety refresh is every 60 seconds, the archive watchdog every second and the
  GUI container monitor every five seconds. Revocation is not instantaneous.
- A verified safety snapshot permits offline Store execution for at most 24
  hours. Expiry pauses Store extensions; accountless local tools remain usable.
- Native dialogs are not forcibly dismissed; returned privileged operations
  recheck safety. In-flight HTTP/OAuth cannot be recalled.
- Downloaded copies, old clients, administrator/manual host execution and cached
  images outside this client cannot be remotely revoked. Unknown legacy external
  connections require Store reinstall to establish provenance. Older `/xcast/`
  registry paths require republishing under the publisher namespace.
- The gateway bounds graph traversal and requests; marketplace-scale load,
  safety-lock contention, hostile deployment and independent security certification
  have not been accepted. Existing Node/Docker permission boundaries still apply.
- Public TLS hosting, physical keyboard/IME and full VoiceOver testing, notarization,
  SDK npm release and sustained third-party developer operations remain open.

See [operations](../../ecosystem-operations.md),
[self-hosting](../../self-hosting.md) and
[compatibility](../../compatibility.md) for the supported contract.
