# macOS cursor snippet acceptance

On 2026-11-14, run from the repository root against the release desktop binary:

```sh
python3 scripts/acceptance/cursor-snippets.py target/release/xcast-desktop
```

The final run is `xcast-cursor-acceptance-run6.log`. The binary SHA-256 was `c6b136c42f267786e521d9ad2e531fe0f577fa33e120f7894132a0293dd3f90a`. The test used an isolated data directory and owned AppKit editor, confirmed Accessibility and Input Monitoring, temporarily selected ABC, returned the launcher to search, and focused the editor. The original Chinese input source was restored and both owned processes stopped. The launcher must be in search mode and inactive for expansion.

The script verified the exact expanded editor contents and then typed `Z` to prove caret placement. The following strings include an emoji, a combining acute accent where shown, and the trailing delimiter space:

| Case | Editor contents after inserting `Z` |
| --- | --- |
| Beginning | `Z😀é尾 ` |
| Middle | `😀éZ尾 ` |
| End, before delimiter | `😀é尾Z ` |
| Referenced child | `A😀Zé尾 ` |
| Argument containing literal `{cursor}` | `A{cursor}Z尾 ` |

Earlier logs are retained for context. The first attempts did not expand while the Chinese IME was active or while the launcher remained in the Text Expansion panel. Run 4 passed the first two cases but repeated fixture restarts caused an editor-focus timeout. Run 5 passed four cases but used an invalid accessibility target for the interactive argument. The final harness reuses the editor and types into the focused argument field. macOS emitted sandbox-extension diagnostics for the temporary fixture app; the final run nevertheless completed all assertions.

This run does not establish native warning or focus-race failure-path behavior; those gates remain open.
