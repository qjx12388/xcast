# Nested snippets source review

Reviewed core reference and argument parsing, catalog lookup, substitution
boundaries and limits; desktop launch, argument and automatic-expansion paths;
and portable launcher preparation and argument submission. The existing CLI
snippet commands store or transfer literal content; they do not execute snippet
expansion. This review did not use the host GUI, clipboard or Keychain. No
remaining material source-review finding was identified in the reviewed slice.

## Findings resolved during review

- A quoted reference name containing argument syntax could be parsed as a
  separate argument. Reference names are now masked for argument discovery,
  while argument attributes remain literal metadata.
- The initial masking helper also accepted an invalid `{snippetname=...}`
  prefix, allowing an argument formed across an insertion boundary to escape
  the boundary check. It now requires the same whitespace boundary as the
  reference parser, with a regression case for that bypass.
- Automatic expansion initially reloaded the full catalog for each enabled
  keyword, and a later two-query approach could observe different database
  snapshots. A single joined query now supplies both enabled roots and the
  complete snippet catalog for a refresh.

The resolver requires a unique exact title, inserts only leaf snippets, and
rejects references formed across insertion boundaries. Reference-bearing
templates are limited to 128 references and 1 MiB of resolved text. Desktop
and portable forms retain the resolved text through submission; dynamic
placeholders still pass through the existing platform-specific privacy and
rendering checks. These are XCast implementation boundaries, not established
claims about Raycast's undocumented behavior.

## Acceptance limits

This is a source review, not native GUI acceptance. The public
[Raycast reference](reference.md) does not establish exact lookup,
duplicate-name, malformed-input, placeholder evaluation or cycle behavior;
controlled native comparison remains open. macOS native interaction and
Windows native verification also remain open. Windows CI was blocked by
billing or spending limits, and the user chose to leave that gate open.
Package checks and any isolated GUI acceptance are reported separately.

## Reviewed source SHA-256

```text
94f6d531451b54a8005b1458c132f26490d96fb123c57c44b3e794bf4f9e43fd  crates/xcast-core/src/arguments.rs
d5a58b5ebfd35f066d2971e3fa5cc863d9795630242bf8949254c186ab8d84e9  crates/xcast-core/src/text_expansion.rs
8d58c4dfabf87c063ecb331ef347c659f8d3e36271808592142e29e8b4b82ab5  crates/xcast-desktop/src/main.rs
8b199b4c0e52d70ce943be531d4db296b8b08066fb879227f0363fc9e0688e25  crates/xcast-launcher/src/main.rs
207d0d6dded422b6eca80ba29459c7048c39db1d31a2a1e1c6d631b839e4e74d  crates/xcast-launcher/src/snippet.rs
```
