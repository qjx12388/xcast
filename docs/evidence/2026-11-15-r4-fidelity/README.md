# R4 numeric fidelity follow-up

This slice closes additional measured differences in the offline calculator, following the roadmap's precision and numeric-boundary work. It is bounded agreement with Raycast 2.12.1.0, not complete calculator or product parity. Root Search, explicit history and the permission-gated AI tool share the implementation. Local calculation needs no account; extension permissions are unchanged. No dependency, tag or release is added.

## Reference and regression contract

`native.jsonl` retains actual native-engine responses and errors for the expressions in `corpus.txt`. Reproduce with `node ../2026-11-15-r4-engine-reference/probe.cjs < corpus.txt`; the installed proprietary addon is needed only to collect reference evidence. XCast never loads it. The Rust integration test reads the checked-in JSONL without Raycast installed and compares every displayed description or rejected expression. It includes 362 distinct cases (323 successful descriptions and 39 rejected expressions).

The [engine reference](../2026-11-15-r4-engine-reference/README.md) identifies the binary hash, constructor configuration, function inventory candidates, input modes and sampled locale behavior. The [GUI and additional engine reference](../2026-11-15-r4-fidelity-reference/README.md) separately records application observations, unit labels and modulo grammar. Minimal-engine responses do not prove every GUI behavior: no application locale profile, exchange rates or external fetchers were provided. Locale observations are retained as reference evidence; XCast calculator formatting remains en-US.

## Changes established by those observations

- Floating function/power results convert to decimal at 15 significant digits; pi is the measured `3.1415926535897932384626433833` decimal constant. Sine/cosine return zero for result magnitudes below `1e-14`.
- `avg` aliases `average`, rational gcd works, floor/ceil drop quantity/base types, and round retains base display. Fractional base arithmetic displays decimal. Negative shift counts clamp to zero; shifted values outside the decimal domain cannot enter subsequent arithmetic/bitwise operations.
- Modulo uses a floor quotient. Prefixed expressions reject signed or parenthesized modulo right operands; a base-literal divisor yields decimal output while a decimal divisor retains the left base.
- Bare signed percentages claim calculator results. Percentage points use ten-place decimal display throughout the decimal range, then scientific display beyond it. Nonzero currency amounts below the normal minor unit retain their value, with the measured scientific cutoff at exponent -7.
- Unit conversion and functions use canonical labels, grouping and exact-value singulars. Function quantity grammar rejects the measured unsupported abbreviations/scientific literals. Negative temperature functions and ratios follow the measured arithmetic. Mixed affine ratios convert the denominator into the numerator's unit before division.

Ordinary conversions retain ungrouped, unitless numeric copy targets; native clipboard output was not observed. Function results, percentages and currencies retain formatted copy targets. AI permission-denied checks and reopened history cover representative corrected cases.

## Verification

Final source and harness hashes are recorded in [source.sha256](source.sha256). The macOS ARM64 [core suite](macos/core-test.log) passed 207 unit tests and the 362-case native-reference integration test; the [core build](macos/core-build.log) and final [desktop release build](macos/desktop-build.log) passed. The [desktop suite](macos/desktop-test.log) passed 338 of 339 tests, with a worker OAuth timeout; the [isolated retry](macos/desktop-oauth-retry.log) passed that test (338 filtered out). That desktop suite preceded the final `0oz` dispatch regression; the final core suite and release build include it. The final macOS executable SHA-256 is `351bb75a205981448e4bd61c00f48659960e667abdac5d4956d6f8de1d134369`.

The Linux ARM64 [container run](linux/test-and-build.log) passed 205 core tests, the same 362-case integration test, 36 launcher library tests and 62 launcher binary tests, then built the release launcher. Its executable SHA-256 is `24b6976cf21d2f449d553f5f7a92f3973ea0997e7ae913f20d66129a8b537cb2`. This is build/unit validation, not Linux GUI acceptance.

Native macOS GUI acceptance passed 133 positive cases, nine rejection cases and both application-name fixture checks; [log](macos/native-acceptance.log), [exit status](macos/native-acceptance.exit) and [screenshots/AX records](macos/native/). The run used isolated application data and a disposable application-name fixture, verified exact queries, and did not activate results or modify the clipboard. Its executable hash matches the final release build above; harness SHA-256 is `888cd472b60b1f7abb4bc2c4b7580e8a1386d0aee217ee397b94f91c3e923622`. Cleanup removed the fixture and temporary application data.

`git diff --check` passes. Repository-wide rustfmt differences predate this slice; surrounding compact formatting is retained.

## Remaining work toward 100%

Keep R4 open. Next complete the function/constant and natural-language grammar matrix, then specialized and compound units, chemistry/pace/data-transfer/music, followed by dates/time zones/workdays and opt-in online services. Native copied values, complete GUI locale behavior, unmeasured function/grammar edges, Linux GUI and native Windows acceptance remain open. Windows remains open by the user's explicit choice after Actions billing blocked native validation.

Existing resource limits remain: 512 input bytes, depth 32, 256 money/base tokens or numeric literals, 64 function arguments, eight quantity components, 4096-bit rationals and integer powers within ±1024 with projected-bit bounds. Floating functions still depend on f64 before decimal conversion. Oversized mathematically simple inputs may be rejected. These limits and the finite corpus prevent a claim of universal numeric fidelity.
