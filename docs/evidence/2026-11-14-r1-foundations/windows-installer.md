# Windows installer upgrade preservation

The per-user installer stages the package executable in its destination directory
and replaces the installed file only after the copy and shortcut creation succeed.
If Windows refuses replacement, including because the executable is locked, the
existing executable is retained and the staged file is removed. The installer
does not stop a running application or touch its user data. Shortcut and executable
updates are separate operations; this is not a transaction across both files.

`scripts/acceptance/windows-installer.ps1` exercises a missing source, a locked
source, a locked installed executable, a normal upgrade and an upgrade while an
executable is running. It checks the executable hashes, staging cleanup and a user
data sentinel. The Windows desktop workflow runs this against the release build.

Native Windows execution remains unverified. An isolated GitHub-only validation
branch, `codex/r1-windows-installer-20261114` at `43d5349`, contains the installer,
fixture and Windows workflow step. GitHub refused to start the
[Windows job](https://github.com/qjx12388/xcast/actions/runs/43617514077/job/132515710099)
because recent payments failed or the spending limit needed increasing. No test
steps ran; this is neither a pass nor an installer failure. Rerun the workflow
after the account issue is resolved, or use a native Windows runner.

The user elected to leave this gate open for now. Continue other roadmap work;
do not interpret the blocked job as native Windows validation.

The development host has no PowerShell or Windows environment. These checks do
not establish clean-machine or interrupted power-loss recovery, signing, or
production distribution acceptance.
