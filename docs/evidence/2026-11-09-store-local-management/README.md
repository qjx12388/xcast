# Native Mac Store local management

The Store now offers **Add Local Extension…**, **Show Extension Folder**, and
**Refresh Local Extensions** through the existing action panel and footer.
Global actions remain available when search has no matches. Refresh retains
the query. Adding uses the native single-directory picker and an explicit trust
confirmation, then reuses the existing atomic local registration path off the UI
thread. Existing registrations survive validation failures. No account or new
dependency is required.

Registration makes commands available in root search; it does not immediately
execute them. The confirmation explains that packages are unverified, commands
run in a restricted worker, host-mediated actions/data remain available, file
read isolation depends on Node permissions, and background/menu commands may
run after restart. This increment does not strengthen that permission boundary.

Approved registration is allowed to finish after navigation. Completion refreshes
the currently visible Store or root search without reopening an exited view.
Refresh during registration cannot discard the successful mutation's UI update;
a repeated Add while registration is pending opens no additional picker.

## Verification

- [Desktop tests](test.log): **162 passed**. Store assertions cover local action
  ordering, lossless selected-directory encoding, and global actions on no matches.
- [All-target desktop Clippy](clippy.log): passed with existing warnings.
- [Build/ad-hoc development bundle](build.log): passed, including signature verification.
- [Workspace formatting](fmt.log), Python syntax, and `git diff --check`: passed.
- [Native acceptance](native.log): passed **24 checks** with the rebuilt ad-hoc
  bundle; [machine-readable result](native/result.json). This covered empty and
  populated catalogs, grouping, details, keyboard/mouse selection, command
  search, no matches, clear, missing metadata, action routing, the actual Finder
  folder selection (including an app bundle that must not launch), Escape/reopen,
  Add from no matches, picker/confirmation cancel,
  successful addition, duplicate Add while pending, Refresh during registration,
  query-preserving Refresh, invalid packages and root search availability.
  The extension-execution marker stayed absent.

Selected native screenshots:

- [Actions](native/package-actions.png)
- [Trust confirmation](native/local-trust-confirmation.png)
- [Registered package](native/local-add-success.png)
- [Full location tooltip](native/local-location-tooltip.png)
- [Query-preserving refresh](native/refresh-keeps-query.png)
- [Invalid package error](native/invalid-package-error.png)

Screenshot inspection exposed long Location values wrapping over adjacent rows.
Plain/link metadata now stays on one line with a full-text hover tooltip; the
native run checks that the long path remains available. The shared renderer's
existing link handlers were retained; an unrelated extension's metadata-link
click was not separately repeated.

[Separate review](review.md) found and resolved Refresh/completion and repeated-Add
races. The native harness holds registration with a controlled FIFO before
exercising these actions. Early [attempt 1](native-attempt-1.log),
[attempt 2](native-attempt-2.log), and [attempt 3](native-attempt-3.log) failed in
native-dialog cancellation/AX traversal; the harness now clicks labeled native
buttons and resolves AX collections before iteration. Final native checks passed.
The harness isolates the database, restores the input source, stops its app
process, and never invokes an extension command.

Online catalog/search, signed download/install, update/remove, registry and
publishing remain pending. Phase B work remains deferred. Full workspace/bridge
tests, production signing/notarization, and additional OS versions are outside
this desktop-only increment. No remote push or GitHub Actions was run.

An explicitly selected local package can still stall its registration thread
while its manifest is read; there is no registration timeout. The Store remains
usable, but another Add waits for that registration to finish.
