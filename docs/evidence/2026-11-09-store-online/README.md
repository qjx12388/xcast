# Online Store and release workflow — 2026-11-09

Implemented signed online catalog/search/install/update/remove, offline installed
management, local unregistration, authenticated registry publishing, and a
production macOS packaging/signing/notarization workflow. This evidence does not
certify production release readiness or native UI acceptance.
Log copies have trailing whitespace normalized.

Follow-up: [Store native UI acceptance](../2026-11-09-store-native-acceptance/README.md)
now passes on a later corrected bundle. The blocked native state below records
this delivery's original result; production signing remains open.

## Automated checks

- `cargo test --workspace -- --test-threads=1`: **34 core, 171 desktop, 4 server**
  passed; [workspace.log](workspace.log). Includes archive metadata bounds,
  signature/freshness checks, installer rollback/recovery, worker exclusion,
  SemVer precedence, local source preservation and packaged runtime discovery.
- `npm test` in `extensions/bridge`: **250/250** passed;
  [bridge.log](bridge.log). The bridge sources were not changed after this run.
- `python3 scripts/acceptance/store-registry.py`: passed against its disposable
  PostgreSQL container; [registry.log](registry.log). Checks exact catalog
  signature, authenticated publishing, anonymous download, ownership,
  immutability, malformed archives, latest version, and desktop CLI signed
  catalog/search/install/update/remove. It builds server and desktop first.
- Workspace all-target Clippy passed with existing warnings;
  [clippy.log](clippy.log). Formatting, Python compilation, shell syntax and
  entitlement plist validation passed; [static.log](static.log).
- Debug app build and ad-hoc signature verification passed;
  [bundle.log](bundle.log), [binary-sha256.txt](binary-sha256.txt).

## Native and production gates still open

The first online native test reached the install action but no confirmation
appeared: prompt creation synchronously reborrowed the input callback's window.
Prompt creation now runs in the asynchronous callback, with cancellation/window
failure handling and a view-generation check before mutation. An independent
static review found no further concrete blocker in that flow or packaged runtime
discovery; this does not substitute for execution.

The corrected native scenario could not run because the Mac session is locked;
[native-blocked.log](native-blocked.log). Both online and local scenarios in
`scripts/acceptance/extension-store-window.py` still need to pass on the corrected
bundle. No screenshots from an earlier binary are presented as final acceptance.

`security find-identity -v -p codesigning` reports **0 valid identities**;
[signing-identities.log](signing-identities.log). Production mode fails closed
without the required Developer ID identity; [production-preflight.log](production-preflight.log).
The workflow packages the bridge, portable Node and four native helpers, signs
the nested executables, requires accepted notarization, staples and verifies the
result. Actual Developer ID signing, notarization, Gatekeeper, hardened-runtime
execution and a clean-Mac run have not passed. See [release instructions](../../macos-release.md).

## Scope and limits

Catalog browsing and local use need no account. Signatures authenticate registry
metadata, not extension safety. Workers can request host-mediated actions and data;
file read isolation depends on Node permissions. Saved extension data and local
source folders are preserved on removal. Journal recovery covers process
interruption, without a power-loss durability guarantee. Decoder limits cover
metadata as well as file bytes, but one metadata record may allocate up to the
total decompression budget. Desktop catalog responses are capped at 4 MiB; server
catalog growth is not capped or paginated yet.

No live registry deployment, push or GitHub Actions run was performed. The optional
Chrome native messaging installer still references the source checkout and is
outside this extension worker packaging check. Cross-version macOS and physical
device coverage were not repeated.
