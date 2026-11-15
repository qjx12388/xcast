# macOS native Root Search acceptance

On 2026-11-14, `target/release/xcast-desktop` (SHA-256 `46069a018ff15f60a09eb8439a42db721aea865402ecd7e73018d7ceec5364b5`) passed the percentage, conversion, arithmetic and application-search checks listed in `result.json`. Run from the repository root:

```sh
python3 scripts/acceptance/unit-conversion-macos.py docs/evidence/2026-11-14-r4-percentage/macos/native
```

The five percentage cases cover percentage of a number, discount, tip, VAT included in a total and decrease. Each has an AX record and screenshot. The earlier four conversions and arithmetic also passed. The exact query `1Password` returned an owned application fixture without a calculator result; the filtered AX record is `1password-exact.json`. The full fixture name also returned the fixture. Application-search screenshots were omitted because other results were present.

The test used temporary XCast data, file-search and icon-cache directories, and a uniquely named application in `~/Applications`, removed after the test. Normal startup scanned application metadata from its usual roots. Only owned fixture AX rows were retained and launcher logs were discarded. Screenshots captured the owned launcher and an owned backdrop only when every search result was the expected entry. No application was launched or clipboard action performed. The launcher and backdrop were stopped.

This evidence covers only the listed cases on macOS; it does not establish comprehensive percentage parity or native Windows behavior.
