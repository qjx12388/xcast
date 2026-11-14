# macOS native acceptance

On 2026-11-14, `python3 scripts/acceptance/emoji-ai-window.py` passed against `target/release/xcast-desktop`, SHA-256 `31609bb414cc1e467f7fbb8127429a276a634f12e9932c45c5173b36c4c9d28a`. The isolated OpenAI-compatible loopback fixture handled 15 requests. The original clipboard was restored and verified. Results are recorded in `result.json`.

The run verified ordinary copy hides the picker and the configured launcher shortcut reopens it; tone-copy submenu selection copied and recorded the chosen variant, learned its AI query, and left the default tone unchanged. Option-Enter delivered two consecutive pastes to a disposable editor and returned focus and selection to the picker each time. Existing AI, section-copy, snippet, Unicode, error, and persistence checks also passed. Launcher restoration failure and clipboard restoration failure were not injected in this native run.

A separate `launcher-shortcut.py` control, with its `APP` variable overridden to the same release executable, passed the configured shortcut, restart, and conflict fallback checks. Earlier emoji acceptance attempts against release SHA-256 `2c05a636862abfd68eaa209d9759bbe2498a62ddce025d07107b739e02a7c740` failed to reopen after copy; each restored the clipboard. Initial launcher control attempts used its hardcoded debug bundle and are not evidence about either release binary.
