# R4 decimal precision and numeric boundaries — partial parity

This slice follows the retained [Raycast macOS 2.12.1.0 observations](../2026-11-15-r4-precision-reference/README.md). It updates the shared offline calculator used by search, explicit history and the permission-gated AI calculate tool; calculation remains usable without an account. No dependency, release or tag is added, and extension permissions are unchanged.

Decimal source literals are preserved before the expression tree is built. Literals and arithmetic results normalize to a 96-bit coefficient and scale 0–28 with ties-to-even rounding. The maximum integer is `79228162514264337593543950335`; a fractional excess can round back to that value (`max+0.4`), while `max+0.5` and `max+1` are rejected. An overflowing intermediate cannot be cancelled by a later operation. Underflow occurs during evaluation: `(1e-28/2)*10` is `0`, while `(3e-28/2)*10` is `2e-27`.

Display retains ten fractional places with half-away rounding, en-US grouping, scientific notation when the decimal exponent is -9 or lower or 18 or higher, and T/P suffixes between `1e12` and `1e18`. Rounding carries through scientific exponents and suffixes: `9.99999999996e-10+0` gives `1e-9`, and `999999999999999.9999+0` gives `1P`. A carry from just below `1e-8` remains scientific, as observed. Positive `round` precision at or above 28 preserves the normalized input; negative precision below -28 is rejected.

Base literals use the same 96-bit input limit. Decimal arithmetic results normalize through the shared helper, while bitwise operations and shifts retain signed 128-bit values. `0x1<<96` remains a valid nondecimal result, but converting it to decimal is rejected. Integer powers check projected rational size before allocation. Exact rational unit factors/affine offsets and ratio calculations avoid the previous floating-point input conversion. Ordinary exact conversion follows the observed `-273.1500000001 C to K` result of `-1e-10 K`; the public f64 conversion API and quantity-function absolute-zero policy are unchanged.

Regression coverage exercises source precision beyond 2^53, round/floor/ceil examples, tiny values, maximum/overflow boundaries, base conversions, exact unit factors and ratios. AI permission checks and explicitly recorded/reopened history verify that their shared calculator strings survive unchanged.

## Verification

See [macOS checks](macos/README.md), [Linux checks](linux/README.md) and [source fingerprints](source-state.json). Fingerprints cover all core source files, workspace/package manifests, lockfile and the native acceptance harness; binary hashes identify tested artifacts. Native reference captures are separate from XCast acceptance. The linked platform reports record final results.

`git diff --check` passed. `cargo fmt --all -- --check` does not pass the repository's existing compact formatting; the unchanged base commit also fails this check. This slice preserves the surrounding style without a repository-wide reformat.

## Limits and open gates

This is a measured subset, not complete Raycast parity. Local resource policies remain 512 input bytes, depth 32, at most 256 money/base tokens or numeric-tree literals, 64 function arguments, eight quantity components, 4096-bit rational numerators/denominators and integer powers within ±1024 (also subject to the projected-bit limit). Some function-tree depth limits count wrapper nodes. Oversized inputs can be rejected even if their mathematical result would be small.

Transcendental functions, pi and fractional powers retain f64 precision. Floor/ceil reproduce the measured floating-point examples with a 15-significant-digit conversion approximation, documented in code; broader conversion behavior is unverified. Named legacy evalexpr built-ins retain their existing floating-point evaluation and are outside these native precision claims. Base propagation for `average`, `gcd`, `floor` and `ceil` remains a local policy pending reference checks.

Unit display labels/grouping differ beyond the measured cases (for example XCast retains the requested `ft` label). Quantity-function temperature boundaries, unobserved grammar, arbitrary precision, native Raycast clipboard output and other locales remain open. Bare-number query claiming is not fully aligned. Linux GUI and native Windows validation are unverified; the Windows gate stays open by user choice after GitHub Actions billing blocked the job.

The next R4 work remains additional functions/constants and natural-language syntax, followed by specialized units and the remaining calculator/date/online-answer categories.
