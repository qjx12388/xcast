# Bounded Raycast symbol inventory probe

On 2026-11-14, installed Raycast for macOS reported version 2.12.1.0; this version has not been independently established as the latest available. With Search Emoji & Symbols open, English name queries yielded the following first selected results and accessibility labels. The [AX extraction](raycast-ax-results.txt) shows the neighboring search results; [alpha's full accessibility tree](raycast-alpha-ax.json) preserves the search query. This is a small sample, not a complete catalog inventory or a ranking guarantee.

| Query | First result | Label |
| --- | --- | --- |
| greek small letter alpha | α | Greek Small Letter Alpha |
| greek capital letter alpha | Α | Greek Capital Letter Alpha |
| greek capital letter omega | Ω | Greek Capital Letter Omega |
| greek small letter pi | π | Greek Small Letter Pi |
| exclamation mark | ! | Exclamation Mark |
| question mark | ? | Question Mark |
| semicolon | ; | Semicolon |
| full stop | . | Period |
| comma | , | Comma |

All nine exact characters were absent from XCast's current bundled catalog at the time of the probe. An independently guarded clipboard probe verified `!` copies as `U+21` in [the Copy Unicode evidence](../2026-11-14-r2-emoji-unicode/README.md). The other selected characters were observed through accessibility only; no Copy Unicode result is asserted for them. The next catalog slice should cover these nine exact characters and their observed labels and aliases, retain Unicode sequence identity, and verify search and action behavior; broader Greek and punctuation coverage requires an explicit source and further comparison.
