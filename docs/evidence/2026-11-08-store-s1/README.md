# Extension Store S1: package schema and index verification

The user deferred unfinished Phase B acceptance and requested the next phase.
The [deferred-work ledger](../../phase-b-deferred-2026-11-08.md) preserves those
limits; S1 does not close them.

## Implemented contract

`xcast-core` exports `StorePackageManifest` and `verify_store_index`. The wrapper
is separate from an extension's existing `package.json`. No extension loading,
registration, sandbox, account requirement or desktop UI behavior changes.

| Field | Contract |
| --- | --- |
| `name` | Lowercase ASCII letters/digits/`-`/`_`, beginning with a letter or digit; Store namespace rule only |
| `publisher_account_id` | UUID, matching existing server account identifiers |
| `version` | Exact semantic version, including optional prerelease/build metadata |
| `sha256` | 64 lowercase hexadecimal characters |
| `size_bytes` | Positive unsigned 64-bit size; publish/install caps belong to later steps |
| `min_xcast_version` | Exact semantic version; compatibility enforcement belongs to the installer |
| `tarball_path` | Root-relative ASCII path; nonempty segments containing letters/digits/`-._~+`; no dot segments, URL authority, escapes, query or fragment |

All fields are required. Deserialize with Serde, then explicitly call
`StorePackageManifest::validate()` for the string and size constraints. This
method does not inspect tarballs or authenticate publisher ownership.

`verify_store_index(index, signature, public_key) -> bool` takes exact raw index
bytes, a raw detached 64-byte Ed25519 signature and a trusted raw 32-byte public
key. It uses `ed25519-dalek::VerifyingKey::verify_strict`; malformed lengths,
invalid signatures and weak-key forgeries return false. JSON formatting changes
invalidate the signature. Callers must verify **before** parsing/trusting the
index and must obtain the trusted key independently of that response.

S1 authenticates bytes only. It does not validate JSON, enforce version
compatibility, detect an old but correctly signed index, verify downloaded
tarball bytes, restrict HTTP redirects, or provide extraction safety. The path
schema constrains the initial URL path only. No network calls or signing-key
configuration are introduced. No production key was invented or installed.

Direct dependencies added: `semver` 1.0.28 with Serde, `ed25519-dalek` 3.0.0;
`uuid` reuses the workspace dependency. Exact resolutions are in `Cargo.lock`.
No archive dependencies are added before the extraction milestone.

## Validation

The core tests cover all seven required fields, malformed UUID/semver/size
values, slug/hash/path validation, valid/tampered/wrong-key signatures,
reformatted JSON, malformed crypto inputs, a weak-identity-key forgery, and the
independent RFC 8032 empty-message test vector. See the retained command logs
and [separate review](review.md).

All final checks passed:

- [Core tests](core-tests.log): 32 passed, including eight Store tests.
- [Core build](core-build.log): passed with the locked dependency graph.
- [Clippy](core-clippy.log): all core targets, `-D warnings`, passed.
- [Formatting](fmt.log): workspace formatting passed.

The [initial RFC-vector fixture failure](core-tests-vector-transcription-failed.log)
is retained: a copied signature had one extra hexadecimal digit. Correcting the
fixture to the RFC value passed the same assertion; verifier code was unchanged.

S2 registry reads are next. Publishing, install/update/remove, the discovery UI,
key provisioning and freshness/rollback policy remain pending; paid access
requires the roadmap's later product decision. Full workspace/bridge and native
GUI acceptance are not repeated for this pure core-only increment.
