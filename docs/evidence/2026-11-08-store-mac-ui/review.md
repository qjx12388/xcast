# Separate review

The roadmap requires a separate review pass. The reviewer inspected the Store
module and native integration without editing files or operating the GUI.

The initial review found that synchronously opening a manifest on the UI thread
could hang on a FIFO or slow mount. The final implementation reads manifests in
a background thread, opens with `O_NONBLOCK`, checks the opened handle is a
regular file, and limits each JSON read to 256 KiB. A FIFO/oversized-manifest
regression test passes.

The final review found no definite blocker. Async results check the view and
generation before applying, then filter with the current input. A stale result
cannot overwrite a different view or restore an old query.

A regular file on a stalled network filesystem can still keep the background
thread waiting; it does not directly block the UI. The reviewer did not rerun
tests or GUI acceptance; those were performed serially by the implementing agent.
