# macOS Secure Input: read-only diagnosis

Observed during the 2026-11-11 investigation: Carbon
`IsSecureEventInputEnabled()` returned true. The IORegistry session's
`kCGSSessionSecureInputPID` was 1221, and that PID was a live iTerm2 process.
The user reported that iTerm2's Secure Keyboard Entry menu was not checked;
accessibility inspection returned the menu mark character `-`. The inspected
terminal descendants' TTYs did not have ECHO disabled. This is a point-in-time
observation, not proof that every possible secure-input owner or password
control was identified.

The installed iTerm2 reports version 3.6.9. Its matching official
[v3.6.9 menu-validation source](https://github.com/gnachman/iTerm2/blob/v3.6.9/sources/iTermApplicationDelegate.m)
sets the menu to `NSControlStateValueMixed` when the controller reports
`isEnabled` and not `isDesired`. The matching
[controller source](https://github.com/gnachman/iTerm2/blob/v3.6.9/sources/iTermSecureKeyboardEntryController.m)
defines `isEnabled` using the system-wide Carbon query and `isDesired` using
the user preference or current session password-prompt detection, subject to a
temporary-disable flag. Thus the observed dash is consistent with the mixed
state: system secure input is active while this controller does not currently
want it. Menu validation is a snapshot, and this does not identify which code
made the outstanding request.

Apple's locally installed macOS SDK `CarbonEventsCore.h` documents that
`EnableSecureEventInput` is counted and needs matching disable calls; the query
reflects any process. It also says a crashed application's secure input is
automatically disabled if no other application has enabled it. The iTerm
controller tracks its own successful enable/disable calls in `_count`; this is
not evidence of every possible system or framework reference. The PID and dash
do not establish whether a reference is stale, which component requested it,
or whether another active secure input exists. TTY ECHO alone cannot establish
those facts either.

If a user chooses to investigate an apparent stuck state, first finish any
password entry and save work. A normal iTerm2 exit followed by read-only checks
of the Carbon state and session PID can help distinguish an iTerm-associated
state from one that persists independently; it is not guaranteed to clear a
request held by another application. Exiting is a diagnostic option, not a
proven necessary fix. Repeatedly toggling the menu changes the user's setting
and cannot be assumed to balance an unrelated outstanding request. No setting
was changed and no application was terminated during this diagnosis.
