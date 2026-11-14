# Offline emoji and symbol catalog

`emoji-symbols-17.0.tsv` is derived from Unicode 17.0.0's fully-qualified emoji sequences and UnicodeData characters in the Sm, Sc, Sk and So general categories. Names are Unicode's English names; emoji group and subgroup names and English CLDR 48 base and derived annotations are included as search terms. Exact duplicate sequences are removed, with emoji entries taking precedence. The generator also appends missing characters from the 100 observed exact-query selections in `docs/evidence/2026-11-14-r2-symbol-coverage/reference-exact-matches.json`, using their observed English labels and retaining differing UnicodeData names as search aliases. The 95 additions preserve the preceding catalog order and use CLDR localized annotations when available. Glyph appearance and availability depend on the user's operating system and fonts.

`emoji-symbols-17.0-{zh,zh_Hant,ja}.tsv` contains exact catalog values, CLDR localized TTS names, and space-separated keywords. Missing localized names use the English catalog name; missing localized keywords are empty. Lookup normalizes FE0F but never changes the stored symbol. The current locale files contain no CLDR inheritance markers, and root annotations are empty; general CLDR parent inheritance is not implemented. English names and keywords remain available separately.

Sources: [Unicode Emoji 17.0 emoji-test.txt](https://www.unicode.org/Public/17.0.0/emoji/emoji-test.txt), [CLDR 48 core annotations](https://www.unicode.org/Public/cldr/48/core.zip), and [Unicode 17.0 UnicodeData.txt](https://www.unicode.org/Public/17.0.0/ucd/UnicodeData.txt). Unicode data is distributed under the accompanying [Unicode license](UNICODE-LICENSE.txt). The generator pins the following localized XML SHA-256 hashes:

| Archive file | SHA-256 |
| --- | --- |
| `common/annotations/zh.xml` | `92389f71659998736530c72d4dcc86e453fe0be170cde5c5ad27094cab2a2de8` |
| `common/annotations/zh_Hant.xml` | `1aa9491be56437a69b1b9833dc84ec65a38fcce093810bf60ed64f179e5dfcd9` |
| `common/annotations/ja.xml` | `27b1009d4ca4cb61b68a9e8c52f974629d76d00b95711bd984783bc0f58d3da4` |
| `common/annotationsDerived/zh.xml` | `657a839c04b1f9dd8a6de69fb716bb40eab57d60cde4e903818a19e09abd4885` |
| `common/annotationsDerived/zh_Hant.xml` | `4f4352976216414cce16621bd18ea5180a956857139b5c70db014508a5996277` |
| `common/annotationsDerived/ja.xml` | `40d8eedb99359c05606458a1ee91d2ea0a544148b9647786823efd873f2b8033` |

Rebuild with `python3 scripts/generate-emoji-symbols.py` (downloads and verifies pinned SHA-256 hashes), or pass `--source-dir` containing `emoji-test.txt`, `UnicodeData.txt`, and `common-annotations-<locale>.xml` and `common-annotationsDerived-<locale>.xml` for each of `en`, `zh`, `zh_Hant`, and `ja`. The application uses bundled data and does not access the network for search. See [localization source evidence and generator tests](../../../docs/evidence/2026-11-14-r2-emoji-localization/README.md).
