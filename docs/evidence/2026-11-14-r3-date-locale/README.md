# Date locales and regional defaults acceptance

This partial R3 slice implements `{date}`, `{time}`, `{day}` and `{datetime}` with quoted `locale` attributes, optional offsets in either order, and explicit rejection of `format` plus `locale`. It retains reference snapshots, modifier ordering, inert arguments/defaults, lazy context reads, and error/cancel preservation of clipboard and usage. Both snippet-copy clients and the shared macOS keyword renderer use the core implementation. Local formatting needs no account or network access.

The [reference](reference.md) records the current Raycast manual and a read-only probe of the installed Raycast 2.12.1.0 artifact. No native Raycast placeholder execution was obtained. The documented French date and 24-hour examples have direct tests; exact style/error equivalence remains open. The [independent review](source-review.md) found no blocking issue in the reviewed scope.

## Formatting policy

Explicit locales use ICU4X medium date, short time, full weekday and combined date/time styles. Unicode calendar selection converts the captured ISO date; offsets retain Gregorian wall-calendar arithmetic. Locale validation requires hyphens and a known language through the bundled CLDR quarter-name inventory/fallback, which approximates supported locales rather than enumerating operating-system support. Unsupported calendar/hour-cycle preferences fail; `h11`, `h12`, `h23` work, while `h24` is rejected by ICU4X 2.4. Some unrelated Unicode extensions may be ignored.

Captured macOS defaults without `format` or `locale` use CoreFoundation current regional preferences, including the host's 24-hour override that differs from explicit `en-US`. The new native formatter matched all eight independent Swift Foundation probe outputs across UTC and Los Angeles (`macos/native-default-*`); the root `native-reference-foundation.*` probe separately demonstrates the override. Foundation agreement does not establish Raycast behavior. Locale preferences are read at rendering time; the instant, locale identifier and named zone are captured once. Without a resolvable zone, a synthetic UTC instant preserves the captured local wall time. Offset DST gaps/folds fail explicitly.

Linux/Windows defaults use ICU4X with the captured UI/message locale, so regional overrides remain a fidelity gate there. Deterministic RFC3339 constructors retain ICU defaults on all platforms. The legacy core string API preserves plain date/time strings; new day/datetime and explicit attributes use the deterministic UTC/en-US fallback. Custom formats retain the existing captured-locale Gregorian behavior and cannot combine with locale.

## Validation

| Platform | Automated tests | Release build |
| --- | --- | --- |
| macOS ARM64 | Core all features: 167; launcher: 30 library + 54 binary; desktop: 327 | Core, launcher and desktop |
| Linux ARM64 | Core: 165; launcher: 36 library + 54 binary | Launcher |

macOS commands: `cargo test --locked -p xcast-core --all-features`, `cargo test --locked -p xcast-launcher`, `cargo test --locked -p xcast-desktop` and `cargo build --release --locked -p xcast-core -p xcast-launcher -p xcast-desktop`. Final logs are `macos/*final*.log`; the toolchain is in `macos/environment.txt`. Nested one-test processes in the core log test timezone overrides and are not additional top-level tests. Existing compiler warnings remain.

Linux acceptance uses a read-only source mount, private profile and Docker/Xvfb/Openbox clipboard. It covers explicit French date/day/datetime and en-US h23 time, both offset orders, captured locale defaults, custom datetime, referenced-child uppercase transforms, inert defaults/input, stored-template preservation, cancellation and invalid/conflicting locales. Its independent Python UTC oracle considers every second between activation and copy. All six final screenshots were inspected: the argument form and format/locale conflict error in each locale. They show the expected form and error; script assertions establish copied output and side-effect preservation. See [Linux commands and results](linux/README.md).

## Open gates

This implements the documented syntax and baseline behavior; it does not close exact native Raycast output, parsing, calendar, locale inventory, Unicode-extension or error fidelity. Native macOS GUI/keyword insertion was not exercised. The user elected to leave native Windows validation open after GitHub Actions was blocked by billing/spending limits; Linux evidence does not certify Windows. Portable regional overrides and field-specific Quicklink/AI reference behavior remain open. No release or packaging changes were made for this slice; release executables are local validation artifacts.

`source-sha256.txt` records source/configuration/documentation state; `artifact-sha256.txt` records the tested macOS release executables. Linux logs identify its release executable. `evidence-sha256.txt` seals this directory except itself. Retained text logs have trailing whitespace normalized.
