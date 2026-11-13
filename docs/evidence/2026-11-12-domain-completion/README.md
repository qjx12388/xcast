# Scoped domain completion — 2026-11-12

All eight deliveries in the [plan](../../domain-completion-2026-11-12.md) are
implemented and verified within the scope below. Local features require no
account. Existing databases/volumes, production Keychain credentials and unrelated
workspace changes were preserved. Native fixtures own their data/processes and
use per-process AX and mouse, without synthetic keyboard input. The combined
native fixture privately snapshots/restores all pasteboard formats.

## Results

| Domain | Verification | Evidence |
| --- | --- | --- |
| UI | Compact 680×440/dark, standard 750×475/light, spacious 900×600/dark; saved appearance/size; root, settings, actions, list/grid/detail/form; edit/submit and navigation | [compact](interface-compact-dark/result.json), [standard](interface-standard-light/result.json), [spacious](interface-spacious-dark/result.json) and PNGs alongside them |
| Search | 10,000 synthetic entries; token/multiword/reversed-word/typo/Unicode ranking, deduplication and nonsense queries | [Rust tests](rust-tests.log), `xcast-core/src/search.rs` tests |
| Calculator | 100-item persistence bound and same-tick recopy ordering; native copy, recopy, single deletion and clear | [debug native](domain-native/result.json), [release native](release-native/result.json), [history capture](release-native/calculator-history.png) |
| AI | Model discovery/allowlist, selected/default forwarding, unknown-model rejection before quota/provider; native streaming/follow-up/stop/retry, encrypted history, no-history, restart/deletion/clear | [server policy](ai-models/result.json), [native AI](config-ai/result.json) |
| Docker UX | Missing CLI, unavailable daemon and deadline unit probes; native ready/retry/connections pages | [Rust tests](rust-tests.log), [native result](release-native/result.json), [diagnostics](release-native/docker-ready.png) |
| Third-party ecosystem | Independent SDK GitHub public search in a real authenticated container; query/loading/retry/open/copy/session cleanup. Separate real-server regression covers submission, independent approval, signed discovery, install/update/remove, operations/concurrency/privacy/quotas | [GitHub](github-search/result.json), [image build](github-search/build.log), [registry regression](registry.log) |
| Private sync | Real Docker service, two isolated clients, favorites/aliases, offline changes, per-field merge, local-only shortcuts/usage, opaque encrypted IDs, key/revision/conflict/session regressions | [sync security](sync-security/result.json) |
| Localization | English/简体中文/繁體中文/日本語 General, Calculator and Docker pages; immediate language/size and restart persistence; catalog nonempty/placeholder tests | [debug](domain-native/result.json), [release](release-native/result.json), locale-prefixed PNGs in both folders |

`cargo test --workspace --quiet`: **57 core + 269 desktop + 9 server = 335 passed**.
JavaScript bridge/runtime/scaffold/example suite: **267 passed**, zero skipped.
See [Rust](rust-tests.log) and [JavaScript](js-tests.log) logs. Workspace debug
build and optimized standalone Release build passed; existing compiler/dependency
warnings remain. No secrets are included in these evidence files.

The independent example is [documented](../../../extensions/examples/github-search/README.md)
with build, connection, permissions and OCI submission instructions. Its current
manifest version is 0.1.0. GitHub acceptance uses the real public GitHub API;
rate limits/network availability remain external dependencies. Open/copy are
verified at the authenticated runtime host-request protocol; generic native
permission enforcement has separate prior acceptance. The new practical example
was not published as a permanent user-facing store release. Registry acceptance
uses disposable fixtures and validates the shared publishing/install pipeline.
`@xcast/sdk` is bundled repository source, not an npm release.

## Deployment and reproduction

The existing local Docker server was rebuilt/recreated without replacing its
database/registry volumes. [Service smoke](docker-service.json) confirms health,
console, catalog and authenticated model-route protection. The local service has
no AI provider/model configured. AI policy acceptance uses an owned loopback
provider with disposable account/team, removes those records and verifies SSE
forwarding; it does not establish commercial provider compatibility.

```sh
cargo test --workspace --quiet
node --test extensions/bridge/*.test.mjs extensions/runtime/*.test.mjs scripts/create-extension.test.mjs extensions/examples/github-search/search.test.mjs
python3 scripts/acceptance/domain-native.py /tmp/xcast-domain-native
python3 scripts/acceptance/config-ai.py /tmp/xcast-domain-ai
python3 scripts/acceptance/ai-models.py /tmp/xcast-model-policy
python3 scripts/acceptance/sync-security.py --output /tmp/xcast-sync-security
docker build -f extensions/runtime/Dockerfile --build-arg XCAST_EXTENSION=examples/github-search -t xcast-github-search:domain-20261112 extensions
python3 scripts/acceptance/github-search.py /tmp/xcast-github
python3 scripts/acceptance/store-registry.py
```

Run native fixtures serially on an unlocked Mac. For each layout, run
`interface-polish.py OUTPUT` with `XCAST_ACCEPTANCE_LAYOUT=compact|standard|spacious`
and `XCAST_ACCEPTANCE_APPEARANCE=dark|light`. Set `XCAST_ACCEPTANCE_BINARY` to the
Release bundle executable for Release native acceptance. Fixture stores are
temporary; `sync-security.py` and `ai-models.py` need the local Docker PostgreSQL
credentials from the private `.env`. They remove their own test accounts/teams.

[Release build](release/build.log) contains optimized executable, bundled Node,
helpers and bridge resources. [Copied-bundle acceptance](release/standalone.log)
verifies strict deep signing, actual bundled Node/worker execution with a restricted
PATH, persisted extension storage and GUI startup outside the checkout. The
pre-replacement backup is recorded in [backup metadata](release/backup.json).
[Installed verification](release/installed.json) records the replaced bundle, executable
hash and running process, with its root settings exposed at 750×475. The installed
bundle was relaunched with the existing user data and saved connection.
The bundle is ad-hoc signed; notarization was explicitly deferred.

## Boundaries and remaining work

Physical keyboard/IME, human VoiceOver, clean-Mac acceptance and notarization are
explicitly excluded. AX checks do not replace those reviews. Four-language
screenshots were visually inspected; native-speaker proofreading remains open.
The synthetic search corpus does not establish real-library latency or long-run
multi-display/Spaces behavior. UI customization is three size presets and the
existing appearance choices, not arbitrary themes.

AI supports selected conversation models and text streaming; tools/multimodal
and commercial-provider acceptance remain open. Retry replaces the last turn;
stopping ignores late responses but cannot guarantee provider cancellation or
avoid billing. History encryption is local-at-rest, not AI E2EE.

Private launcher sync needs matching stable entry IDs; application paths may
differ across Macs. Alias collisions require resolving a local conflict before
retry. Settings are E2EE only after explicitly enabling private encryption;
local SQLite and separate team/AI data remain outside private-sync E2EE.

Host permissions are capability checks, not an OS sandbox. Node extensions retain
network/filesystem access within their runtime/container. Host OAuth DNS resolution
is not itself bounded by the HTTP timeout. No npm SDK publication, actual external
maintainer onboarding, public TLS/remote operations, ecosystem usage scale or full
Raycast parity is claimed.
