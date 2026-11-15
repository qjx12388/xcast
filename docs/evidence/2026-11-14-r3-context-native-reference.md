# Installed Raycast: calculator and browser context reference

Investigation on 2026-11-14 was limited to read-only inspection of `/Applications/Raycast.app`. No personal browser content or Raycast settings were read, no AI or network prompts were sent, and no runtime behavior was observed.

## Artifact identity (static)

REA `open_bundle_resources` and `inspect_plist` returned evidence `ev_7798da5cdb4d390c2851d4eecad00921058436aa5eb02ffbc5fa9379e864bcdd`: bundle identifier `com.raycast.macos`, short version `2.12.1.0`, build `0`, and minimum macOS `26.0`. The resource inspection did not bind an executable digest. REA `open_binary` resolved the arm64 Mach-O `/Applications/Raycast.app/Contents/MacOS/Raycast`, SHA-256 `0408c879737a9c6dbab2101d633f1caf4d0bf9308095e01899d1dcb3a1002696`.

## Findings and limits

REA string searches for `calculator` and `browser-tab` did not return an inventory: Hopper's initial analysis exceeded its 120-second startup deadline and REA reported `cleanup_incomplete`. A subsequent `close_binary` returned successfully. A separate bounded `strings` search of the main executable for `browser.tab` and calculator/placeholder combinations found no matches; this does not establish absence from other bundle members, encoded strings, or executable behavior.

The installed artifact therefore provides **no defensible new finding** about calculator placeholder input workflow or grammar, browser snapshot conversion, or selector semantics. These remain unverified native reference gates; official documentation evidence is recorded separately in [context research](2026-11-14-r3-context-research.md). The version above identifies the inspected bundle, not an observed execution or a claim about the latest available release.
