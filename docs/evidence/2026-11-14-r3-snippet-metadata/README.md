# R3 snippet metadata foundation — 2026-11-14

This slice supplies a storage and transfer foundation. It does not close R3,
implement a tag editor/filter or define rich snippet bodies. The
[primary-source comparison](reference.md) distinguishes documented Raycast
behavior from the still-unverified runtime details. See the
[content contract](../../content-documents.md) and
[decision](../../adr/0001-versioned-content-documents.md).

## Delivered behavior

- Strict legacy/v2 content documents preserve exact tag labels and requested
  snippet keywords. Empty metadata keeps the old wire shape; unsupported
  versions and fields fail decoding instead of silently losing metadata.
- Atomic saves, metadata-only dirty tracking, pending snapshots, sync conflict
  copies, tombstones and shared-import revocation include metadata.
- A one-time migration queues existing local keywords for metadata transfer;
  legacy remote edits preserve them in conflict copies, and reopening after an
  acknowledgement does not requeue the entry.
- Received duplicate keywords remain saved but inactive for automatic expansion.
  Explicit local assignment rejects collisions; both snippet editors, native
  import status and CLI import warnings identify inactive keywords. The portable
  editor preserves an unchanged deferred keyword while editing content or tags.
  Disabled expansion state stays
  device-local and survives deferred registration and conflict copies.
- Content sync validates downloaded collections before content merges/uploads.
  Private E2EE wraps the complete document in its existing authenticated envelope.
- Team v2 endpoints preserve documents and enforce existing membership, publisher
  and owner boundaries. Client publication/fetch/list/import use v2 with no v1
  fallback. Legacy catalogs fail with an upgrade error when a versioned item is
  present, preventing unsupported items from looking revoked.

## Verification

Automated logs and the repeatable disposable-database HTTP script are retained
in [automated](automated/). Package checks use synthetic fixtures and isolated
temporary stores. No host macOS GUI, clipboard or Keychain interaction was used.
The HTTP script starts its own PostgreSQL 17 container and loopback server,
provisions synthetic identities, and removes the container when finished.

| Check | Result | Evidence |
| --- | --- | --- |
| macOS core tests/build | 92 tests passed; build passed | [test](automated/core-test.log), [build](automated/core-build.log) |
| macOS native desktop tests/build | 311 tests passed; build passed | [test](automated/sharing-client-test.log), [build](automated/sharing-client-build.log) |
| macOS portable launcher tests/build | 72 tests passed; build passed | [test](automated/macos-launcher-test.log), [build](automated/macos-launcher-build.log) |
| macOS server tests/build | 11 tests passed; build passed | [test](automated/server-test.log), [build](automated/server-build.log) |
| Isolated PostgreSQL 17 + real HTTP | 17 checks passed | [script](automated/server-http.py), [output](automated/server-http.log) |
| Linux ARM64 core/launcher/server tests/build | 112 / 78 / 11 tests passed; all three builds passed | [commands, environment and source hashes](automated/linux-readme.md) |

macOS checks used Rust 1.99.1 on ARM64. All builds here are development builds,
not release packages. [Source hashes](SOURCE_SHA256SUMS) and
[macOS artifact hashes](ARTIFACT_SHA256SUMS) identify the verified source and
binaries independently of the later commit that includes this evidence.
[Evidence hashes](SHA256SUMS) cover the retained files. The sync-focused logs were captured before the final
core fixes; the final full desktop suite above reruns those tests against the
final core source.

## Limits and remaining gates

Tag UI, exact tag normalization/management/filtering, rich editing/paste/expansion
and Raycast file import/export remain open. Existing Quicklink icon/application
metadata is outside this new transfer contract. Native Windows verification
remains open by user choice after Actions billing blocked it.

Same-profile downgrades are unsupported: older code can write the local database
without understanding the new side tables. Older separate-profile clients reject
the versioned wire shape; this is not protection against arbitrary API writers.
The 64 MiB aggregate content staging cap fails safely but blocks progress for a
larger backlog. Encryption tests exercise authenticated envelopes, not native
Keychain or server-encryption migration end to end. Existing malformed or overly
large expansion bodies with a keyword fail transfer with recovery instructions;
removing the keyword preserves the plain-text body and allows transfer again.
