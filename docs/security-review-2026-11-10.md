# Extension, Script Command and Store security review — 2026-11-10

This is a source review with targeted local regression tests by the implementation
agent. It is not an independent penetration test, a sandbox certification or an
approval of third-party extension code. The delivery target is the local macOS
development bundle and local Docker registry. No account is required for local
commands, extensions or Store browsing/installing.

## Scope and threat model

Treat an extension's JavaScript, manifest, stdout protocol, host requests and
package archive as attacker-controlled. Treat registered scripts and their
metadata as code the user chooses to trust. The registry transport and archive
may be hostile; the configured Ed25519 public key and the local host application
are trusted. A compromised registry signing key, compromised macOS account,
modified host/Node installation and OS vulnerabilities are outside this review.

Reviewed entry points:

- `crates/xcast-desktop/src/extension.rs`: worker launch, Node/Seatbelt policy,
  protocol origin, environment, host dispatch, native approvals and file grants.
- `extension_process.rs`, `extension_http.rs`, `extension_sql.rs`: execution,
  cancellation, output/resource limits, redirects, database grants/authorizer.
- `oauth.rs`, `deeplink.rs` and launcher dispatch in `main.rs`: callback binding,
  single use, native external-launch confirmation and registered identity lookup.
- `script_commands.rs`: root/executable checks, metadata, Seatbelt, argv,
  environment, deadlines and descendant cleanup.
- `extension_store.rs`, core Store manifest/archive code, server registry routes
  and `extensions/bridge/worker.mjs`: signatures, extraction, installation
  recovery, publication ownership, import hooks and protocol handling.

## Confirmed findings and fixes

| Finding | Effect before the fix | Implemented control and regression |
| --- | --- | --- |
| High: unbounded asynchronous host work/session creation (CWE-400) | A hostile worker could accumulate host threads; repeated commands could start unrestricted worker sessions. | 32 outstanding asynchronous host tasks per session; 16 worker sessions per desktop process, released by RAII. `asynchronous_host_operations_have_a_session_limit`, `extension_sessions_are_bounded_and_slots_released`. |
| High: a worker that stops reading stdin blocks host writes/shutdown (CWE-400) | A full pipe could hold the broker indefinitely, including shutdown. | Nonblocking stdin with a one-second total deadline for a complete protocol write. `worker_that_stops_reading_cannot_block_host_writes` fills the pipe and checks both ordinary writes and close. |
| High: escaped descendants hold process-broker pipes open (CWE-400) | Parent exit, cancellation or timeout could still leave reader/writer joins waiting for descendant EOF. | Nonblocking stdin/stdout/stderr, completion flag, bounded output readers and writer shutdown; terminate on overflow without waiting for the configured deadline. `detached_pipe_holders_do_not_hold_broker_threads`, `oversized_output_terminates_without_waiting_for_timeout`. |
| Medium: process registry identity/cancellation race (CWE-362) | Duplicate active IDs could replace tracking; cancellation arriving before start could be missed. | Reject duplicate IDs and starts after session closure; consume pending cancellation under the same registry lock as insertion. `registry_rejects_duplicate_and_closed_starts`, `cancel_before_start_is_consumed_atomically`. |
| High: Launch Services bypasses worker execution restrictions (CWE-863) | An extension could open applications, local files or custom URL handlers as the host user without execution approval. | Native approval for every non-web target or explicitly selected application; only default-handler HTTP(S) URLs without embedded credentials bypass the prompt. `launch_services_requires_approval_except_default_web_urls`. |
| High: arbitrary host-side Trash requests lack approval (CWE-862) | An extension could move user files outside its storage to Trash. | Validate the entire path list before a native, invocation-scoped confirmation; display file URLs without losing non-UTF-8 bytes, reject oversized approval details, and leave files intact on rejection/error. `trash_approval_identifies_extension_paths_and_rejects_truncation`, `trash_moves_a_file_out_of_its_original_location`. |

These limits constrain host bookkeeping and pipe waits. Outstanding task limits
are per live session; work already running can finish after that session closes.
They do not impose an OS
CPU, memory or process-count quota, and do not guarantee termination of descendants
that create a new session. The session cap is per host process, not machine-wide.

## Verified controls and actual permission boundary

### Extension workers and host APIs

Workers run through `sandbox-exec` with default deny, broad file reads,
process execution and Mach lookup allowed, network denied, and writes allowed
under extension storage. Node's permission model further limits reads to the
extension, bridge and storage, writes to storage, and denies ungranted child
process/native-addon capabilities. The inherited environment is cleared.
**This combination is not a complete OS sandbox guarantee or secret-file
isolation if Node restrictions are bypassed.**

Worker protocol lines are bounded to 1 MiB and delivered through a bounded
channel. Worker stdout cannot impersonate trusted host-completion messages or
create native file-picker grants. The bridge remains part of the trusted host
interface; extensions can request every exposed host API.

- Process/AppleScript requests require a native approval for each invocation.
  Relevant execution details must fit the 4 KiB approval boundary or the request
  is rejected. Approved processes run as the macOS user, outside the worker's
  Node/Seatbelt restrictions. Arguments, shell choice, environment and working
  directory are execution authority, not inert display data. Default process
  timeout is 10 seconds, positive timeouts cap at 120 seconds, and an explicit
  zero disables that deadline. Each stdout/stderr stream is capped at 2 MiB.
- HTTP/HTTPS is host-mediated, including private and loopback networks, without
  a per-domain prompt. Redirect targets are revalidated; requests are cancelable,
  use connect/total timeouts and cap response bodies at 2 MiB. This capability can
  access local services; transport bounds do not prevent data exfiltration.
- Default-handler HTTP(S) opens without embedded credentials need no confirmation.
  Local files, applications, custom URL handlers and an explicit application
  require native execution approval. Trash requires a separate destructive
  confirmation listing the paths. Files may change after confirmation; an
  approved multi-file Trash operation can partially succeed before an OS error.
- Clipboard, browser-data and window APIs expose their documented data/actions
  without the process approval dialog. macOS permissions still apply where
  required. Installing an extension means trusting its use of those APIs.
- File reads outside worker roots require exact canonical paths selected through
  the native picker; the host caps a read at 16 MiB. Worker messages cannot mint
  grants. Paths are not a lasting promise that file contents cannot change.
- SQL access requires a per-session native path/device/inode approval and a
  post-dialog identity recheck. Readonly connections and an authorizer reject
  writes, ATTACH and extension loading, with row/size/time limits. Approval
  permits reading that database's contents; it is not field-level redaction.
- OAuth tokens are scoped to the extension in Keychain; cancellation/revocation
  clears session state. Redirect route, state and any registered package binding
  must match before a callback is consumed. The local callback socket has 0600
  permissions and bounded input/timeouts. External command deeplinks resolve a
  unique registered identity, never an arbitrary filesystem path, and require a
  native “Run command from link?” confirmation.

### Script Commands

[Script Commands](script-commands.md) are local trusted source, not Store-isolated
JavaScript. Root/symlink and executable/shebang checks apply; arguments use separate
argv entries. The host clears inherited environment, supplies private HOME/TMPDIR
and storage, and applies Seatbelt with broad reads. Network is denied and writes
are storage-only by default. The script itself can declare network access and up
to 16 extra writable directories **without another approval dialog**. Review source
and metadata before registration, including changes after registration.

Runs have a 10-second deadline and 1 MiB combined stdout/stderr limit. Normal
process-group descendants are killed on completion, timeout or cancellation.
Escaped sessions may survive while retaining inherited Seatbelt restrictions.
There is no CPU/process-count quota and no protection against reading secrets
available under the broad read policy.

### Store client, archive and registry

The [registry](extension-registry.md) uses a pinned Ed25519 public key; the client
verifies signatures over exact response bytes before trusting catalog metadata.
Catalogs expire after 24 hours, with five minutes of future clock skew allowed.
HTTPS is required except for loopback HTTP; redirects are refused. Downloads must
match signed length and SHA-256, then pass guarded extraction and manifest/command
validation. Archive limits are 64 MiB compressed, 256 MiB file contents, 264 MiB
decoded tar data and 4,096 visible entries. Traversal, links and special files are
rejected. No package code runs during extraction.

Per-package locks exclude active workers from managed mutation. Journal/staging
and rollback restore interrupted or failed updates; saved extension data survives
removal. Downgrades of installed packages are rejected. Recovery covers process
interruption, **not power-loss durability**: there is no fsync durability contract.

Publishing requires authentication and slug ownership; immutable increasing
SemVer versions are enforced under a transaction and row lock. Two concurrent
uploads and bounded archives limit upload work. Anonymous catalog/download access
preserves account-free local use. Catalog signatures authenticate registry
metadata, **not code safety**. A valid older catalog can be replayed within the
freshness window. The single catalog can outgrow the client's 4 MiB bound;
pagination is still needed before that scale.

## Validation and remaining work

The recorded workspace run passed **239 tests** (43 core, 191 desktop, 5 server);
the unchanged JavaScript bridge passed **250 tests**. Targeted regressions above
cover the fixed findings, alongside existing tests for protocol spoofing, grants,
approval truncation, SQL restrictions, HTTP cancellation/redirects, catalog
signature/timestamp validation, extraction and interrupted-update recovery.
Sanitized logs are retained in
[release evidence](evidence/2026-11-10-release-checks/README.md). The development
bundle was rebuilt and passed its ad-hoc signature check.

No unpatched confirmed bypass was established by this review. This does not
establish that no bypass exists. An independent hostile-extension penetration
test, CPU/memory quotas, complete escaped-descendant containment, OS/Node-version
coverage, signing-key compromise response and production/clean-Mac distribution
remain unaccepted. Local service acceptance does not establish internet-facing
operational security. Users must trust extension publishers, registered scripts
and approved host execution.
