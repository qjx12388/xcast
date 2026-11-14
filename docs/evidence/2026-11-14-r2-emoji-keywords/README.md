# Emoji custom keywords: acceptance evidence

On 2026-11-14, `scripts/acceptance/emoji-symbols-window.py` passed against the optimized macOS desktop binary with SHA-256 `a4072d8b8cedebdd5eb4bcaf7cb0b34659ce4f81ada4b7e60375d20c19d70dd5`. See [macos.json](macos.json) for the machine-readable checks and [keyword-editor.png](keyword-editor.png) for the foreground XCast window.

The native run exercised Command-E and the visible Edit Custom Keywords action, focused field and cursor navigation, add/edit/cancel/clear, persistence across restarts, combined built-in and custom search, and category filtering. It also reran the existing grid, tone, pin, copy, native paste, and unavailable-target checks. The original complete multi-item clipboard was restored and verified. The isolated test data and disposable target were used.

An earlier run exposed a host-form synchronization bug: the visible input changed but saving persisted an empty keyword. The desktop implementation was fixed and rebuilt before this passing run. The screenshot was reviewed and shows the intended editor and field contents.

The Linux ARM64 Xvfb preview passed add/restart/search/copy/edit/cancel/clear and normal cursor movement on debug binary SHA-256 `b617296a55bf881d7da97f955a91fb754edf80c0aacefe3d3ad133db11c33a82`; see [linux.txt](linux.txt) and the [editor screenshot](linux.png). The [620×580 long-name screenshot](linux-long-name.png) shows the selected name constrained beside the complete Edit Custom Keywords button. The container lacks some Unicode glyphs. This is Xvfb preview acceptance, not a native Linux desktop session. The optimized Linux ARM64 binary built successfully with SHA-256 `a9fe51e72ed5a3180b6b7555923a33ee039e1158edb4f1bc8b4a7bd93e2cb4d2`, but was not runtime accepted. The optimized host preview binary built with SHA-256 `ad50e7587ef7458e977411aca9b470d3fc217587ae5b4e54b1e6ce0614a8404f`.

The touched packages passed 432 tests: 85 core (AI feature enabled), 290 desktop, and 57 preview launcher (29 library and 28 binary). Core validation covers old-preference migration, 512 Unicode characters, the 1,000-record limit, rejection without overwrite, combined search and exact-tone keyword isolation.

This evidence does not establish behavior on Windows, Wayland, physical IMEs, or screen readers, and does not compare an installed Raycast runtime. The [reference note](reference.md) distinguishes documented Raycast behavior from XCast-specific choices. Tone-variant keyword mapping and input validation are covered separately by core tests, not by this native run.
