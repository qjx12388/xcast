# Textual quarters: independent source review

Reviewed the quarter-format changes against `ba8ba9260bc54d84115aec652fbf7e726c83b1b4`, including the data generator and Linux acceptance harness.

## Finding

- **Resolved in packaging source — Unicode notice in binary distributions:** the bundled data's Unicode license requires the copyright and permission notice with copies or associated documentation. The bundle and portable archive recipes now include `CLDR-QUARTER-LICENSE.txt`, and the installers retain it. The native Windows packaging and installation check remains open.

## Checks

- `cargo test -p xcast-core quarter -- --nocapture`: 3 tests passed, including all 657 bundled locales and all four names in both contexts and widths.
- Downloaded `cldr-dates-full-49.0.0.tgz` from the npm registry; the generator accepted its pinned SHA-256 and generated a byte-identical JSON file. The included license is byte-identical to `package/LICENSE` in that archive.
- Inspected canonicalization, exact locale and ICU fallback, invalid quarter handling, local-month computation after offset, quoted literals, and invalid field lengths. No additional correctness issue found. The lazy parsed data is shared via `OnceLock`; the exhaustive test completed in 0.03 seconds on this machine.
- Inspected the isolated Linux acceptance harness for locale setup, clipboard and usage invariants, modifier/reference behavior, offsets, cancellation, and invalid widths. Its expected values cover three locales; it does not establish native Raycast equivalence or native Windows behavior.
- `git diff --check` and Python compilation of the generator and acceptance harness passed.
- Built the macOS development bundle, compared the bundled notice byte-for-byte with the source notice, and verified its code signature with `codesign --verify --deep --strict`. No GUI was launched.
- The isolated Linux installer fixture passed on macOS, including byte comparison of the installed notice and a missing-notice upgrade failure preserving the previous executable. The Windows fixture now covers the same notice conditions but has not been run on Windows. Portable archive workflows have been updated but not run here.

This review does not certify explicit locale attributes, user regional preferences, native Windows, or full Raycast fidelity. Those remain separate validation and implementation work.
