# Sharing revocation acceptance — 2026-11-09

Passed workspace, Docker integration and native sharing acceptance on the local
arm64 Mac. New imports retain provenance; explicit revocation sync removes only
unchanged tracked copies. See [operating instructions](../../self-hosting.md).

## Reproduction

```sh
cargo test --workspace
cargo clippy --workspace --all-targets
scripts/bundle-macos.sh
codesign --verify --deep --strict --verbose=2 target/debug/bundle/XCast.app
python3 scripts/acceptance/store-registry.py --docker --native-output /tmp/xcast-revocation-native
cargo fmt --all --check
git diff --check
```

The workspace passed core **37/37**, desktop **176/176**, server **4/4**. Clippy
completed with existing warnings. The development bundle builds and its ad-hoc
signature verifies. Formatting, Python syntax and whitespace checks pass.
Retained logs have trailing whitespace removed:
[workspace](workspace-tests.log), [Clippy](clippy.log), [bundle](bundle.log),
[signature](codesign.log), [Docker acceptance](docker-acceptance.log).

## Checks

Core tests verify persistent provenance, duplicate imports, account/team
isolation, unchanged-copy deletion and private sync tombstones. Edited entries,
custom Quicklink metadata and snippet keywords survive and detach from tracking.
Independent entries survive; deleting an entry removes its provenance. Desktop
tests reject malformed/duplicate catalog IDs and verify action availability,
including an empty team list.

Docker acceptance builds the actual Compose image and exercises its isolated
PostgreSQL database. Sharing checks verify source deletion, membership loss,
duplicate tracked-copy cleanup, account switching, failed login/offline safety,
uppercase UUIDs, original-entry preservation and `Cache-Control: no-store` on
successful and rejected requests. Registry signature, publish/download,
ownership, versions, catalog/search/install/update/remove, exact 500-item limit,
restart persistence and stable signing key checks also pass. The harness removes
only its own temporary containers and volumes.

The native flow verifies team selection, sync from the team screen, catalog
search, audience/revocation explanation, explicit publication, tracked import,
selected share removal, and explicit sync. API/database assertions verify exact
imported content, preservation of existing entries and removal of the revoked
unchanged copy. The accepted binary SHA-256 is recorded in
[result.json](native/result.json). The test uses an isolated data directory and
acceptance Keychain service; captures contain only its owned window. The owned
process stops and the keyboard input source is restored afterward.

- [Publication and revocation explanation](native/publish-form.png)
- [Sync available from team selection](native/team-revocation-sync.png)
- [Revoked imported copy removed](native/revocation-sync.png)

Screenshot review confirms that the explanation is readable and the result
reports **1 removed · 0 edited copies kept**. The native harness compares item
content as well as counts. Opening the GUI indexes applications, so the outer
revocation assertion compares Quicklinks/Snippets against their original set.
Tokens, signing seeds, databases and helper binaries are excluded from evidence.

## Limits

Cleanup requires an explicit sync while connected to the importing account and
server. Older independent imports, edited/customized copies, exported text and
backups cannot be forcibly recalled. Tracking stays on the importing device;
private account sync can propagate tombstones for the same local entry ID.

The bridge is unchanged and its tests were not repeated. Apple distribution
signing/notarization, Gatekeeper, clean-Mac/cross-version acceptance and a remote
deployment were not performed. Delivery is a local development bundle; no push
or Actions run was performed.
