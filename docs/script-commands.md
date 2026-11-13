# Script Commands (macOS development preview)

Register a local folder, then restart the launcher to see the commands:

```sh
cargo run -p xcast-desktop -- script-commands-add /absolute/path/to/scripts
cargo run -p xcast-desktop
```

Folders are rescanned on launch and when registered again. Removed scripts are
pruned; temporarily missing registered folders remain registered but lose their
entries until they return. Overlapping roots and symlinks escaping a root are
rejected or skipped. Scripts must be executable UTF-8 files with a shebang.

```sh
#!/bin/sh
# @xcast.schemaVersion 1
# @xcast.title Greeting
# @xcast.mode fullOutput
# @xcast.argument1 {"type":"text","placeholder":"Name"}

printf 'Hello, %s\n' "$1"
printf '%s' "$1" > "$XCAST_SCRIPT_STORAGE/last-name"
```

Arguments 1–3 must be consecutive. Text and password fields and dropdowns are
supported; dropdown values must match a declared option. Text arguments support
`optional` and `percentEncoded`; values are passed as separate argv entries,
including passwords, which may be visible to other processes running as the
same user. Enter advances through fields; ⌘Enter submits them. `packageName`, `platform macos`, and
`currentDirectoryPath` (absolute, `~`, or relative to the script) are understood.
`needsConfirmation true` requires explicit local confirmation before execution;
the backend also rejects unconfirmed runs. The older `@raycast.*` metadata
prefix remains recognized, but is not an extension compatibility promise.

`fullOutput` displays plain output in a Detail page; `compact` shows the last
stdout line; `inline` shows the first line; `silent` displays no output. Inline
commands can declare `refreshTime` between 10 seconds and 30 days; automatic
refresh is limited to commands without arguments or required confirmation.
There is no ANSI terminal rendering.
Failures display status and the last stderr line. Esc cancels a running command.

## Permissions and limits

Every script runs under macOS Seatbelt (`sandbox-exec`), with network denied and
writes restricted to its private `script-storage/<id>` directory. The host clears
the inherited environment and supplies a fixed PATH, a private HOME/TMPDIR and
`XCAST_SCRIPT_STORAGE`. **Reads are broadly allowed.** There is no Node permission
layer, secret-file isolation or CPU/process-count quota. Scripts can execute
programs; commands that need additional macOS services can still be denied.

Reviewed scripts may opt into network or additional writable directories:

```sh
# @xcast.network true
# @xcast.writePaths ["/absolute/existing/output-directory"]
```

These permissions come from the script itself, without a separate permission
dialog. Review source and metadata before registering a folder. Network opt-in
includes local-network access. There are at most 16 extra writable directories.

Each run has a 10-second deadline and a combined stdout/stderr limit of 1 MiB.
Ordinary child processes are killed with their process group on completion,
timeout or cancellation. A script deliberately creating a new session can survive
group cleanup while retaining its inherited Seatbelt restrictions. Script files
are limited to 1 MiB; scans visit at most 4096 entries and recurse eight levels.
Scripts are local and never synchronized, and require no account.

The added argument, confirmation and refresh validation has script-level
regression tests. Native form, confirmation and automatic refresh acceptance
in a real window remain to be checked.
