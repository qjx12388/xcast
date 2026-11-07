# Phase B: shared-Space display bounds (2026-11-07)

The user disabled **Displays have separate Spaces**. The acceptance helper reads
`NSScreen.screensHaveSeparateSpaces == false`, confirming the effective setting
rather than relying on a saved preference or assuming logout occurred. The agent
did not change a global setting. macOS is 27.2 (26B123); the existing development
bundle was used. Only owned synthetic windows and their output are archived.

## Accepted scope

- [Straddling result](straddling/straddling-result.json), [log](straddling.log):
  `(-400,100) 600×300` spans the built-in `(0,0,1800,1169)` 2x and left external
  `(-2560,0,2560,1440)` 1x displays. SDK bounds match the request, independent AX
  returns `[-400,100,600,300]`, and owned-window OCR/capture passes. Cleanup
  confirms original `(240,661) 520×288` geometry. Status: `spanning-applied`.
  [Before](straddling/straddling-before.png) / [after](straddling/straddling-result.png).
- [Multi-display result](multi-display/multi-display-result.json), [log](multi.log):
  all four stages pass SDK and independent AX geometry, owned-window OCR/capture,
  active user-Space membership and restoration. Targets cover the external area
  below the built-in display, near the external edge, the built-in display, and
  the original geometry. All moves preserve the single shared `space:6` identity.
  These are bounds/capture checks, not independent per-panel photographs.

The initial [multi-display attempt](multi-display-before-harness-fix.json) failed
an obsolete harness assumption: it expected each display's UUID to identify the
Space. macOS returns a shared `Main` desktop when separate Spaces are disabled.
Independent AX already matched the requested external position and cleanup
confirmed the original rectangle. The harness now reads the AppKit setting:
with separate Spaces enabled it retains per-screen membership validation; with
it disabled it requires the same shared Space, while retaining all geometry
checks. The effective setting is included in both final reports. Straddling now
also asserts SDK result geometry and restoration instead of checking only ID.

## Validation and limits

Python syntax passes. Each native run recompiles the owned AppKit fixture,
window helper and OCR helper with `swiftc`; the final straddling and multi-display
suites pass serially. Independent read-only review found no weakened bounds
checks; its note about missing SDK straddling geometry validation was addressed
and the straddling suite rerun. Desktop/bridge/workspace tests were not rerun
because product code did not change. No new bundle was built in this increment.
The final SDK geometry assertion was added after the multi-display run and only
affects straddling, which was rerun successfully.

This supersedes [earlier straddling rejection](../2026-11-06-phase-b-bounds-byte-paths/README.md)
only for this configuration and rectangle. With separate Spaces enabled, that
same rectangle was asynchronously relocated and explicitly rejected/restored.
Arbitrary rectangles, all display arrangements and full visual parity are not
certified. The updated separate-Spaces-on harness branch was not exercised in
this increment; prior on-mode evidence remains historical.

No new filesystem was supplied, installed or mounted. Actual native non-UTF-8
file operations retain their documented filesystem limitation and remain open.
Phase B is incomplete; Store/C/D were not started. Delivery is local only.
