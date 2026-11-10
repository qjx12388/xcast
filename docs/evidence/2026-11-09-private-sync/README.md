# Private sync — 2026-11-09

Scope: Keychain-authenticated private sync and explicitly opted-in background
sync against the existing local Docker service. Host: macOS 27.2 (26B123), arm64.
No server or bridge implementation changed. Delivery is local; no push, remote
deployment or GitHub Actions run.

## Implementation

- **Private Sync** exposes **Sync Now**, **Enable Background Sync** and
  **Disable Background Sync** using the existing native detail/action UI.
- Background sync defaults off, persists in SQLite and runs only while XCast is
  open. It starts when enabled and checks one minute after each completion or
  failure. Logout disables future automatic runs; in-flight work may finish.
- Credentials use the existing Keychain-first helper. Only an absent item can
  fall back to `XCAST_SYNC_TOKEN`; invalid/locked/unavailable items fail.
- An authenticated account UUID and server URL bind the database. A new token
  for that account is accepted. Legacy token fingerprints upgrade only with a
  matching token; mismatches retain data and refuse sync.
- CLI/background overlap is rejected with an OS-released `flock`. Pending
  payloads use a consistent SQLite snapshot. Remote conflict preservation and
  cursor advancement commit together, excluding concurrent local writers.
- Sync covers Quicklinks, Snippets and Notes. Tokens are not stored in SQLite.
  Local features remain available without an account.

## Checks

`cargo test --workspace --no-fail-fast` passed **225 tests**: 42 core, 179 desktop
and 4 server. New coverage includes persisted opt-in, conservative legacy binding,
atomic conflict/cursor updates, rollback, acknowledged-upload echoes with newer
local edits, concurrent edit/merge preservation, lock release/exclusion/symlink
rejection, endpoint encoding and action/disclosure state.

`cargo fmt --all --check`, `cargo clippy --workspace --all-targets` and
`scripts/bundle-macos.sh` passed. Clippy retains existing warnings. The resulting
development bundle passes `codesign --verify --deep --strict`. Executable SHA-256:

```text
70646ae6e9fe44b6e62d812112683efb913b4b51caeb940df223e610b00f2491
```

[Validation log](validation.log) records the commands and test summaries.
The unchanged bridge suite was not repeated.

The Docker-backed [acceptance script](../../../scripts/acceptance/private-sync.py)
uses two uniquely named disposable accounts, an isolated Keychain service and
temporary desktop directories. It verifies Keychain-only sync, new login tokens
for the same account, two-desktop round trips across all three collections,
deletion propagation, Keychain precedence, invalid-Keychain fallback rejection,
different-account data/cursor/binding retention, offline retention/retry,
cross-process exclusion, legacy upgrade, unauthorized credentials, persisted
opt-in and logout disabling. [Results](result.json) include fixture cleanup.

The serial [scheduler fixture](../../../scripts/acceptance/private-sync-window.py)
launches the actual native app against a local proxy forwarding to the Docker
API. Its `--scheduler-only` mode uses CLI settings and independent request/SQLite
observations, without interacting with windows. It checks default-off network
silence, offline retention, a real one-minute automatic retry, no requests for
65 seconds after disabling, re-enabling and automatic sync after an opted-in
restart. The measured retry interval was **60.603 seconds**, within the asserted
59–80 second range. The timer is not shortened. See [scheduler results](scheduler/result.json)
and the [sanitized request trace](scheduler/requests.json), which contains only
methods, paths, elapsed times and offline flags. No credential headers are saved.

Reproduce against the already running local Compose project after rebuilding:

```sh
python3 scripts/acceptance/private-sync.py --output /tmp/xcast-private-sync --scheduler-only
```

Only owned GUI processes, accounts, Keychain entries and temporary data are
removed. Existing user data, the normal Keychain session and unrelated Docker
containers remain untouched. No permanent account is provisioned.
Final checks found both Compose services healthy and zero remaining accounts.

## Native-control gate and limits

The full `--native` attempt stopped at the existing unlocked-session preflight,
before launching any window: “Unlock the macOS session before window acceptance;
locked windows can return stale screenshots.” The [attempt log](native-acceptance.log)
records that gate. Scheduler observations do not establish visible action,
search, keyboard or screenshot acceptance. On an unlocked Mac, run serially:

```sh
python3 scripts/acceptance/private-sync.py --output /tmp/xcast-private-sync-native --native
```

Background work stops when XCast exits. Disabling/logout may allow an in-flight
run to finish. The configured server URL must be present before launch; the app
does not load `.env` automatically. Original-token access or a separate data
directory is required for a mismatched legacy binding; never bypass it by
deleting the binding. There is no end-to-end encryption or device/session
management. Real locked/unavailable-Keychain behavior was not induced by locking
the user's Keychain. Production signing, notarization, clean-Mac/cross-version
execution and hosted SaaS remain outside this local delivery.
