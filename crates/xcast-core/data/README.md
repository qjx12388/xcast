# Offline emoji and symbol catalog

`emoji-symbols-17.0.tsv` is derived from Unicode 17.0.0's fully-qualified emoji sequences and UnicodeData characters in the Sm, Sc, Sk and So general categories. Names are Unicode's English names; emoji group and subgroup names and English CLDR 48 base and derived annotations are included as search terms. Exact duplicate sequences are removed, with emoji entries taking precedence. Glyph appearance and availability depend on the user's operating system and fonts.

Sources: [Unicode Emoji 17.0 emoji-test.txt](https://www.unicode.org/Public/17.0.0/emoji/emoji-test.txt), [CLDR 48 core annotations](https://www.unicode.org/Public/cldr/48/core.zip), and [Unicode 17.0 UnicodeData.txt](https://www.unicode.org/Public/17.0.0/ucd/UnicodeData.txt). Unicode data is distributed under the accompanying [Unicode license](UNICODE-LICENSE.txt).

Rebuild with `python3 scripts/generate-emoji-symbols.py` (downloads and verifies pinned SHA-256 hashes), or pass `--source-dir` containing the two Unicode files and the CLDR XML files named `common-annotations-en.xml` and `common-annotationsDerived-en.xml`. The application uses the bundled data and does not access the network for search.
