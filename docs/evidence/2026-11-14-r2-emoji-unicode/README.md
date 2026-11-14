# Copy Unicode — 2026-11-14

This partial R2/R8 slice adds account-free Copy Unicode to both emoji pickers.
The [runtime reference](reference.md) records five actual clipboard payloads
from Raycast for macOS 2.12.1.0, including `!` → `U+21`. This identifies the
observed build; it does not establish the latest available Raycast version.

XCast copies each scalar of the selected sequence as uppercase hexadecimal,
with one `U+` prefix per scalar, no zero padding and ASCII spaces between
scalars. Variation selectors, ZWJ components and skin-tone modifiers are
preserved. Copy Unicode does not paste into another app. Usage is recorded
against the selected original sequence, rather than the formatted payload.

The macOS picker adds a localized action-panel item and ⌥⇧⌘C, with the same
shortcut supported inside the action panel. Existing clipboard busy/error and
stale-result handling apply. The preview adds a localized button in a separate
row to retain its minimum-width layout, plus Ctrl+Alt+Shift+C. Input composition
and configuration editors suppress the shortcut. Existing pin/tone/default
controls and action indices remain intact.

## Package checks

- Core: **73 tests passed**, including scalar formatting for Latin, VS16, ZWJ,
  astral and tone-modified sequences, plus empty text.
- Preview: **59 tests passed**; core and preview builds passed.
- Desktop: **293 tests passed**; optimized desktop build passed.

## Acceptance

The [macOS picker result](macos.json) records a passing full picker acceptance:
[menu activation](macos-action.png), the shortcut, `©` → `U+A9`, summation, rocket, VS16 heart, ZWJ
and tone-modified output. Each Unicode action increments only the original
sequence's persisted usage. The complete pasteboard was restored and verified.
The tested optimized desktop SHA-256 is
`5526790e76d5b30ebd97b2ffae8a955eb49165e970f0269b2fcf843dcd6b91a6`.

The [Linux record](linux.md) and [complete transcript](linux.txt) cover the
optimized ARM64 preview under Xvfb with Noto Color Emoji. Actual mouse activation
of the button at 620 × 580 copies `$` as `U+24`; the shortcut copies the ZWJ
sequence. The test checks original usage identity and suppression inside the
custom keyword editor. Parent visual review confirmed the button fits the minimum
window size. The tested optimized preview SHA-256 is
`37b4673fe461c1a08640d44120d5bf6970322674599c9d83982d4a0dbbef8e63`.

A separate macOS inline-completion regression run on the same desktop build
reopened an intermittent identical-token field-switch issue: the second focused
field showed no suggestions ([failure screenshot](macos-inline-field-switch-failure.png)).
This is separate from the passing picker checks and remains an open gate. Focused
loops with initial acceptance, first-field dismissal and second-field activation
passed 10/10 using accessibility focus and 10/10 using keyboard Tab; those green
loops do not explain the full-scenario failure or establish a fix. Diagnosis
continues separately.

## Limits

Native Windows validation remains open by user choice after GitHub Actions
billing/spending limits blocked execution. Linux Xvfb acceptance does not certify
Wayland or physical Linux hardware. Physical keyboard/IME and human screen-reader
checks remain open. The reference did not verify tone-modified Copy Unicode;
XCast's selected-tone behavior is separately checked and is not asserted to be
Raycast's exact behavior. The reference probe and macOS acceptance preserve and
verify the complete pasteboard, but NSPasteboard has no atomic compare-and-write;
identical concurrent writes cannot be distinguished. Avoid concurrent clipboard
activity when running those probes. The existing catalog includes Unicode emoji and Sm/Sc/Sk/So symbols;
plain punctuation such as `!` is absent, although Raycast exposes it. The formatter
unit test covers `!`; native XCast checks use `©` (macOS) and `$` (Linux) for low-codepoint cases.
Catalog punctuation coverage, localization and optional AI suggestions remain
subsequent work.

## Subsequent regression resolution

The localization slice supersedes the open inline-focus gate above. Synchronizing
the field-switch predicate exposed a separate accessibility request rejected
during asynchronous extension value updates. A target-field/session focus identity
fix passed two consecutive full native inline regressions on the optimized build;
[diagnosis and verification](../2026-11-14-r2-emoji-localization/accessibility-focus.md)
record the contract and limits. The original failure and focused loops remain
historical evidence. Localized catalog search is now implemented with the
[fallback and platform limits](../2026-11-14-r2-emoji-localization/README.md).
