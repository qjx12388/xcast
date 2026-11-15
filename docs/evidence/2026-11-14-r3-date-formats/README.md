# Custom date/time format acceptance

This partial R3 slice adds quoted Unicode date/time `format` attributes to snippet copy in both clients and the shared macOS keyword renderer. Formats compose with offsets in either attribute order, pipe modifiers and prepared snippet references. One captured instant supplies date, time, fractional seconds, locale and an optional IANA zone. ICU4X 2.4.0 uses baked CLDR data; numeric quarters and fractional seconds use its localized decimal formatter. The supported field/width table is in [text expansion](../../text-expansion.md#custom-datetime-formats).

The parser validates recognized formats before context acquisition, keeps inserted argument values/defaults and reference names literal, and rejects malformed syntax. Unknown attributes without nested braces preserve the whole token literally. Quoted format literals can contain inert braces. Quicklinks retain their prior argument scanning rather than acquiring snippet-only syntax. Patterns have a 1,024-byte limit and output a 1 MiB limit. These are XCast policies pending native comparison.

Review found and fixed regressions in C/POSIX locale handling, Quicklink scanning, quoted reference names and valid non-IANA Unix `TZ` settings. Plain date/time and existing civil offsets retain the captured local clock under those settings; custom formatting explicitly requires a resolvable IANA zone. Fresh-process tests cover `UTC0`, empty `TZ`, `:/etc/localtime`, and a POSIX DST rule. See [source review](source-review.md) and [primary sources](reference.md).

## Final validation

| Platform | Final automated checks | Release build |
| --- | --- | --- |
| macOS ARM64 | Core: 138 default / 157 all features; launcher: 30 library + 52 binary; desktop: 325 | Core, launcher and desktop passed |
| Linux ARM64 | Core: 158; launcher: 36 library + 52 binary | Launcher passed |

The final Linux release launcher passed isolated Docker/Xvfb/Openbox GUI acceptance with a private profile and X11 clipboard. Under `TZ=UTC`, the suite checks exact copy output for formats, both offset attribute orders, quoted apostrophes/double quotes, referenced-child modifiers, and inert braces; argument defaults and unknown locale attributes remain literal and the saved template stays unchanged. Cancellation and duplicate, unclosed, unsupported-pattern, textual-quarter and nested-attribute errors preserve clipboard and usage. The clock oracle includes every second between activation and copy. A separate `TZ=UTC0` run verifies plain date/time and offsets and verifies that custom formatting fails without copying or recording usage. See the [Linux run details](linux/README.md).

The parent agent inspected all seven final screenshots: the argument form, five UTC errors and the UTC0 custom-format error. Screenshots show the expected form/error text; the script assertions verify copy output and preservation. Core deterministic tests additionally cover localized digits, milliseconds, repeated textual field widths, zone transitions and DST gap/fold errors; desktop and launcher tests cover shared snapshots, lazy context, literal values and integration routing. Fresh-process TZ tests run inside the core suite; their four nested one-test reports are not additional top-level tests.

Final logs are `macos/*-final-*.log`, `linux/final-build-test.log`, and `linux/{utc,utc0}/acceptance.log`. All final commands exited successfully. `macos/environment.txt` records the host toolchain. No native macOS GUI or keyword insertion was exercised.

Captured logs have trailing whitespace normalized. Earlier intermediate runs, including corrected failures, are retained separately; `macos/before-tz-fix/` predates the final time-zone fix. Only final logs and final artifact hashes establish the validated source state. `source-sha256.txt` identifies source/configuration/documentation and the acceptance script; `artifact-sha256.txt` identifies tested release executables; `evidence-sha256.txt` seals this evidence directory except itself. Executables are local validation artifacts, not a new release.

## Open scope

This does not establish native Raycast equivalence or 100% parity. Textual quarters (`QQQ`/`QQQQ`), other unsupported fields, explicit locale attributes, `{day}`/`{datetime}`, native regional/system-preference formatting, and library locale fallback behavior remain open. Offset DST gaps/folds explicitly error, a provisional XCast policy. The system locale source is UI/message language, not verified regional or `LC_TIME` preferences. Custom formatting errors when an IANA zone cannot be resolved. The legacy core string API uses deterministic UTC/en-US rather than reconstructing local metadata.

Native macOS GUI/keyword insertion and native Windows behavior were not checked. The Windows validation gate remains open by user choice. No host GUI, browser, clipboard or Keychain interaction was used. Local features remain account-free. ICU4X increases bundled dependencies/data; the actual application size delta was not measured.
