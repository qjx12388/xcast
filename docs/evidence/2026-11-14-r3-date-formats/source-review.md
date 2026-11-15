# Independent source review: custom date formats

Compared the current changes with `6a61c424`, reviewing the date-format engine, locale and zone capture, date offsets, argument and reference parsing, and desktop and portable launcher dispatch. This is a source review, not native Raycast or Windows validation; test execution and acceptance evidence are tracked separately.

Three findings were addressed during review: the system locale fallback handles absent, `C`, and `POSIX` locales (the Unix locale library removes encoding suffixes); Quicklinks no longer parse snippet-only date syntax; and the argument scanner skips the complete quoted snippet reference name. Regression tests cover these cases. The documentation now identifies the actual UI/message locale source and the regional-preference gap.

A further regression affecting valid non-IANA Unix `TZ` settings was addressed: plain date/time and civil offsets now use `chrono::Local` derived from the same captured instant, while custom formats return an explicit error when an IANA zone cannot be resolved. Fresh-process tests exercise `UTC0`, an empty value, `:/etc/localtime`, and a POSIX DST rule; a unit test covers the fallback and custom-format error. Strict explicit-zone construction is retained. No remaining source-review blockers were identified for this scoped slice.

Custom formats remain a partial implementation. Quarter names, explicit locale attributes, native preference formatting, and DST ambiguity behavior remain open; native Windows verification is also open. This note does not seal evidence or assert full parity.
