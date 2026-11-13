# Container management and clipboard repair — 2026-11-10

This delivery targets independent XCast extensions running in Docker. Raycast
extension compatibility is not a requirement. Native acceptance results below
apply only to the named build and scenarios.

## Build and automated checks

- `cargo test --workspace`: **263 passed** (46 core, 212 desktop, 5 server).
  Five Docker backend tests cover input validation, incomplete-install cleanup,
  failed-upgrade restoration, interrupted naming recovery and retaining older
  containers when readiness fails.
- `extensions/runtime`: **9 passed**.
- Clipboard format/ownership regressions: **5 passed**; Docker clipboard backup
  regressions: **3 passed**. These are scoped tests, not general system-clipboard
  or native-window acceptance.
- Bridge capture timeout/descendant cleanup self-test: **1 passed**.
- `scripts/bundle-macos.sh --standalone` and strict deep ad-hoc signature
  verification passed. Executable SHA-256:
  `9f70052759eeec5edcd30cd512ef455ca54ba6c88c8dd42292120e35d7890800`.
- Build/test logs remain local under `/tmp/xcast-container-clipboard-final-*`.
  Compilation still emits existing warnings.

## Container behavior and boundary

The final bundle passed real native accessibility-driven acceptance with a local
Docker daemon: invalid-image installation, leaving the form and resuming through
**Retry Installation…**, successful installation and command discovery, upgrade
to a separate image tag, rollback and a bad-image upgrade that restored the
original container. A synthetic `/data` marker survived upgrade, rollback and
failure recovery. See [the sanitized result](docker-native-result.json).
The two successful tags referenced the same protocol implementation; this does
not establish compatibility with arbitrary third-party versions or migrations.
Disposable containers, volume, image tags and local credentials were cleaned up.

Native controls install a protocol-compatible image, retain failed installations
with a retry entry, upgrade and roll back. Credentials and the pending image are
saved atomically before installation. Container and volume labels prevent reuse
of another owner's named resources. Operations run off the UI thread, use argv
without a shell, and have bounded Docker output and timeouts. Failed upgrades
attempt to restart and authenticate the original container.

Only loopback is published; each runtime has a persistent named volume, read-only
root filesystem, resource limits and dropped capabilities. Workers have network
access and share their container with the gateway. Docker daemon controllers can
read the token in container metadata. The native host still permits only the
documented, explicitly approved text clipboard operation. Local use needs no
account.

Historical behavior in this run: image rollback did not roll back shared-volume
data. This limitation is superseded by the native manager's separate-volume
upgrade and rollback described in the [container guide](../../docker-extensions.md#native-container-management).
Docker must already be
installed and running. Cached image tags are reused; use version tags or digests.
When Docker status is unavailable, edit/remove controls are withheld to protect
managed credentials. Some interrupted operations can require manual recovery;
failed readiness preserves backup containers rather than deleting them.

## Clipboard diagnosis and historical recovery

The actual JXA product writer reproduced loss of the second standard
`public.file-url` on the general pasteboard, while retaining the private URL.
A native Swift URL writer with the same real files retained both standard URLs.
Reading each standard representation before the JXA writer exits preserved both
URLs in a subsequent cross-process general-pasteboard comparison. The fix keeps
the existing private types and privacy markers.

The final standalone bundle passed native source-app exclusion, PNG history paste
and two-file history paste into a separate native fixture. The receiver read both
standard URLs and both private URLs in order. The pre-test pasteboard was restored
and verified by item, type and byte. See [the sanitized result](../2026-11-10-clipboard-repair/result.json).
The current IME consumed spaces in the automation's typed search string; setting
the unique native input control removed that fixture ambiguity. The real global
shortcut still captured the target app. This covers configured exclusion behavior,
not the exclusion-settings UI or arbitrary destination apps.

Recent tests create a private durable backup before writing and restore only
when the complete test payload and change count establish ownership. Restoration
is compared by item, type and byte. Unexpected changes retain the current board
and backup. macOS has no atomic compare-and-restore operation, so a concurrent
writer race cannot be completely excluded.

The earliest failed test's pre-test clipboard was held only in memory and is no
longer available. A later backup was retained privately, but cannot establish or
recover that earlier state. No claim of recovering the earliest contents is made.
User clipboard contents and tokens are excluded from this evidence.

## Bridge investigation

The earlier 249/250 run's failure details were not retained. Twelve concurrent
complete reruns passed **250/250 each**, which does not establish a production
fix. The new capture tool retains complete per-run logs and environment/results
and terminates timed-out process groups. See [the investigation](../2026-11-10-bridge-diagnosis.md).
