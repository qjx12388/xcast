# R4 comma numbers and function lists

This slice aligns numeric commas and argument lists with the installed Raycast 2.12.1.0 offline calculator. Root Search, saved calculator history and the permission-gated AI calculator use the same normalization. Local calculations require no account or network; extension permissions are unchanged.

## Reference and scope

`inputs.txt` and `native.jsonl` retain 79 unique actual native engine observations (62 displayed results, 17 errors). They combine the preceding grammar and comma-context probes with measured currency, ratio and conversion flows. The [engine setup](../2026-11-15-r4-engine-reference/README.md) records the original probe and installed native binding hashes. XCast tests consume JSONL without loading Raycast code.

Numeric contexts distinguish grouping (`1,234+1` → `1,235`) from decimal commas (`1,2+1` → `2.2`). Unary functions accept numeric commas (`sin(1,2)` → `0.932039086`); list functions retain separators (`sum(1,234)` → `235`). Parentheses restore numeric context inside lists (`sum((1,234),2)` → `1,236`). Malformed grouping, quoted strings, base-prefixed literals and unknown/namespaced legacy functions retain their existing boundaries. Known native function names accept measured uppercase/mixed-case spellings. Commas are normalized before percentages, currency, conversions, bases and functions, while result identity/subtitle retain the original expression.

[Native GUI observations](../2026-11-15-r4-functions-expanded/macos/raycast-decimal-comma-observations.json) separately establish bare decimal-comma search results (`1,2`, `1,2345`, `0,5`, `-1,2`, `1234,567`). No Calculator row was observed for sampled bare grouping forms (`1,234`, `123,456`, `1,234.5`). These observations are bounded absence evidence. XCast keeps those grouping forms searchable; its explicit `=` calculator prefix remains available. That XCast prefix is not a Raycast GUI grammar claim: native `=1,234` and `=1,234.5` also had no observed Calculator row.

The 79-case engine comparison uses XCast's explicit calculator prefix to evaluate even bare numeric literals. Separate search tests and GUI checks establish search claiming. The earlier 362 numeric and 92 expanded-function cases continue through ordinary Root Search routing.

## Verification

On macOS, 212 core unit tests and three integration tests covering 533 native cases passed; the core development build and desktop release build succeeded. After removal of duplicated test-only assertions, the frozen comma worktree passed the same complete test suite again (`macos/core-test-final.log`). The desktop binary SHA-256 is `e179352b881a525af2c1a77a99f15e45721988faba3f70fc196a0deb3ddbf1c1`; the assertion cleanup does not change runtime code.

Linux ARM64 validation in the isolated comma worktree passed 210 core unit tests, all 533 reference comparisons, 36 launcher-library and 62 launcher-binary tests, and the launcher release build. The launcher SHA-256 is `572d38659212a323fc03962e0e478f77116f54e5e10343c8291e40ada4cc358d`. The final combined log is retained under `linux/`. The first shared-worktree build attempt was superseded because subsequent factorial dependency work changed the lockfile while it ran; the isolated worktree pins this slice's sources and dependency files.

An independent review compared another 21 native-engine expressions across numeric commas, scientific notation, percentages, money, nested lists and conversion with no differences found. These additional review observations do not enlarge the checked-in 79-case corpus.

macOS native GUI acceptance passed 176 positive cases, 24 negative absence checks and both application-name fixtures, retaining 176 owned-window screenshots. The executable hash matched the build above; final harness SHA-256 is `83894965c47e7e640487ff15a5f996827cc219db08b2ee740ea73a68687e2075`. No clipboard was read or written. The successful log needed no input retries. Three earlier attempts remain: an incorrect rejection expectation for XCast's explicit `=` entry, an ID expectation that retained the stripped prefix, and an intermittent AX input timeout. These were harness failures; the final run covers the corrected expectations. The harness now retries bounded idempotent input setting after a transient AX timeout. `source.sha256` freezes this slice independently of subsequent implicit-multiplication/factorial work. `SHA256SUMS` protects the evidence files.

## Remaining work

Implicit multiplication and factorial follow next in the roadmap, including unusual precedence, fractional factorial and extended/infinite numeric values. Native copied values and complete locale behavior remain unverified. Linux GUI and native Windows acceptance remain open; Windows remains open by explicit user choice after Actions billing blocked it. Input 512-byte/depth-32 bounds and the existing decimal/evaluation resource limits remain. Agreement with this finite corpus does not establish 100% numeric or product fidelity.
