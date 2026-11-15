# R4 implicit multiplication and factorial

This slice implements the measured implicit-multiplication binding rules and postfix factorial in the shared calculator used by Root Search, calculator history, and the permission-gated AI calculator. It runs locally without an account. No extension permission boundary changes.

## Behavior and reference

The [implicit reference](../2026-11-15-r4-implicit-reference/README.md) retains the native engine responses, inputs and provenance. Adjacency preserves the observed power binding: `2/3pi^2` → `4.3864908449`, `2(3+4)^2` → `196`. Percentage types survive measured adjacent arithmetic. Mixed-base inputs and measured unit atoms retain their existing evaluators. Unknown tokens, malformed expressions and existing application-name searches keep their routing boundaries.

The [factorial literals](../2026-11-15-r4-factorial-literals/README.md) and [boundary reference](../2026-11-15-r4-factorial-boundaries/README.md) record integer, fractional, tiny, scientific and extended/infinite results. Integer factorials through 27 are exact; larger finite and fractional results use the bounded floating representation and libm gamma. Examples include `0.5!` → `0.8862269255`, `171!` → `∞`; undefined infinite arithmetic is rejected. The gamma corpus samples rounding, rather than proving it for every input. Legacy quoted exclamation marks and inequality calls stay on their existing path.

Integration tests compare result descriptions or absence against the original native records. The factorial corpus contains 342 recorded cases, including overlaps with the implicit corpus; counts must not be added as unique observations. Four implicit reference cases (`2 3`, `2.0 3`, `2m`, `2 m`) remain excluded because engine behavior does not establish Root Search claiming or application unit preferences. [Safe GUI observation attempts](../2026-11-15-r4-implicit-reference/macos-search-observation-attempt.md) did not establish those claims.

## Verification

Final [source manifest](../2026-11-15-r4-implicit-reference/source.sha256), [validation summary](../2026-11-15-r4-implicit-reference/validation.json), build/test logs and native-interface evidence are recorded alongside the implicit reference. Verify the source manifest from the repository root. macOS core passed 225 unit tests and eight integration-test functions; Linux ARM64 passed 223 core unit tests, the same eight integration-test functions, and launcher 36 library plus 62 binary tests. Core and both platform release builds passed. The macOS desktop suite passed 338 tests, with one OAuth worker channel timeout; that single test passed on isolated retry. The original failure and retry logs are both retained rather than presenting this as a clean full-suite run.

The macOS release binary SHA-256 is `6475e50b034390631ce2f13a7d8d74072a3e43fcb3799da9892980622f26e090`; the Linux launcher is `7b8dfb2027a352def8d8b178307bfa18b13b3d7fcb5a96a79a68df223ca3a515`. Superseded GUI attempts remain dated evidence and do not certify the final executable. The native GUI harness does not access the clipboard; final macOS acceptance passed 207 positive cases, 36 absence checks and both application-fixture routing checks, with 207 screenshots and matching binary/harness hashes.

## Remaining gates

Native copied values, complete locale behavior, unmeasured grammar/precision combinations, broader unit vocabulary and Linux GUI/Windows native acceptance remain open. Windows stays open by the user's explicit choice after GitHub Actions billing blocked validation. The calculator retains its bounded input/depth/evaluation limits. This slice is measured agreement with finite observations, not 100% calculator or product fidelity. The subsequent [dimensional slice](../2026-11-15-r4-specialized-dimensional-slice/README.md) and [pace/data slice](../2026-11-15-r4-rates-slice/README.md) add bounded specialized/compound-unit and scalar-rate increments. Music and chemistry follow, alongside remaining dimensional/rate grammar, before dates and opt-in online services.
