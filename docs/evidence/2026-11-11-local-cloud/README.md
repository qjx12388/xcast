# Four languages and local Docker cloud — 2026-11-11

The installed native client supports English, 简体中文, 繁體中文, 日本語 and
following the system language. Local Docker provides the account API, PostgreSQL
and OCI registry. The real OCI publishing, discovery, installation, execution and
update loop passed. Local launcher features still require no account.

## Installed and connected

- API: `http://127.0.0.1:8787`; OCI registry: `localhost:5002`.
- `scripts/local-cloud.py --connect` completed; saved cloud configuration matches
  the generated connection artifact. Connecting does not enable background sync
  or upload the user's library.
- The installed app is `target/release/bundle/XCast.app`. Its previous version
  and cloud configuration were backed up under `target/local-cloud-backup-20261111/`.
- [Installation record](installed.json) and [native result](native/result.json)
  record the same executable SHA-256:
  `a17b9261ba1a8707b8d769fd5036311bc96b358eca0f0dc4cf496080fc51794e`.
  Both staged and installed bundles passed strict deep signature verification.
  This is an ad-hoc signature, not Apple notarization.

## Passed checks

| Check | Result / evidence |
| --- | --- |
| Full Rust workspace after Keychain unlock | 312 passed: core 54, desktop 253, server 5; none filtered; [log](rust-tests-unlocked.log) |
| Private account sync on the installed production executable | Keychain-only auth, two-desktop changes/deletion, account isolation, real network failure/retry, concurrency exclusion, legacy binding, logout and opt-in settings passed; [result](private-sync-unlocked/result.json), [log](private-sync-unlocked.log) |
| JavaScript | 263 passed; [log](js-tests.log) |
| Isolated Compose catalog, sharing and archive Store | Passed auth, ownership, digest pinning, immutable versions, concurrent publish, signed discovery, revocation, offline safety and restart persistence; [log](compose.log) |
| Native language settings, localized search and restart | All four languages and system selection passed; [result](native/result.json) |
| Native cloud form | URL validation and persistence without environment URL passed; [result](native/result.json) |
| Native OCI install, command execution and update | Real signed digest install and update, including restart persistence, passed; [result](native/result.json) |
| Copied standalone app | Signature, bundled Node/bridge, isolated extension and GUI process passed; [log](standalone.log) |
| Build | Latest production source passed debug and release builds; [debug](debug-build.log), [release](release-build.log) |
| Setup helper | `python3 scripts/local-cloud.py --self-test` passed idempotency, secret preservation and file-mode checks |
| Acceptance scripts / dialogs | Changed Python scripts compiled; four changed AppleScript preference dialogs compiled with `osacompile` |

Screenshots: [简体中文](native/settings-zh-CN.png),
[繁體中文](native/settings-zh-TW.png), [日本語](native/settings-ja.png),
[English](native/settings-en.png), [running extension](native/container-running.png),
[updated extension](native/container-update.png).

The native Cloud Services save path needed the existing local-settings form
marker so that visible edits reached the shared field updater. Native acceptance
now checks saved values and restart persistence.

An earlier workspace run hit an OAuth test's close-and-rebind port race; it is
retained in [the original log](rust-tests.log). The reservation test now checks
listener ownership, consumption and expiration without assuming a released
ephemeral port remains available. The latest 309-test run includes this change.
Only test code changed after the installed production executable was built.

## Keychain checks completed after unlock

The user unlocked the login Keychain locally. Both previously blocked tests now
pass in the full workspace run:

- `extension::tests::oauth_service_refresh_and_retry_through_sandboxed_worker`
- `extension::tests::password_preferences_migrate_to_keychain_without_plaintext_storage`

The private-sync run also passes on the unchanged production executable. Its
owned fixture accounts are removed; the user's normal account/session is not
touched. The harness bounds subprocess waits and attempts account cleanup even
if Keychain cleanup times out.

The earlier blocked [private-sync log](private-sync.log) and
[309-test partial run](rust-tests-without-locked-keychain.log) remain historical
evidence. Recreating malformed Keychain records using the `security` CLI caused
cross-executable access prompts even after unlocking. Those malformed records
are now created and checked by an isolated host test process with its own
Keychain service; no production ACL is weakened. The new
`session::tests::keychain_errors_never_fall_back_to_environment` test covers empty
legacy records, invalid tokens, server binding, valid-Keychain precedence and
missing-item fallback through the real credential-selection function. A child
process isolates its environment from parallel tests, and its item is removed.
The old fixture also incorrectly expected logout with malformed credentials to
succeed, although logout correctly reports remote revocation failure after
clearing the local item.

The offline fixture now retains the original server URL and uses an unreachable
proxy. It asserts a network request error and unchanged local database, followed
by a successful retry. Changing the server URL would instead exercise credential
binding and would not establish offline behavior.

Reproduce:

```sh
cargo test --workspace
XCAST_ACCEPTANCE_BINARY="$PWD/target/local-cloud-final/XCast.app/Contents/MacOS/xcast-desktop" \
  python3 scripts/acceptance/private-sync.py --output target/private-sync-recheck
```

## Scope limits

The registry is loopback-only and unauthenticated at the OCI transport layer;
catalog publication requires an account and catalog signatures are verified.
This verifies a local extension publishing loop. Remote TLS, registry auth,
moderation, hosted operations and an established third-party ecosystem remain
outside this local deployment. See [self-hosting](../../self-hosting.md) and
[extension registry](../../extension-registry.md) for the actual contract and
extension permission boundary.

Translations cover host-authored controls and built-ins; user content, application
names, extension text and raw external diagnostics keep their original language.
Human translation review, physical keyboard/IME coverage and complete human
VoiceOver testing remain open. The application is not notarized.
