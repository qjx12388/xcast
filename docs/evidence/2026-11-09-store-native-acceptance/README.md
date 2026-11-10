# Store native UI acceptance — 2026-11-09

**Passed** both serial native scenarios on the same rebuilt development bundle
on macOS 27.2 (26B123), arm64, in an unlocked desktop session. This closes the
Store native UI gate left open in [the preceding delivery](../2026-11-09-store-online/README.md).

The accepted `xcast-desktop` executable SHA-256 is
`bea2c46226ffc7431e8c29eca68e0f698b7dc34472440c150ce30d33167c5c8b`;
see [binary-sha256.txt](binary-sha256.txt), [macos.txt](macos.txt) and
[bundle.log](bundle.log). The bundle is ad-hoc signed, not production signed.

## Native execution

Executed sequentially from the repository root:

```sh
python3 scripts/acceptance/extension-store-window.py --online --output /tmp/xcast-store-native-online-final3
python3 scripts/acceptance/extension-store-window.py --output /tmp/xcast-store-native-local-final3
```

Both runs used fresh isolated `XCAST_DATA_DIR` directories. Online acceptance
used a loopback registry with a newly generated Ed25519 signing key. Captures
contain only the owned app window. Fixture private keys, helper binaries and
extension packages are not retained here. Temporary keyboard-source changes
were restored and owned app processes stopped by the harness.

| Scenario | Accepted behavior | Evidence |
| --- | --- | --- |
| Signed online catalog | Search; install cancellation and approval; registration; version 1 to 2 update and trust confirmation | [result](online/result.json), [run](online/run.log), [search](online/online-search.png), [update](online/online-update-available.png), [confirmation](online/update-confirmation.png) |
| Installed management | Command-name search online and offline; offline removal cancellation and approval; saved-data marker survives removal; extension execution marker absent | [command search](online/installed-command-search.png), [offline](online/offline-installed.png), [removed](online/online-removed.png) |
| Local browsing | Empty/grouped catalogs, details, invalid metadata, keyboard/mouse selection, command search, no matches, clear, back/reopen; Finder reveals the selected app-bundle directory without launching it | [result](local/result.json), [run](local/run.log), [details](local/package-details.png), [actions](local/package-actions.png), [selection](local/mouse-selection.png) |
| Local addition | Native picker cancellation; trust cancellation and approval; repeated Add blocked while pending; Refresh during registration; registration completion; full location tooltip; query retained on refresh | [trust](local/local-trust-confirmation.png), [pending](local/duplicate-add-pending.png), [completion](local/local-add-success.png), [tooltip](local/local-location-tooltip.png), [refresh](local/refresh-keeps-query.png) |
| Local errors/removal | Invalid addition fails visibly without damaging registrations; removal cancellation and approval; local source preserved; added root command discoverable; extension execution marker absent | [error](local/invalid-package-error.png), [confirmation](local/local-remove-confirmation.png), [removed](local/local-removed.png), [root command](local/added-root-command.png) |

Key final-bundle screenshots were visually inspected in addition to OCR checks.
Filesystem and registration assertions check mutation results independently of
the visible labels.

## Failure found and fixed

The initial native online run stalled at Update. A registered Store package was
also listed as a local extension, whose selected row had no Update action.
Registration canonicalizes paths, while receipts retained a data-directory alias
(`/tmp` versus `/private/tmp`), so the local row was also mislabeled unverified.
See the [failing action panel](before-fix/action-update.png) and
[failing model regression](regression-before-fix.log).

The Store now reconciles receipt paths with canonical registration paths and
keeps one actionable managed row online or offline. It preserves the removed
row's package-title and command-search terms and counts only remaining local
packages. A symlink regression covers deduplication, managed actions and search
in both catalog states.

The harness now rejects an action popup reporting “No matching actions”, even
when its background contains the requested action's text. Its repeated-Add
assertion was updated to the current “An extension operation is in progress…”
status and checks that registration has not completed while the fixture is held.

## Supporting validation and limits

- Desktop tests: **172/172**; [desktop-tests.log](desktop-tests.log).
- Desktop all-target Clippy passed with existing warnings; [clippy.log](clippy.log).
- Formatting, diff whitespace and Python compilation passed; [static.log](static.log).
- Build and ad-hoc signature verification passed; [bundle.log](bundle.log).

Workspace, bridge and disposable PostgreSQL registry results remain recorded in
the [preceding delivery](../2026-11-09-store-online/README.md); those untouched
packages were not retested in this UI-only follow-up. No push, Actions run or
live registry deployment was performed.

Production signing remains open: [signing-identities.log](signing-identities.log)
reports **0 valid identities**. Developer ID signing, notarization, Gatekeeper,
hardened-runtime execution, clean-Mac and cross-version coverage are not accepted
by this development-bundle run. Full Raycast visual parity and unrelated native
compatibility gaps remain outside this Store acceptance.

No account is needed for browsing or local use. Registry signatures authenticate
metadata, not extension safety. Workers can request host-mediated actions and
data; file read isolation depends on Node permissions.
