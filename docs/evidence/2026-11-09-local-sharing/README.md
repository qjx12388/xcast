# Local Docker and sharing acceptance — 2026-11-09

**Passed** the Docker registry/sharing integration, native sharing flow and native
server integration on macOS 27.2 (26B123), arm64. This delivery implements the
user-selected local Mac + Docker scope with both extension and team-item sharing.
See [setup and operating instructions](../../self-hosting.md).

## Reproduction

```sh
cargo test --workspace
(cd extensions/bridge && npm test)
cargo clippy --workspace --all-targets
scripts/bundle-macos.sh
python3 scripts/acceptance/store-registry.py --docker --native-output /tmp/xcast-sharing-native
python3 scripts/acceptance/store-registry.py
```

The workspace passed core **35/35**, desktop **175/175**, server **4/4**;
the bridge passed **250/250**. Clippy passed with existing warnings. Formatting,
Python compilation, whitespace checks and strict ad-hoc bundle verification also
passed. Retained logs have trailing whitespace removed. See [workspace](workspace-tests.log), [bridge](bridge-tests.log),
[Clippy](clippy.log), and [bundle](bundle.log) logs.

## Service and registry

[Docker acceptance](docker-acceptance.log) built and started the actual Compose
image with an isolated database, file secret, tokens and randomly assigned
loopback ports. It verified health/migrations and signing-key access as the
non-root container user. Registry checks cover signed metadata, publishing,
anonymous downloads, authentication, ownership, immutable increasing versions,
malformed archives, catalog search and desktop install/update/remove.

Sharing checks cover unauthenticated/nonmember rejection, membership grants,
Quicklink/Snippet snapshots, rejection of executable kinds, unsafe URL schemes
and oversized targets, publisher/admin removal rules, CLI publish/list/import/
remove, fresh copy IDs, preservation of local originals and independence from
private sync. Membership revocation blocks subsequent list/get/publish/import;
already imported copies remain. A separate team accepts exactly 500 snapshots
and rejects the 501st. Restarting the API preserves the registry, teams, shared
snapshot and signing key. The harness rediscovers ephemeral ports after restart.

[Native server acceptance](host-acceptance.log) verifies the same registry and
sharing operations against the host executable and disposable PostgreSQL.
Each harness removes only its own temporary containers/volumes. No user session,
production data or real registry was used.

## Native window

The [native result](native/result.json) records the accepted executable SHA-256:
`56f21d848fcb5ac369fef0efbe792c557576ca69b52329e184400bd44c443fe7`.
The app used an isolated data directory and randomly named acceptance Keychain
service. Only its owned window was captured. Keyboard source was restored and
the owned process stopped afterward. Tokens, private seed, databases and helper
binaries are excluded from this evidence.

The serial native flow verified root discovery → team → catalog → explicit
publish form → Command-Return publication → Command-Shift-Return back → search
by URL → Return import → selected member-share removal. API and local database
assertions verify publication/removal counts, the exact imported URL, preservation
of all original items and retention of local copies after remote removal.

- [Audience and selected item](native/publish-form.png)
- [Successful publication](native/published.png)
- [Search isolates the intended URL](native/filtered.png)
- [Successful local import](native/imported.png)
- [Remote snapshot removed](native/removed.png)

Screenshot review caught a real search bug in host-rendered SaaS lists. Filtering
now uses the original snapshot and resets selection while retaining the matching
actions. A unit regression and exact-URL native assertion cover this behavior.
An earlier harness failure came from OCR line wrapping; marker comparison now
normalizes whitespace. Native actions use their advertised keyboard shortcuts.

## Limits

This is a local development bundle with ad-hoc signing and checkout/Node runtime
dependencies. Apple distribution signing/notarization, Gatekeeper, clean-Mac and
cross-version testing are deferred. Earlier Store UI acceptance is recorded
[separately](../2026-11-09-store-native-acceptance/README.md) and was not repeated
for this sharing change. No remote deployment, HTTPS setup, push or Actions run
was performed.

Shared items are readable by the server operator. Removing shares or team access
does not recall imported copies. Registry signatures authenticate metadata, not
extension safety: Node restrictions and host-mediated operations are not an OS
sandbox. Existing unrelated compatibility gaps remain outside this delivery.
