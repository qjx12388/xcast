# macOS native symbol acceptance

On 2026-11-14, `python3 scripts/acceptance/emoji-symbols-window.py` passed against `target/release/xcast-desktop` SHA-256 `e89454656131b1e5f0ff5debda246f1785f8b19d58b34038d6f451f1f34481c4`. The machine-readable results are in `macos-acceptance.json`.

The native accessibility and clipboard checks covered copying and Copy Unicode, including exact source identity and a single usage increment per action, for Greek letters (including accented and final forms), punctuation, and the aliases `full stop`, `solidus`, `commercial at`, and `reverse solidus`. They also verified Letters and Punctuation category filtering and Japanese locale fallback for Greek alpha. The broader picker workflow, including native paste, passed. The original clipboard was restored and verified.
