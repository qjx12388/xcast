# Raycast custom date/time formats: reference evidence

Research date: 2026-11-14. This is documentation research, not a native Raycast test. Primary sources: [Raycast Dynamic Placeholders](https://manual.raycast.com/dynamic-placeholders) ([Markdown](https://manual.raycast.com/dynamic-placeholders.md)) and its linked [Unicode TR35 Date Format Patterns](https://www.unicode.org/reports/tr35/tr35-31/tr35-dates.html#Date_Format_Patterns).

## Raycast's documented patterns

The manual says custom patterns are case-sensitive and gives `{date format="yyyy-MM-dd"}`. The following reproduces the exact pattern widths and descriptions in its reference table; sample values depend on date, locale, calendar, and time zone. [Source](https://manual.raycast.com/dynamic-placeholders)

| Field | Documented patterns | Documented meaning |
| --- | --- | --- |
| Year | `y`, `yy`, `yyyy` | Unpadded, two digits, at least four digits |
| Quarter | `Q`, `QQ`, `QQQ`, `QQQQ` | Number, zero-padded number, abbreviated name, spelled-out name |
| Month | `M`, `MM`, `MMM`, `MMMM`, `MMMMM` | Number, padded number, abbreviated, full, narrow name |
| Day and weekday | `d`, `dd`, `F`, `E`, `EEEE`, `EEEEE`, `EEEEEE` | Day number, padded day, numeric day of week in month, abbreviated, wide, narrow, short weekday |
| Hour and period | `h`, `hh`, `H`, `HH`, `a` | 12-hour and 24-hour numbers with optional padding; AM/PM |
| Minute | `m`, `mm` | Unpadded and padded minute |
| Second | `s`, `ss`, `SSS` | Unpadded and padded second; milliseconds |
| Time zone | `zzz`, `zzzz`, `ZZZZ`, `Z`, `ZZZZZ` | Short/long zone name, abbreviation and offset, RFC 822 offset, ISO 8601 offset as described by the manual |

The manual's examples include `EEEE, MMM d, yyyy`, `MM/dd/yyyy`, `MM-dd-yyyy HH:mm`, `MMM d, h:mm a`, `MMMM yyyy`, `MMM d, yyyy`, `E, d MMM yyyy HH:mm:ss Z`, `yyyy-MM-dd'T'HH:mm:ssZ`, `dd.MM.yy`, and `HH:mm:ss.SSS`. It uses single quotes for literal text, including `'T'` and `'on the eve of'`. Its table says examples are based on 15 June 2022 2:45 PM UTC, but also shows IST time-zone samples and second/millisecond examples; treat those as illustrations, not one internally consistent clock fixture. [Source](https://manual.raycast.com/dynamic-placeholders)

The manual links the Unicode pattern reference; Unicode specifies pattern syntax and escaping in greater detail, including doubled apostrophes for a literal apostrophe. That is a Unicode rule, not proof of every Raycast implementation detail. [Source](https://www.unicode.org/reports/tr35/tr35-31/tr35-dates.html#Date_Format_Patterns)

## Attributes, defaults, and gaps

Raycast documents `{date format="yyyy-MM-dd" offset="+3M -5d"}`. It does not demonstrate reverse attribute order or establish a complete grammar. Default date/time formatting follows system regional preferences. `locale` is documented on date, time, datetime, and day, supports hyphenated identifiers and Unicode extensions, can combine with offset, and cannot combine with `format`; unsupported system locales are invalid and do not expand. The custom-format examples specifically use `date`, so exact behavior on every other placeholder needs verification. [Source](https://manual.raycast.com/dynamic-placeholders)

The manual does not establish full supported pattern grammar beyond its table, unsupported-letter behavior, invalid quoting or empty formats, duplicate attributes, all offset ordering and DST/month-end semantics, locale/calendar selection for custom patterns, exact matching of system preferences, or equivalent behavior on every platform. Native checks remain necessary. ICU or Unicode behavior is useful implementation guidance, not direct evidence of Raycast behavior.

## Implementation candidates

- **ICU4X:** [`icu_datetime`](https://docs.rs/icu_datetime/latest/icu_datetime/) supports localized date/time formatting; version 2.4 exposes [lower-level pattern-string APIs](https://docs.rs/icu_datetime/latest/icu_datetime/pattern/) and localized date/time names. Its ordinary formatting API uses semantic skeletons, not raw custom patterns. Prototype the pattern API against every documented field and width, including quarters, `F`, zone names and offsets, before assuming complete coverage. Check locale and time-zone data, target support, binary footprint, dependency and Rust-version requirements.
- **ICU4C:** [ICU SimpleDateFormat](https://unicode-org.github.io/icu/userguide/format_parse/datetime/) supports explicit patterns and locale data. It is a mature alternative but needs a reproducible packaging and linking plan for each target.
- **System formatters:** Apple's [date formatting guide](https://developer.apple.com/library/archive/documentation/Cocoa/Conceptual/DataFormatting/Articles/dfDateFormatting10_4.html) describes locale preferences and explicit format strings; it is Apple-specific. Windows [`GetDateFormatEx`](https://learn.microsoft.com/en-us/windows/win32/api/datetimeapi/nf-datetimeapi-getdateformatex) formats dates with Windows format pictures, not a drop-in Unicode date/time pattern implementation. Platform formatters and data may differ from one another and from Raycast.
- **Pre-slice dependencies:** XCast used `chrono` for naive offset arithmetic; its strftime patterns differ from the documented Unicode patterns. The earlier date/time interface supplied local ISO strings to seconds without retaining milliseconds, locale, zone identifier, offset, or user formatting preferences. See the implementation status below for the subsequent changes.

## Research recommendation before implementation

Evaluate ICU4X's pattern API with a small isolated, deterministic prototype covering the entire documented table and quoted literals, then decide on a shared engine and data packaging with actual cross-platform build evidence. If coverage is adequate, prefer the complete documented set over a hand-built numeric subset. Capture one typed clock context with the required date, time, fractional seconds, locale and time-zone information; preserve one captured instant across placeholders and define how offsets affect the zone before rendering. Bound untrusted pattern size and output, and test formatting with offsets, modifiers, references and error paths. Keep full locale, time-zone transition and native fidelity claims open until validated against Raycast and each target.

## XCast implementation status

The current slice uses ICU4X for quoted date/time `format` attributes, with
offsets in either attribute order and pipe modifiers. Production captures one
instant, optional IANA time zone, UI/message locale and fractional seconds; the legacy
core string API uses UTC and `en-US`. `sys-locale` selects UI/message language,
not verified regional or `LC_TIME` preferences; absent, `C` or `POSIX` uses
`en-US`. A valid Unix IANA `TZ` override, including a leading `:`, is honored.
When a valid local `TZ` cannot be resolved to an IANA zone, plain date/time and
civil offsets use the local clock snapshot, while custom formatting returns an
error. Numeric quarter and fractional-second
fields use localized decimal digits. Numeric quarter patterns `Q`/`QQ` are supported, but
`QQQ`/`QQQQ` return explicit errors; other unsupported pattern fields also
remain open. See the [implemented pattern table](../../text-expansion.md#custom-datetime-formats)
for exact widths and limits. With a named zone, civil offset gaps and folds fail
as a provisional XCast policy; ICU locale fallback, system preferences and Raycast equivalence
remain unverified. macOS/Linux automated tests and release builds plus isolated
Linux GUI checks passed; see [validation evidence](README.md). Native macOS
interaction and Windows validation remain open.
