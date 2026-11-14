# Observed Greek and punctuation coverage

The [native reference record](reference.md) sampled 118 Unicode-name queries in
installed macOS Raycast 2.12.1.0. It confirmed 100 selected first matches: 68 Greek
characters, 19 ASCII punctuation/symbol characters and 13 other punctuation
characters. The [exact-match corpus](reference-exact-matches.json) records their
queries, labels and exact characters; [raw observations](reference-native.json)
retain ambiguous and negative results. The installed version was not independently
established as the latest available release. Negative queries do not prove absence.

XCast adds the 95 missing characters from this corpus to its pinned Unicode 17 /
CLDR 48 generator. Five were already present. All four catalogs now contain
11,472 unique sequences, and their previous 11,377 rows remain byte-for-byte
prefixes in the same order. New English names use the observed labels in the
catalog's lowercase convention; differing UnicodeData names remain aliases.
`full stop` therefore finds the displayed `period`. The separately supported
`period` query is an XCast behavior, not a newly observed Raycast query.

Exact observed aliases take precedence over name matches, correcting `solidus`
→ `/`, `commercial at` → `@` and `reverse solidus` → `\`. Other query ranking
retains its relative order. Exact character queries and device-local favorite
priority remain supported; custom keywords, usage and pins retain their exact
sequence ownership. This does not establish ordering under all reference usage
histories. Letters and Punctuation are XCast category assignments; their exact
Raycast category semantics remain unverified.

Each non-English catalog has 4,493 source name annotations, 4,473 source keyword
rows and 6,979 English fallback rows. The expansion adds no network or account
requirement. Glyph availability depends on installed fonts.

## Checks

- Generator: **5 tests passed**, covering observed names/aliases, locale alignment,
  unique IDs, append-once behavior, source validation and fallback.
- Core: **77 tests passed** and build passed. All 100 observed name queries now
  assert the expected first result; exact character queries are checked in all
  four locales. A preference regression preserves favorite/custom keyword priority.
- Direct comparison against the preceding commit confirms that each catalog
  appends exactly 95 rows without changing any previous row.
- Desktop: **294 tests passed** and optimized build passed. The [full macOS
  picker acceptance](macos-acceptance.md) passed against SHA-256
  `e89454656131b1e5f0ff5debda246f1785f8b19d58b34038d6f451f1f34481c4`.
  It covers 16 named-query copy/Unicode/usage cases, the three corrected aliases,
  Letters/Punctuation filters and Japanese fallback, plus the existing grid,
  tone, pin, keyword and disposable-target paste workflow. The clipboard was
  restored and verified; [machine-readable results](macos-acceptance.json).
  The retained [eight-column screenshot](macos-grid-8.png) was visually reviewed.
- Preview: **29 library and 31 binary tests passed**; host and optimized Linux
  ARM64 builds passed. The [full X11 acceptance](linux.md) passed all 17 reported
  checks on SHA-256
  `28b2b79cf6fb386492e2449b6982b98d6ee2ac30aa8ea8159a151871fa605ce9`,
  including 20 named-query ordinary/Unicode copy cases, exact usage, aliases and
  pin/custom-keyword identity. The [transcript](linux.txt) and reviewed
  [period screenshot](linux.png) retain the result. This used Docker, virtual X11
  and software Vulkan, not physical Linux hardware or Wayland.

## Reproduce

Run `python3 scripts/generate-emoji-symbols.py --source-dir <verified-source-dir>`
with the pinned Unicode/CLDR inputs described in the [catalog source guide](../../../crates/xcast-core/data/README.md).
Run `python3 -m unittest discover -s docs/evidence/2026-11-14-r2-emoji-localization`
and `cargo test -p xcast-core` for generator/core acceptance. Native client harnesses
are `scripts/acceptance/emoji-symbols-window.py` and
`scripts/acceptance/cross-platform-linux.py`.

## Open gates

This bounded sample does not establish full Greek, punctuation or Raycast catalog
parity. Apostrophe was visible but its selected label was not verified and was
not inferred. Remaining reference categories, aliases, localized behavior,
undocumented ordering and AI suggestions remain open. The [next AI slice reference](ai-next-reference.md)
separates documented no-match/Tab triggers and keyword saving from unverified
provider, account and default-setting behavior. Native Windows validation
remains open by user choice after GitHub Actions billing/spending limits blocked
execution. Physical IME, human screen-reader, physical Linux and Wayland acceptance
are unverified; desktop glyph rendering depends on installed fonts.
