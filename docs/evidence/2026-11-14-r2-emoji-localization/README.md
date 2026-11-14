# Localized emoji catalog sources

The bundled catalog uses Unicode 17.0 data and CLDR 48's base and derived annotations, distributed under the [Unicode license](../../../crates/xcast-core/data/UNICODE-LICENSE.txt). The generator verifies individual XML SHA-256 hashes from the official [CLDR 48 core archive](https://www.unicode.org/Public/cldr/48/core.zip) before use; the archive itself has SHA-256 `06c7c698d6fd8d67cefac15a0206b0109b00e0ef1636f86f84449fa959561f74`. Existing English source hashes and catalog remain unchanged.

Reproduce with `python3 scripts/generate-emoji-symbols.py`. For offline generation, use `--source-dir` with the Unicode inputs and all eight `common-annotations-<locale>.xml` / `common-annotationsDerived-<locale>.xml` files for `en`, `zh`, `zh_Hant`, and `ja` (slashes in archive paths replaced by hyphens). Run generator regression checks with `python3 -m unittest discover -s docs/evidence/2026-11-14-r2-emoji-localization`.

The counts below describe the localization slice before the later [symbol coverage expansion](../2026-11-14-r2-symbol-coverage/README.md), which increased each catalog to 11,472 entries (4,493 source TTS, 4,473 source keyword rows, 6,979 English fallback rows). The shared generator regression checks now use the expanded catalog.

Each locale TSV has 11,377 rows in original catalog order: exact symbol, localized TTS name or original English name, and space-separated localized keywords. Per locale, 4,468 catalog rows have a source TTS annotation, 4,448 have source keyword annotations, and 6,909 have no source TTS annotation and use the English name. These counts measure source annotation presence, not whether the localized text differs from English. CLDR's six files contain no inheritance markers; root annotation files are empty. The generator ignores an explicit `↑↑↑` marker and falls back to the English name if no local name is present; it does not implement general CLDR parent inheritance. It rejects mismatched hashes, conflicting annotations after FE0F normalization, and control characters. Lookup ignores FE0F while stored/output symbols retain their exact Unicode sequences. The catalog has 202 groups with multiple exact values sharing an FE0F-normalized annotation key.

Examples in source annotations: 😀 is 嘿嘿 / 笑臉 / にっこり笑う; ∑ is N元求和 / n 元求和 / 総和 for simplified Chinese / traditional Chinese / Japanese. ❤️ uses the source key ❤. The Japanese source lacks ¦, which keeps the English catalog name `broken bar`. Glyph support depends on installed fonts. This source evidence does not establish Raycast runtime behavior.

A provisional macOS native run used an instrumented diagnostic binary (SHA-256 and individual results in [macos-provisional.json](macos-provisional.json)); it is not final-release acceptance. It exercised localized picker names and queries in English, simplified and traditional Chinese, and Japanese, English query fallback, Japanese `broken bar` fallback, localized inline replacement, suffix preservation, and exact emoji usage. The decomposed Japanese query was injected using accessibility APIs; a physical IME was not tested. Reproduce with `python3 scripts/acceptance/emoji-localization-window.py` in an unlocked macOS GUI session with Accessibility access. The script uses isolated profiles and does not intentionally write the clipboard.

The production optimized macOS binary subsequently passed the same native acceptance; [macos.json](macos.json) records its SHA-256 and case results, and [macos-ja-picker.png](macos-ja-picker.png) is the reviewed Japanese picker screenshot. This evidence covers AX-injected text and does not establish physical IME behavior, other operating systems, or Raycast localization parity.

## Package and platform checks

- Core: **75 tests passed**. Generator: **3 tests passed**.
- Desktop: **294 tests passed** and optimized build passed. The field identity
  test also passed after adding the sibling-value case.
- Preview: **29 library and 31 binary tests passed**; host and optimized Linux
  builds passed.
- [Linux X11 acceptance](linux.md) passed against optimized ARM64 preview SHA-256
  `38def994e9f82e90277cce164249abb73fc2f9c3af2d23ec1676911ece9b5d59`;
  the [transcript](linux.txt) and [reviewed Japanese screenshot](linux-japanese.png)
  record localized search, English fallback, custom keywords and hot locale changes.
- The production macOS build also passed two consecutive synchronized full inline
  regressions ([results](../2026-11-14-r2-emoji-inline/README.md)). The
  [accessibility focus record](accessibility-focus.md) explains the test race,
  dropped focus request and targeted correction.

Native Windows validation remains open by user choice after GitHub Actions
billing/spending limits prevented execution. Physical IME, human screen-reader,
physical Linux and Wayland acceptance remain open. Category names remain English;
this slice does not establish full Raycast localization or catalog parity.
