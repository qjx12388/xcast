# Independent launcher integration — 2026-11-10

The integrated workspace passed 257 tests: 46 core, 206 desktop and 5 server
(`/tmp/xcast-workspace-session-cancel.log`).
The extension bridge passed 250 tests and the Docker runtime passed 8 tests.
The desktop debug build passed. A standalone macOS bundle was rebuilt and
passed strict code-signature verification with an ad-hoc signature; this is not
Developer ID signing or notarization. The latest copied standalone bundle
passed isolated signature, bundled Node and bridge execution, persistence and
GUI process liveness checks with Node absent from PATH; all four native helpers
were present. The source checkout remained present. This did not establish
window visibility or exercise the helpers; clean-Mac execution and Gatekeeper
acceptance remain outstanding.

After multi-connection management and endpoint-identity fixes, the final
workspace run passed 258 tests (46 core, 207 desktop, 5 server), with output at
`/tmp/xcast-final-workspace.log`. The final standalone executable SHA-256 was
`32f05770f03d8c7f44316bcd94520efe9dc4071f8b14407bfb8650834bc36e1b`;
its bundle build and strict ad-hoc signature verification passed
(`/tmp/xcast-final-bundle.log`). Formatting, whitespace and documentation-link
checks passed. Workspace clippy completed with warnings
(`/tmp/xcast-final-clippy.log`). A concurrent bridge invocation reported one
failure whose full diagnostic was not retained; the captured repeat and five
further full-suite runs each passed all 250 tests
(`/tmp/xcast-bridge-final.log`, `/tmp/xcast-bridge-repeat-1.log` through `-5.log`).
A later [concurrency check](bridge-concurrency.json) ran three rounds with two
concurrent full-suite processes per round; all six also passed 250/250.
The original intermittent failure has not been diagnosed and no production
source was changed for this check.

The final bundle passed 12 native single-connection checks: settings,
discovery/search/view, visible permission state and **End Extension**, denial
without a clipboard change, normal-close and pending-prompt cancellation cleanup,
disconnect/recovery, and an allowed unique clipboard write followed by a
byte-verified restoration of the starting clipboard. The permission states
changed from not requested to denied/allowed as appropriate. The
[sanitized result](docker-single-runtime.json) retains the exact check list.
The disconnected session remained on the server after reconnection and was
explicitly deleted by the test; this did not verify the production idle expiry.
Earlier failed or deny-only runs below are historical.

A separate real-container idle check used the production 600,000 ms timeout and
30,000 ms sweep interval without overrides. After 635.33 seconds with no session
HTTP polling, the rendered session returned 404, its worker process was absent,
and authenticated discovery still worked. This verifies the default idle cleanup
path; it does not change the observation that the earlier disconnected session
needed explicit test cleanup immediately after reconnecting. The isolated
container and private token file were removed. See the
[production idle result](docker-production-idle.json).

The final bundle also showed two same-name commands from two actual containers
with distinct runtime identities and connection names. Taking one container
offline and refreshing preserved the other connection's command. Independent
edit/refresh/remove passed through the CLI, then all three also passed through
native controls on the final bundle, including editing the restarted container's
URL and connection name and retaining the first connection after removing the
second. See the [CLI result](docker-multi-runtime-cli.json) and
[native multi-runtime result](docker-multi-runtime-native.json). Earlier native
attempts exposed harness synchronization issues: field values and asynchronous
refresh completion needed explicit waits. The revised harness passed; no product
code changed. Test containers, volumes and credentials were cleaned up.

A subsequent no-cache Dockerfile build using the default npm registry passed
without registry build arguments. Dependency installation took 348 seconds.
Image `sha256:8a3bbc930cfd84730540251fadd214b12f46f4a7f17ecb1f7c8a78a95e7d9132`
passed 11 checks: unauthenticated rejection, authenticated discovery, non-root
execution, persistent-volume writes, session creation, view rendering, action,
clipboard host request and simulated response, session deletion and subsequent
404. This HTTP check did not access the Mac clipboard. The test container,
volume and private token file were removed. See the
[sanitized result](docker-default-registry.json) and
[build log](docker-default-registry-build.log).

Earlier build attempts and native runs below are historical and do not override
the successful final-bundle and default-registry checks above.

The formal Dockerfile and Compose build passed using a temporary registry backed
by locally cached npm packages checked against lockfile SHA-512 values. The
resulting container passed discovery, view, action, clipboard host-call and
response, session deletion and non-root data-volume read/write checks. Default
npm registry access initially encountered a connection reset; the later build
above passed. Native GUI acceptance below describes earlier bundle versions.
After the latest runtime changes, the formal Dockerfile image
`sha256:17c7e01da529` was rebuilt using the SHA-512-verified local bridge
dependency cache; authenticated discovery and an oversized request returning
HTTP 413 passed against that image. That historical rebuild did not verify the default registry.
The image remains locally tagged `xcast-final-gui-docker-demo:latest`;
temporary runtime resources are in use for ongoing GUI acceptance.

A separate image built from the same Dockerfile with
`XCAST_EXTENSION=runtime/fixtures/external-dependency` used the same verified
local-cache registry. Its container worker, running with Node permissions and
directory allowlists, rendered `External dependency loaded` using
`is-number@7.0.0`. The temporary image and container were removed. The fixture
and runtime tests remain in the repository; no separate execution log was saved.
Runtime HTTP tests also cover invalid bearer tokens and session paths, invalid
or out-of-range cursors, oversized POST bodies, the 16-session limit, process
termination after deletion and session reuse. Injected shorter deadlines tested
idle-session expiry, worker exit, session reuse and a slow body receiving HTTP
408. They did not wait for the production ten-minute idle timeout or test the
default header/request deadlines and 64-connection saturation.

The runtime suite subsequently passed all 9 tests, including hostile worker
output: exceeding the event-count or byte budget returns HTTP 410; an oversized
unterminated line or malformed JSON closes its worker session. Each case rejects
further interaction with HTTP 409, permits explicit deletion, and leaves
authenticated command discovery available. This is a targeted implementation
regression, not independent penetration testing or a container saturation test.

The initial script-command and Docker GUI acceptance attempts did not pass: XCast had
a CoreGraphics window, but automation timed out finding its AX window, so the
script form and Docker authorization flow were not reached. The macOS session
reported `CGSSessionScreenIsLocked=1` and secure input owned by `loginwindow`;
the native helper reported `AXIsProcessTrusted=true`. The locked screen explains
the unavailable AX window; this attempt establishes neither product failure nor
successful UI behavior. After unlocking the session, rerun:

```sh
python3 scripts/acceptance/script-arguments.py
# Start the Docker Demo runtime first and set these to its URL and token.
XCAST_ACCEPTANCE_URL="$XCAST_EXTENSIONS_URL" XCAST_ACCEPTANCE_TOKEN="$XCAST_EXTENSIONS_TOKEN" \
  python3 scripts/acceptance/docker-extension.py
```

After unlocking, script-command native acceptance passed with Accessibility
trusted and the screen unlocked. It verified `AXSecureTextField` and absence of
the fixture password from the captured AX tree, selection of the second of two
dropdown options, cancellation without execution, and confirmed execution with
both expected argument values. Artifacts: `/tmp/xcast-script-arguments-m5bnzka8`
(`form.json`, `launcher.log` and the isolated data result). Screen OCR and
VoiceOver speech were not checked. After unlocking, the Docker native GUI test
passed discovery, command search, view rendering, action invocation, permission
denial, unchanged clipboard `changeCount`, and Escape back to search. Evidence:
`/var/folders/sx/sw22hsbn7n1_3v0vcd0l7c600000gn/T/xcast-docker-acceptance-zowva9_g/result.json`.
This was the earlier bundle. A subsequent real-window run against executable
SHA-256 `0540c26078f38d66bd45bc187855b2d098dc2a8d5ff8e08fa3ad64b005d56bc2`
passed native URL/token settings, discovery, search/view, permission denial,
normal-close DELETE, cancellation of an outstanding permission prompt with
DELETE, visible disconnect error, and recovery/reopening. Its result file
remains marked failed because its final assertion required a disconnected
session to be reclaimed immediately; the session remained on the server after
reconnection. DELETE during disconnection is best effort, and that run did not
wait for the production idle timeout. Evidence:
`/var/folders/sx/sw22hsbn7n1_3v0vcd0l7c600000gn/T/xcast-docker-acceptance-c6cbdban/result.json`.
The harness now records the disconnected-session observation separately and
explicitly cleans up that session. The final rerun above passed the revised
harness and allow path.

Script inline refresh passed a native-session timing check: a no-argument
script ran initially and again after 9.99 seconds with a ten-second interval.
Evidence: `/tmp/xcast-script-inline-mnuycduv/result.json` and the isolated
data count. That test did not verify a visible output change in the interface.
A later native-window run verified accessible status output `Inline refresh 1`,
then `Inline refresh 2` after 10.12 seconds. Evidence:
`/tmp/xcast-script-inline-xuuqp6jd/result.json`, `first-output.json` and
`refreshed-output.json`; log `/tmp/xcast-inline-visible.log`.

Clipboard real-window acceptance did not pass: the target did not receive the
paste. Its test then detected a pasteboard `changeCount` conflict and declined
to overwrite the newer content; the original backup existed only in memory and
was lost when the process exited. Thus the test failed to restore the original
clipboard. The acceptance script now persists and syncs a private backup before
modifying the clipboard and retains it on failure. A later run reached the target
with PNG data, but multi-file paste failed full-format validation. Its durable
backup remains at `/tmp/xcast-pasteboard-backup-o1r1d7lo`; restoration was refused
after the unexpected representation change. This failure is under investigation;
neither full-format acceptance nor restored clipboard state is claimed for that
run. Two subsequent diagnostic runs restored their own starting clipboard and
verified every saved item/type byte; their private evidence remains at
`/tmp/xcast-pasteboard-backup-8pfs6zjh` and
`/tmp/xcast-pasteboard-backup-b6rlpjsx`. The first had complete standard file
types before XCast pasted; the second already lacked the second file's
`public.file-url` immediately after the fixture's initial write. Target-side
type and unavailable-data probes ruled out an omitted nil-data representation
in the latter run. This does not yet isolate a product defect. Cross-process
product-JXA writes to isolated named pasteboards passed, which does not establish
general-pasteboard acceptance. No later restoration recovers the original data
lost in the first historical test.

A subsequent system-pasteboard comparison with no XCast watcher reproduced the
second file's missing `public.file-url` using both `setData` and `setString`.
A further comparison delegated standard representations to `NSURL` through a
writing wrapper with a private ownership marker and reproduced the same failure.
Each of these later diagnostic runs restored and byte-verified its starting
clipboard. Named-pasteboard checks passed. This still does not identify the root
cause. A subsequent direct `writeObjects` call with unwrapped `NSURL` objects,
interleaved with separate random marker items, also lost the second file URL item.
All three markers remained and the original clipboard was restored and byte-verified.
The marker items may affect system behavior, so unmarked URL-only writing is
still untested. Private diagnostic evidence: `/tmp/xcast-pasteboard-backup-0dab7lbj`.
Five offline clipboard-format tests passed, including cross-process direct URL
writes on a named pasteboard and ownership rejection checks. Product clipboard
writing was unchanged; multi-file general-pasteboard acceptance remains open. See the
[clipboard guide](../../clipboard-history.md) for the diagnostic command.

Text expansion passed 14 real-window checks including synthetic Unicode keyboard
events, per-snippet disable/enable, editing a disabled keyword, local date/time
and existing boundaries; log `/tmp/xcast-text-window.log`. This does not cover
the physical keyboard layout or IME matrix.

Real-session checks passed launcher activation with Command-Shift-K and
persistence across restart, as well as background application indexing at
startup and periodic detection of additions and removals on the earlier bundle.
In a later collision test, the exclusive occupier remained alive, but the
expected warning was absent and fallback activation timed out. A later isolated
foreground fixture made ordinary activation and persistence pass. An independent
Carbon process experiment then showed ordinary registration returning success
for an exclusively occupied combination, while exclusive registration returned
error -9878. A locally patched `global-hotkey` 0.9.0 now registers exclusively.
After rebuilding, ordinary Command-Shift-K activation, restart persistence,
conflict warning and Alt-Space fallback all passed. Evidence directory:
`/var/folders/sx/sw22hsbn7n1_3v0vcd0l7c600000gn/T/xcast-hotkey-acceptance-q_z9wx33`;
log `/tmp/xcast-hotkey-acceptance-result.log`; executable SHA-256
`ade81682a4c900a94f287d8dcaa1a40b6ac205b0a780df6a65be5f260c486b0f`.
The fixture emitted a sandbox-extension warning, but all window and shortcut
assertions passed. The initial collision attempt had an invalid fixture and is
not counted as evidence.
These tests use isolated application data and require the built bundle and
macOS Accessibility access. The earlier Docker test exercised the deny path;
the final run above also passed the allow path.

`scripts/acceptance/local-offline.py` passed with an isolated data directory,
no account and macOS `sandbox-exec` denying IP networking. CLI acceptance
covered creating, searching and deleting notes, snippets and quicklinks, keyword
and per-snippet enable/disable, shortcut configuration, and preservation of
the local library after Docker refresh failed. Initial GUI attempts encountered
transient AX startup errors, a locked screen, and missing foreground activation.
After retrying startup and explicitly activating the test process, the complete
GUI rerun passed: with IP networking
denied and no account, the native GUI searched three types of local entries,
showed the Docker refresh error and resumed local search. CLI CRUD, settings
and fixture deletion also passed. The final deletion check permits application
index entries and confirms all fixture IDs are gone. Log: `/tmp/xcast-offline-gui.log`.

The [performance sample](../2026-11-10-local-performance/README.md) records
10,000 synthetic entries, 20 CLI invocations, 10 native GUI starts and 20 native
search observations. Native startup median was 326.25 ms and AX-input-to-result
median was 254.78 ms. It used a debug build and warm OS caches; AX automation
overhead is included, and physical typing latency was not measured.

The [remaining work](../../remaining-tasks.md) tracks real-window and hardware
acceptance, clean-Mac distribution, extension management, permissions and other
unverified cases. Historical evidence remains scoped to the version it tested.
