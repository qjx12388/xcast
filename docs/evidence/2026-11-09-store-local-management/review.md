# Separate read-only review

The interaction implementation, Store model and native acceptance script were
reviewed separately from implementation. The review identified two asynchronous
edges before delivery:

- A Refresh during an approved registration could invalidate its completion,
  leaving visible Store/root search results stale despite a successful DB write.
- Reloading after one registration could silently invalidate a second Add dialog.

Completion now refreshes the current Store or root search, preserves newer
queries, and never reopens an exited view. A pending flag prevents a second Add
while registration runs and clears on completion/disconnection. Native acceptance
uses a controlled manifest FIFO to exercise repeated Add and Refresh while
registration is pending.

The final read-only review found no blocker in the requested cancellation,
action-routing, stale-completion, trust wording or Finder-path interactions.
An indefinitely blocked manifest read can keep registration pending until the
read returns or the app exits; this limit remains documented. The reviewer did
not independently run tests or native automation.

Final screenshot inspection exposed long Location values wrapping over adjacent
metadata rows. The shared plain/link metadata renderer now truncates values to
one line and uses the existing tooltip for their full text. Targeted read-only
review found no blocker; icon and link handlers remain on the parent value.

The last path review found that plain `open <directory>` could launch a selected
app bundle. The action now uses `open -R` to reveal/select the folder. Native
acceptance verifies Finder's actual selection for a registered `.app` fixture
and checks that neither its executable nor any extension command ran.
