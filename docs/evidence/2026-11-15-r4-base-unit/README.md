# R4 prefixed arithmetic and unit-valued function lists — partial parity

This slice implements positive-result examples observed in the [Raycast macOS 2.12.1.0 reference](../2026-11-15-r4-base-unit-reference/README.md). It extends the existing shared calculator rather than adding dependencies or a separate desktop/AI implementation.

Prefixed `0x`, `0b` and `0o` literals support mixed-base arithmetic, parentheses, unary signs, remainder, right-associated powers, bitwise AND/OR/XOR and shifts. Result bases propagate through each subexpression: `0x10+4/2` gives `0x12`, while `0x10/2+1` gives `9`. Division and powers produce decimal types. `to hex`, `binary`, `octal`, `decimal` and `base N` suffixes override the displayed base for integer results. Negative nondecimal results use 128-bit two's-complement output. Numeric function arity/domain checks reuse the existing evaluator.

Compatible unit-valued `min`, `max`, `sum`, `average`, `gcd`, `abs`, `round`, `floor` and `ceil` reuse the conversion vocabulary, with seconds/minutes/hours/days added. Quantity arguments convert into the first quantity's unit; the first argument controls the displayed type, including scalar-first `sum(2,1h)` → `3`. Nested calls, mixed compatible units, scalar multiplication/division, grouped expressions, percentages, compound durations and `to` suffixes are supported. `max(2hours 30min,200min)` → `3 hours 20 min`; rounding a compound duration rounds its last component. C/F/K use exact rational affine factors. Incompatible dimensions, malformed input, division by zero and invalid function domains are rejected.

Search title and copy target, explicitly recorded/reopened history and the permission-gated AI calculate tool have regression coverage. Existing local calculation stays offline and account-free; extension permissions are unchanged. No release/tag is part of this change.

## Verification

See [macOS checks](macos/README.md), [Linux checks](linux/README.md) and [source fingerprints](source-state.json). The native reference retains exact queries and filtered AX results separately from XCast acceptance. Fingerprints bind tested source and harness bytes; binary hashes identify the artifacts used.

## Limits and open gates

Input is bounded to 512 bytes, expression depth to 32 and function argument lists to 64. The base parser also limits tokens to 256, integer powers to ±64 and rational numerators/denominators to 4096 bits. Prefixed literal magnitudes may reach 2^127 so unary minus can represent i128::MIN; final integer results and bitwise operands must fit signed 128-bit. Shifts accept 0–127, and overflow is rejected. Exact Raycast bounds remain unmeasured. The reference produced no calculator match for decimal i128::MAX converted to hex, which XCast accepts; this boundary difference remains open. Base output for `average`, `gcd`, `floor` and `ceil` follows a local first-argument policy pending native verification; only `abs`, `min`, `max` and `sum` were measured for base propagation.

Unit literals use the existing exact decimal parser; ordinary numeric AST literals still pass through evalexpr's f64 parser. Transcendental functions and pi retain f64 precision. Non-temperature factors are reconstructed from the shared conversion metadata's decimal f64 representation. Final output retains 10-place half-away rounding, en-US grouping and existing very-small-value formatting/underflow limits. This does not provide arbitrary precision.

Quantity-by-quantity dimensional multiplication/division, quantity powers, compound temperatures, broader unit vocabulary and complete natural-language/function grammar remain unsupported. Unit literals allow at most eight components; decomposition follows the requested component order, and unusual repeated or out-of-order components are not native-verified. Temperature literals below absolute zero are rejected; broader temperature arithmetic/result rules remain unverified. Display labels and copied output beyond the measured corpus remain open.

Native Raycast clipboard output, other locales, Linux GUI and native Windows acceptance are unverified. The Windows gate remains open at the user's choice after GitHub Actions billing blocked validation. This slice does not close R4 or overall Raycast parity.
