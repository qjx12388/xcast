# R4 numeric functions, argument lists and explicit bases — partial parity

The shared calculator now supports `sqrt`, `abs`, `round`, `floor`, `ceil`,
`sin`, `cos`, `log`, `ln`, `min`, `max`, `sum`, `average` and `gcd`, with
numeric argument lists and nested arithmetic. Numeric `sum`/`average` require at
least two arguments; `min`/`max` accept one or more. Functions fully consume input
and reject invalid domains, nonfinite values, unsupported types, variables other
than `pi`, assignments and statement chains. `pi` is available inside a function
expression. Trigonometric arguments use radians. `round` accepts an optional
integer decimal precision, including negative precision, and rounds half away
from zero. These rules cover the exact examples in the [native macOS reference](../2026-11-15-r4-functions-reference/README.md);
other arities and edge cases are XCast policies pending wider measurement.
Published claims are recorded separately in the [official notes](../2026-11-15-r4-functions-reference/official-notes.md).

Explicit integer conversions accept decimal and `0x`/`0b`/`0o` inputs, a target
`hex`, `binary`, `octal`, `decimal` or `base N` from 2 through 36. Bases 2/8/16
include their respective prefix and use uppercase letters. Decimal results use
en-US grouping. Negative nondecimal results use 128-bit two's-complement output,
measured for binary/hex; negative output in other bases remains extrapolated.
The accepted input range is conservatively signed 128-bit. The reference rejected
both 2^128−1 and 2^128; its exact lower/upper accepted boundaries remain unmeasured.
`0xFF+1` was observed in Raycast and remains a separate open implementation slice.

The new function evaluator uses the installed evalexpr AST and existing rational
number parser/formatter. Input is limited to 512 bytes, structural/evaluation
depth to 32, function arguments to 64, rational sizes to 4096 bits and rounding
precision to ±308. Integer powers use exact rational arithmetic through magnitude
1024, then finite floating-point fallback. Decimal literals pass through evalexpr's
f64 parsing before rational reconstruction; digits beyond f64 precision can be
lost. Transcendental functions and `pi` also use f64. Final output retains the
existing 10-place half-away rounding and en-US grouping, with floating formatting
for very small values and existing tiny-value underflow limits. This is not a
claim of arbitrary precision or complete Raycast math grammar.

Root Search routes these results into existing copy targets and explicitly
recorded history; the AI calculate tool remains permission-gated. Legacy built-ins
remain available through their previous explicit/numeric expression route,
including mixed calls such as `=max(len("abc"),2)`. Existing arithmetic, unit,
percentage and money precedence and application search have regression coverage.
No dependencies were added. Local features remain offline and account-free;
extension execution permissions are unchanged.

See [macOS checks](macos/README.md), [Linux checks](linux/README.md) and
[source fingerprints](source-state.json). Unit-valued lists, richer functions,
natural-language syntax, prefixed-number arithmetic, exact base bounds, locale,
Raycast copied output and broader precision remain open. Linux GUI was not run;
native Windows remains open at the user's choice after Actions billing blocked it.
