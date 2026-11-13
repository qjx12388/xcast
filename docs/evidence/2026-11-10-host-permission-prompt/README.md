# Host permission prompt — 2026-11-10

Run `python3 scripts/acceptance/docker-https-prompt.py` in an unlocked macOS GUI session. The script extracts the current production JXA prompt, inserts a test-only modal-loop probe, and operates only on its own dialogs. It opens no URL and shares no clipboard data.

On the development Mac, the script passed for both Open URL / Deny and Share Clipboard Text / Share. The probe checked the complete synthetic text, read-only and selectable settings, the initial top position after modal layout, programmatic scrolling to the end and back, and Deny as the default button. It pressed the corresponding native buttons and verified the returned values. An earlier manual click also returned Deny. The Rust tests cover session-close cancellation.

This verifies AppKit programmatic scrolling; a physical scroll wheel and the full Docker-to-host permission flow were not verified by this script. No desktop screenshots or private content are included. Temporary diagnostic artifacts were created under `/tmp/xcast-prompt-check/`; these are ephemeral and may contain desktop screenshots and should not be published.
