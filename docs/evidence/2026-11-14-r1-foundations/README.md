# R1 foundation evidence — 2026-11-14

This is the first implementation slice of the [current roadmap](../../roadmap.md).
R1 remains open; these checks certify only the workflows and environments below.
The reference inventory is Raycast macOS/Windows 2.12 and iOS/iPadOS 1.5.4,
researched from public documentation, without authenticated reference-app testing.

## Search identity, aliases and shortcuts

Background catalog refreshes preserve the selected result by ID in both desktop
launchers. Removal falls back to the previous row, clamped to the remaining
results. Editing the query still selects its first result. The macOS call sites
include app indexing, private sync, extension connection/install/metadata and
share revocation; the preview currently refreshes its application catalog.

macOS command shortcuts dispatch only from root Search with a closed action
panel. Notes, forms, argument entry and other active modes retain their drafts.
Failed registration changes track unreleased reservations and remove inactive
dispatch mappings. An incomplete rollback reports restart recovery; simulated
failure tests cover this path, while real OS registration failures remain
unverified.

The Windows/Linux preview adds Alias (Ctrl+Shift+A) and Global Shortcut
(Ctrl+Shift+H) editors: save with Ctrl+Enter, clear with an empty value, cancel
with Escape. Each preserves the other preference. Conflict handling, stable-ID
dispatch, startup restoration and delete/reuse/restart pass Linux X11 automation.
Open editors and AI preserve their drafts and block command dispatch. Native
Windows and function-key execution remain unverified.

Explicitly deleting a stored quicklink, snippet or note atomically clears its
alias and shortcut; alias clearing increments the sync version. Failed database
deletion restores the registered shortcut, reporting a failed restoration.
Temporarily unavailable apps/extensions retain their preferences. Accepted
remote tombstones clear the removed entry's device-local shortcut and quicklink
metadata, preserving conflict-copy content and pending alias-sync edits. Alias
records remain governed by the separate settings collection. Sync completion
reconciles OS shortcuts even while another launcher view is open.

On the macOS host:

```sh
cargo test --locked -p xcast-desktop --quiet
cargo build --locked --release -p xcast-desktop
XCAST_ACCEPTANCE_BINARY="$PWD/target/release/xcast-desktop" \
  python3 scripts/acceptance/navigation-timing.py /tmp/xcast-r1-catalog-after \
    --catalog-refresh --rounds 1
```

- Desktop suite including application/file actions and shortcut recovery:
  **285 passed**, zero failures.
- Release build passed; existing compiler warnings remain.
- Native macOS accessibility regression passed: after an actual periodic catalog
  refresh reordered two isolated entries, the same entry stayed selected. A new
  query selected its first result. The harness uses a temporary profile and
  shortcut, without changing the installed user's settings. [Retained result](catalog-refresh.json).
- An attempted older-bundle comparison failed during selection setup, before
  catalog mutation; it is not a valid before/after reproduction.
- The stalled-catalog HTTP-budget fixture now allows more setup time and reports
  early verification errors without a masking server panic. Product timeouts
  are unchanged; the initial flaky failure's cause was not established.

Core tests with AI enabled: **76 passed**; preview launcher tests: **54 passed**.
Host and Linux preview builds passed. Strict preview Clippy passed with
`cargo clippy --locked -p xcast-launcher --all-targets -- -D warnings`.
This does not establish a clean strict lint run across the whole workspace.

The retained macOS shortcut fixture also passed with its free-key preflight:

```sh
XCAST_ACCEPTANCE_BINARY="$PWD/target/release/xcast-desktop" \
  python3 scripts/acceptance/command-shortcut-delete.py
```

It verified that a registered command shortcut preserves both title and body of
an unsaved note, and verified shortcut release immediately after deletion and
after restart, while retaining the saved registration for an unavailable application. A Carbon
registration probe verifies availability; it does not reassign the shortcut
through the preferences UI or test remote-sync delivery. [Retained result](command-shortcut-delete.json);
original evidence:
`/var/folders/sx/sw22hsbn7n1_3v0vcd0l7c600000gn/T/xcast-delete-shortcut-fh2ac4e7/result.json`;
tested binary SHA-256:
`96526439e97f398dfc879243bb52aeff0324a7393511dffcd4d13418906cea31`.

Native [macOS accessibility](accessibility.md) checks also passed all 12 fixture
checks after fixing action-filter selected ranges and Detail action focus. This
does not establish human VoiceOver usability.

Preview alias/shortcut and Linux session results are recorded separately in
[linux.md](linux.md). Container X11 evidence cannot certify Windows or Wayland.

## Linux installation

The per-user installer stages all required files, validates its desktop entry
and replaces the executable last by rename. Missing resources, malformed
desktop entries and failed binary replacement preserve the old executable,
permissions and application data. Replacing a destination symlink leaves its
target untouched. Linux also exercises upgrading a running executable.

```sh
python3 scripts/acceptance/linux-installer.py
sh -n packaging/linux/install.sh
```

Both commands passed on the macOS host; the Python regression also passed in a
Linux container. The regression is wired into Linux desktop CI. Icon/desktop
metadata can already be replaced if the final executable replacement fails;
the three files are not one atomic transaction and there is no automatic
multi-file rollback.

## Windows installation and GitHub publication

The Windows installer now copies to a temporary file in the destination and
uses file replacement for upgrades. Missing/locked sources and refused target
replacement must leave the previous executable in place; the installer does
not stop a running app. Its new [Windows CI regression](windows-installer.md)
is **pending native execution**: GitHub blocked the isolated validation job before
any steps because of account billing/spending limits. Shortcut creation and executable replacement
remain separate operations, and power-loss behavior has not been measured.
The user elected to leave the native Windows gate open and continue other work.

The release workflow creates a GitHub draft, downloads its assets, compares
the exact four-platform inventory and checksum manifest with the staged files,
and verifies artifact hashes before publication. The
[release-integrity regression](release-integrity.md) passed **14 mock-CLI cases**.
Real GitHub draft/permission behavior is untested; another writer could change
the draft after verification. No external release was created by these checks.

## Performance and remaining gates

[Performance methodology and comparison](performance.md) and its
[machine-readable record](performance.json) cover 20 fresh macOS processes and
40 accessibility-driven searches on a synthetic 10,000-entry catalog. Current
process-to-AX-input startup P95 is 1,154 ms and AX-observed search P95 is 194 ms.
These measurements include sandbox/process creation and AX polling, deny
network and platform context helpers, and apply to the recorded binary hash,
not the final deletion/accessibility build. An earlier app
bundle shows a similar startup delay; the difference from November 11 evidence
remains unexplained. No numeric release budget has been accepted or met.

Still open: physical keyboard and human screen-reader checks, warm activation,
memory/CPU budgets, Windows and Wayland native sessions, clean-machine install/
upgrade/uninstall/recovery across advertised architectures, production signing,
notarization and authenticated updater delivery. Account requirements and
extension process permission boundaries are unchanged. No release was published
by this implementation slice; release publishing remains GitHub-only.
