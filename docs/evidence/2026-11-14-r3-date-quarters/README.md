# Textual quarter format acceptance

This partial R3 slice completes the quarter widths documented in Raycast's dynamic-placeholder format table: `QQQ`/`QQQQ`, plus the Unicode stand-alone forms `qqq`/`qqqq`. Both snippet-copy clients and the shared macOS keyword renderer use the same CLDR 49 Gregorian names for 657 locales. Numeric quarters retain localized decimal digits. The quarter uses the local month after calendar offsets; referenced children, modifier chains, lazy clock acquisition and literal arguments keep their existing behavior.

The pinned generator verifies the CLDR archive SHA-256 before extraction. Independent review reproduced the bundled JSON byte-for-byte and compared its license with the source archive. See [reference and provenance](reference.md), the [source review](source-review.md) and [data documentation](../../../crates/xcast-core/data/README.md).

Exhaustive tests cover every bundled locale, both contexts, both widths and all four quarters. Exact canonical locale data takes precedence over ICU fallback; this preserves region-specific forms such as `zh-Hant-MO`. The earlier failed test demonstrating why fallback must follow exact lookup is retained in `macos/core-before-fallback-fix.log`. Further tests cover localized fallback, distinct stand-alone names, local quarter boundaries, year-crossing offsets, quoted literals, integration through references and modifiers, and rejecting five-letter widths before context acquisition.

## Validation

| Platform | Automated tests | Release build |
| --- | --- | --- |
| macOS ARM64 | Core all features: 160; launcher: 30 library + 52 binary; desktop: 325 | Core, launcher and desktop passed |
| Linux ARM64 | Core: 161; launcher: 36 library + 52 binary | Launcher passed |

The final Linux release launcher passed isolated Docker/Xvfb/Openbox GUI acceptance for `en-US`, `fr-FR` and `zh-CN` with a private profile and X11 clipboard. The suite asserts all four textual widths, referenced-child uppercase modifiers, literal argument defaults, saved-template preservation, quarter-crossing `+3M` offsets in either attribute order on date/time, quoted literals, cancellation and invalid-width clipboard/usage preservation. A clock oracle covers every second between activation and copy. All six final screenshots were inspected: the argument form and five-letter-width error in each locale. They show the intended form and error; script assertions establish copy output and preservation. See the [Linux run details](linux/README.md).

The nested one-test processes in the core log test `TZ` overrides and are not additional top-level tests. The macOS commands were `cargo test --locked -p xcast-core --all-features`, `cargo test --locked -p xcast-launcher`, `cargo test --locked -p xcast-desktop` and `cargo build --release --locked -p xcast-core -p xcast-launcher -p xcast-desktop`. The toolchain is recorded in `macos/environment.txt`; final logs are `macos/*final*.log`. Existing compiler warnings remain in the logs.

## Distribution notices

The macOS bundle and Windows/Linux portable package recipes include `CLDR-QUARTER-LICENSE.txt`. Linux installation retains it in the XDG data directory's `xcast/licenses`; Windows retains it in the program directory. Installer fixtures verify the installed bytes and require a missing notice to fail without replacing the previous executable. The isolated Linux installer fixture passed on both Linux and macOS. Both debug and release macOS development bundles contain the exact source notice and pass strict deep code-signature verification; no GUI was launched. See `macos/bundle-notice-check.log` and `macos/release-bundle.log`. Windows fixture and native Windows portable packaging remain unverified. The standalone-bundle acceptance check now also requires the source notice bytes; the full standalone acceptance was not rerun for this slice.

## Open gates

This closes the documented quarter-width implementation gap, not exact native Raycast output equivalence. Explicit locale attributes, `{day}`/`{datetime}`, other unsupported pattern fields, regional system preferences, locale/calendar/hour-cycle policy and native comparisons remain open. Native macOS GUI/keyword insertion and native Windows validation were not exercised. The user elected to leave the Windows gate open after GitHub Actions was blocked by account billing/spending limits; Linux checks do not certify Windows.

Local formatting requires no account and makes no network requests. The generator needs a previously downloaded, hash-verified CLDR source archive. Native macOS GUI acceptance was not run for this slice. Tested executables and the local development bundles are validation artifacts, not a new published release.

`source-sha256.txt` records the source, configuration and documentation state; `artifact-sha256.txt` identifies the macOS release executables and bundle binary. Linux acceptance logs record its tested release executable hash. `evidence-sha256.txt` seals this evidence directory except itself. Captured text logs have trailing whitespace normalized; earlier failed runs are clearly named and retained separately.
