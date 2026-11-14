# macOS native acceptance

On 2026-11-14, `python3 scripts/acceptance/emoji-ai-window.py` passed against release desktop binary SHA-256 `83306f5eb6dbba86b5ce5939246374f6ed6897e56e4280e0a31e3c0aeeedb309`, using an isolated profile and loopback OpenAI SSE provider. The original clipboard was restored and verified.

The run checked exact ordered local and AI section copies, picker hiding, no keyword learning from section copies or snippet creation, canceled draft restoration of query, category and selection, and two distinct saved snippets with identical names and values. It also exercised combined results, AI refresh and failure, category preservation, action-menu response timing, saving and persistence, and successful and failed paste paths. The retained JSON and screenshots contain no provider configuration or profile. The Cmd+L draft-abandonment route and skin-tone-specific keyword saving were not checked in this run.

The visibility assertion uses the on-screen Core Graphics window list: hidden windows can remain present in the accessibility tree. An earlier attempt used AX window presence and was corrected before this passing run.
