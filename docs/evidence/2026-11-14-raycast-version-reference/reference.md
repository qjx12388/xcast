# Raycast release reference — 2026-11-14

Checked Raycast's public release information on 2026-11-14 at approximately 21:37–21:39 UTC. The first release listed on both official platform changelogs is **v2.12, dated November 13, 2026**: [macOS changelog](https://www.raycast.com/changelog/macos), [macOS v2.12](https://www.raycast.com/changelog/macos/2-12), [Windows changelog](https://www.raycast.com/changelog/windows), and [Windows v2.12](https://www.raycast.com/changelog/windows/2-12). Both release notes lead with the rebuilt Calculator; they contain platform-specific text and should be audited separately.

A HEAD request to Raycast's [macOS download](https://www.raycast.com/download) redirected to its [ARM64 download endpoint](https://x.raycast-releases.com/download/web?platform=macos&architecture=arm64), which redirected to `Raycast_2.12.1.0_f0ac270893_arm64.dmg`. The installed macOS reference, previously reported as **2.12.1.0**, therefore matches the version in the current public ARM64 direct-download filename. The [Windows x64 endpoint](https://x.raycast-releases.com/download/web?platform=windows&architecture=x64) redirected to `Raycast.Package_2.12.1.0_f0ac270893_x64.msix`. No binary was downloaded or installed in this check.

These redirects establish the filenames returned to these requests, not all channels, architectures, regional rollouts, or future availability. In particular, the Windows direct-download endpoint does not establish the current Microsoft Store version or an installed Windows reference. Matching a version also does not establish behavioral parity across platforms.

For the audit, compare the installed macOS reference against the v2.12 release notes, especially the rebuilt Calculator, and preserve the Windows native verification gate until an appropriate Windows environment is available.

The sanitized [machine-readable observations](observations.json) retain the request timestamps, redirect statuses and locations, and bounded text from the first changelog entries.
