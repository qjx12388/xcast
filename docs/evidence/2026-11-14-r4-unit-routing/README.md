# Ordinary unit conversion routing — partial R4

2026-11-14. This corrects a shared calculator routing defect; it does not expand
unit vocabulary or claim complete Raycast calculator parity.

## Change and scope

`convert_units("1 mi to km")` already succeeded, but `calculator_entry` rejected it
before conversion because an ordinary query had to contain an arithmetic
operator. Conversion now runs first; the application-name/operator guard applies
to arithmetic fallback. The existing `= 1 mi to km` form still works.

Both Root Search clients, core `Store::search`, calculator history consumers and
the opt-in AI calculate tool share this function. No storage migration, dependency,
network provider or account is added. Root Search titles retain the target unit;
copy/tool results retain the existing numeric-only value. Core/desktop conversion
results replace catalog matches, including an application with exactly valid
conversion syntax as its title; portable results are inserted first.

## Verification

- macOS: 181 core tests with all features, 339 serialized desktop tests, and core
  and desktop release builds passed. [Logs and source/artifact hashes](macos/).
- Linux ARM64: 179 core tests, 36 launcher library tests, 62 launcher binary tests,
  and launcher release build passed. [Command, logs and hashes](linux/README.md).
- Routing tests cover length, mass, explicit volume, affine temperature,
  whitespace, signs, case and both prefix forms. Rejection cases cover dimensions,
  ambiguous volume, nonfinite/overflow, absolute zero and malformed expressions.
- Store tests cover a zero result limit, ephemeral results, no calculator sync
  entries, and application-name lookup (`1Password`, bare `2026`, ordinary titles
  and an incompatible conversion-shaped title). AI tool checks retain opt-in
  rejection and numeric results for both prefix forms.
- Read-only source review covered every `calculator_entry` caller and identified
  no concrete defect. The reviewer did not independently rerun tests.
- [Native macOS acceptance](macos/native/README.md) passed on the final release
  binary: visible length, mass, volume and temperature results, arithmetic, and
  an owned `1Password` application fixture. Root inspected length and temperature
  screenshots. Captures retain owned results only; no clipboard operation ran.

Retained test/build logs have trailing whitespace and extra final blank lines
removed; no test output lines were omitted. `SHA256SUMS` covers the evidence files.

## Open gates

No Linux GUI check or native Windows verification is claimed. Windows remains
open at the user's explicit choice after GitHub Actions billing restrictions.
Exact Raycast output, rounding, ambiguity, errors and copy semantics have not been
measured for this slice. Existing percentage/remainder behavior, natural-language
math, compound units, date arithmetic, online answers and `{calculator}` template
context remain separate roadmap work.

The preceding [rich-snippet reference attempt](../2026-11-14-r3-rich-snippet-native/README.md)
reached an unsaved fixture draft but did not establish formatting, save/reopen or
clipboard formats. No rich-content representation was invented from that result.
