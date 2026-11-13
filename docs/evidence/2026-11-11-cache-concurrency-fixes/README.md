# Sparkle cache and concurrent test remediation — 2026-11-11

This follow-up fixes the confirmed cache, catalog-fixture and OAuth callback
issues from the [earlier reproduction](../2026-11-11-flaky-test-repro/README.md).
It does not establish a cause for the historical sync-lock or sandbox channel
failures that the earlier work could not reproduce.

## Changes and regression signals

- **Sparkle:** cache only the upstream archive. On every call, copy the archive
  into a private directory, verify the pinned SHA-256, then extract that same
  snapshot. Never reuse the old extracted cache. Publish downloaded archives by
  atomic replacement, including when a dangling symlink occupies the cache path.
  Parallel callers have independent extraction directories. Bundle and native
  acceptance callers clean up their returned directory; the manual feed guide
  documents that responsibility. Corrupt cached archives fail closed and must
  be removed before retrying a download.
- **Catalog test:** replace repeated Python fake-Docker startups with a tiny
  shell status fixture. Retain production's shared Docker/HTTP deadline. The
  test gives verification two seconds and requires return within four seconds,
  while the server withholds the response body for up to five seconds unless
  explicitly released after verification returns. The server must receive the
  request, so an early Docker startup failure cannot masquerade as a successful
  HTTP timeout regression. The separate slow-Docker deadline test is retained.
- **OAuth:** move callback delivery testing to the private callback loop using
  a prebound ephemeral listener and unique state. Remove the fixed-port test
  and its process-wide environment changes. Production still validates PKCE
  and its registered `http://127.0.0.1:18443/callback` redirect. Accepted sockets
  explicitly return to blocking mode on macOS, with two-second read/write
  timeouts. Consume the complete CRLF-terminated header block within a 16 KiB
  bound before replying; otherwise unread header fragments can reset the
  connection when it closes. The regression delays request bytes after connect,
  splits the request line from headers, requires no premature response, rejects
  wrong state, and then delivers the valid code.

The offline Sparkle regression uses the actual downloader in a disposable
project. Only that copy substitutes a fixture digest and fake `curl`; production
has no digest override. Before the fix,
`python3 scripts/acceptance/test-sparkle-cache.py` failed with
`AssertionError: poisoned extracted cache reused`. After the fix it verifies
poison rejection, cache reuse, isolated warm/cold concurrency, archive/download
corruption rejection, dangling-symlink publication and failure cleanup.

Temporarily removing the accepted-socket blocking fix made the focused OAuth
test fail with `HTTP/1.1 400 Bad Request`; see
[the red log](oauth-without-blocking-fix.log). The first complete concurrent
sweep passed 14/15 workspace runs but exposed one OAuth connection reset in
[burst 4, worker 3](before-header-fix/concurrent-4-3.log). The split-header
regression then deterministically failed with
`callback replied before complete HTTP headers: Ok(1)` before header draining
was implemented; see [the red log](oauth-without-header-fix.log).
[The initial sweep](before-header-fix/results.json) is preserved separately.

## Repeatable validation

From the checkout, run:

```sh
python3 docs/evidence/2026-11-11-cache-concurrency-fixes/run-checks.py
```

This runs the offline Sparkle checks, both shell syntax checks, the desktop
build, all OAuth tests, both catalog-budget tests, one ordinary workspace test,
and five bursts of three simultaneous `cargo test --workspace` processes.
Cargo may serialize compilation; the test binaries overlap. Each workspace
run contains 49 core, 237 desktop and 5 server tests (291 total). The moved
OAuth test leaves the desktop test count unchanged. Full output and exit codes
are in [results.json](results.json) and its matching logs. The runner overwrites
final validation logs when rerun; copy them first to preserve a past run.

Python syntax and `git diff --check` were also checked. Existing Rust/Objective-C
macro cfg/deprecation warnings and React test-renderer warnings remain.

## Integration limits

An attempted real pinned upstream download received no archive bytes for about
two minutes and was explicitly stopped with SIGTERM (exit 143). The staging
directory was cleaned. [The download log](sparkle-upstream.log) is retained;
it is not a successful upstream-download or framework-signature check. The
archive-cache tests use offline fixture bytes. Production signing/notarization,
a newly bundled Sparkle install/relaunch, and live provider consent were not
rerun. The registered production OAuth port can still be unavailable if another
process owns it; the fix removes competition between test processes, not the
provider's fixed redirect requirement. Local use still needs no account.

Logs have trailing whitespace removed and carriage-return progress updates
normalized to lines; errors and test verdicts are unchanged. No commit, push or
deployment was performed, and the pre-existing extracted Sparkle cache was
left untouched.
