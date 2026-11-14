# Emoji tone, copy and keep-open comparison — 2026-11-14

This is a bounded continuation of the [section-copy/snippet slice](../2026-11-14-r2-emoji-section-snippet/README.md).
Raycast 2.12.1.0 is the installed macOS ARM64 reference; the current public download
filename matches that version in a separate [dated HTTP check](../2026-11-14-raycast-version-reference/reference.md).
The version match does not prove binary identity or cross-platform equivalence.

## Reference and resulting behavior

The [reference observations](reference/README.md), [manually transcribed results](reference/probe-results.json)
and [hash manifest](reference/manifest.json) record a disposable editor and
`thumbs up` query. Ordinary copy copied 👍 and dismissed the picker. Copy with
Skin Tone offered None, Light, Medium Light, Medium, Medium Dark, Dark; three
Down presses and Return copied 👍🏽, dismissed the picker and exposed a copied HUD.
The observed keep-open shortcut is Option-Return. Its selected action delivered
to the editor, but the reference window was hidden at two seconds. That single
run does not resolve the apparent conflict with its action name.

XCast macOS now dismisses on successful ordinary or per-use tone copy and shows
a copied HUD. Failed clipboard writes leave the picker open. Copy Unicode
behavior is unchanged because this probe did not observe its dismissal. The tone
submenu follows the observed labels/order and copy/paste headings, with existing
glyph previews and localized labels. Option-Return invokes keep-open; modifier
matching is exact. The saved default tone is unchanged by per-use actions.

Keep-open paste now distinguishes keystroke dispatch from launcher restoration.
If dispatch succeeds and restoration fails, usage and AI phrase learning still
record the dispatched variant and the UI retains the restoration warning,
including when a later persistence operation fails. The extension-facing helper
continues to return an error for incomplete restoration. A dispatched keystroke
alone does not prove target receipt. XCast retains its working window restoration
rather than adopting the unexplained hidden reference state.

The macOS global-hotkey handler now updates the root entity through the already
borrowed window context, following the existing deep-link handler. This removes
a nested window update in the path used to reopen the hidden picker.

The Windows/Linux picker also preserves pending AI responses across its tone
view. Cancel restores the originating local or AI duplicate after the deferred
input observer refresh, preventing accidental phrase learning or loss of the
selected AI result.

## Verification

- Desktop: 304 tests and release build passed. Tests cover exact modifier rules,
  labels/order for an already-toned input, and simulated dispatch/restoration
  outcomes. No native restoration-failure injection was performed.
- Launcher: 67 tests, build and strict Clippy passed on the host.
- `cargo clippy --locked -p xcast-desktop --all-targets` passed with existing
  package warnings. The extra `-- -D warnings` run failed on those warnings,
  including Objective-C macro cfgs and older lint/dead-code findings; no warning
  location intersects added desktop lines. Warning cleanup was outside this slice.
- [Linux ARM64 acceptance](linux/README.md): Docker, Xvfb/Openbox and software
  graphics verify in-flight completion during variants, duplicate provenance,
  exact toned copy/learning, AI ordering and unchanged default after restart.
- [macOS native acceptance](macos/README.md): the full 15-request loopback suite
  passed on release SHA-256 `31609bb414cc1e467f7fbb8127429a276a634f12e9932c45c5173b36c4c9d28a`.
  It checks repeated copy/hotkey reopen, exact tone-copy learning/usage, unchanged
  default, and two Option-Return pastes received by a disposable editor with
  picker focus/selection restored. The original clipboard was restored and verified.
  The release shortcut control passed configured activation, restart and conflict
  fallback. Earlier control attempts used a stale debug bundle and are excluded;
  the old-release emoji reopen failures are recorded separately. The precise
  failure cause and an old-release ordinary-hide baseline were not established.

## Open gates

Reference paste-with-tone execution, all local/AI keyboard section boundaries,
in-flight Tab, exact keep-open visibility/state, successful reference snippet-save
return and rich-editor fidelity remain unverified. Fixture AI responses do not
establish model or ranking equivalence. Native Windows validation remains open
by user choice after GitHub Actions billing blocked its job. Linux evidence
covers virtual X11 on ARM64, not Wayland, physical GPUs or input methods.
