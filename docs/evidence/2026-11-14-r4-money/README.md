# R4 money percentages and split bills — partial parity

The shared calculator now accepts monetary percentage-of, discount, tip total,
included VAT and decrease phrases, plus `split` bills, directly in Root Search
and through the opt-in AI calculate tool. Same-currency `$`/USD, `€`/EUR,
`£`/GBP and `¥`/JPY markers work locally without an account or network.

Examples:

| Query | XCast result |
| --- | --- |
| `25% off $60` | `$45.00` |
| `20% vat in €120` | `€20.00` |
| `15% tip on $80 split 3` | `$30.67` |
| `$1.005 split 1` | `$1.01` |
| `5% tip on $0.10 split 2` | `$0.05` |
| `$9007199254740993 split 1` | `$9,007,199,254,740,993.00` |
| `100 JPY split 3` | `¥33` |
| `10+5% tip on $80` | `$94.00` |
| `(10+5)% tip on $80` | `$92.00` |
| `$60 split 1+2` | `$62.00` |
| `$60 split (1+2)` | `$20.00` |
| `25% off $60 split 3+2` | `$16.50` |

[Native Raycast 2.12.1.0 display observations](../2026-11-14-r4-money-reference/README.md)
establish the sampled monetary displays, large values, rounding cases and
asymmetric precedence. They do not establish every accepted arithmetic expression,
all currencies/locales, or copied output. The unresolved native
`2 * 10% off $60` result is explicitly rejected by this slice.

The private module parses decimal/scientific literals and validated en-US comma
groups into exact `BigRational` values using dependencies already present in the
lockfile. It supports arithmetic, parentheses, unary signs, binary remainder and
bounded integer powers in monetary/split expressions. Percentage phrases consume
the whole right-side amount; rates bind above addition. Split consumes the whole
left-side amount and a multiplicative right operand. Parentheses override those
boundaries. Money-valued rates/divisors/exponents, money multiplied by money,
mixed currencies, functions, identifiers and statements are rejected.

Input is limited to 512 UTF-8 bytes and 256 tokens. Evaluation depth is limited
to 32, rational numerator/denominator size to 4096 bits, decimal exponents to
absolute 1000 and integer powers to absolute 64 with size checks before powering.
Zero divisors and undefined VAT fail. Currency rounds once after all operations,
using exact quotient/remainder and ties away from zero. USD/EUR/GBP have two
fractional digits and JPY zero; negative zero is unsigned. ICU en-US grouping
formats whole digits. Numeric split results use the existing bounded f64 number
formatter after a finite conversion, so they do not claim arbitrary precision
output. Existing ordinary arithmetic, literal numeric percentage phrases and
ratio routing remain in place.

XCast's display string, including currency/grouping, is the copy/tool target
and survives explicit history recording and reopening. This is a tested XCast
policy; native copied output remains open. Shared tests cover application
priority, zero limits, ephemeral/no-sync results, invalid-split application
fallback, AI permission gates and history strings. The extension permission
boundary is unchanged.

Verification:

| Platform | Result | Evidence |
| --- | --- | --- |
| macOS ARM64 | 191 core tests with all features, 339 desktop tests and release build passed; 23 native calculator cases and application-search guard passed | [macOS](macos/README.md) |
| Linux ARM64 container | 189 core, 36 launcher library and 62 launcher binary tests, release build passed | [Linux](linux/README.md) |
| Windows | Native validation remains open by explicit user choice | No native result claimed |

Read-only review caught adjacent `EUR` suffixes being mistaken for scientific
notation; the lexer now distinguishes them with a regression case.
Artifact hashes and build/test logs are recorded in the platform folders.
The initial native run passed assertions but failed temporary icon-cache cleanup;
its artifacts and failure note are preserved. A corrected harness using owned
process groups passed with exit 0 against the unchanged binary.
Windows native validation remains open by user choice following GitHub Actions
billing restrictions. No Linux GUI acceptance was performed for this slice.

Remaining work includes cross-currency rates, postfix/mixed percentage grammar,
unifying numeric percentage precedence, general arithmetic division/exponents,
precision/locale/native-copy rules, richer math and units, dates and online
answers. This slice closes neither R4 nor any other roadmap gate.
