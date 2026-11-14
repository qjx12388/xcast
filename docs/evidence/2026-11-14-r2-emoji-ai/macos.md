# macOS emoji AI acceptance

The native window acceptance passed on 2026-11-14 using an unlocked macOS session and an isolated loopback OpenAI SSE fixture. The release desktop binary SHA-256 was `7c9cf191fe3ab3658a23c01ac8cb5c615b2bfcc4a7ee6fa62424c6d565d85661`.

Run `python3 scripts/acceptance/emoji-ai-window.py` after building `target/release/xcast-desktop`. The test uses a disposable profile and restores and verifies the original clipboard when it owns the last write. The retained result and screenshots contain no provider configuration or profile.

The run checked disabled-by-default requests, loading, no-match and Tab alternatives, stale responses, provider failures, invalid catalog values, optional keyword saving and deduplication, immediate local lookup after saving, restart persistence, repeated paste-and-keep-open, failed paste, and provider request boundaries. Skin-tone-specific keyword saving was not verified in this run.
