# Bounded flaky-test reproduction — 2026-11-11

Investigated the previously reported sync-lock reacquisition and OAuth sandbox
channel timeouts. This is a bounded local reproduction, not proof that either
historical failure is repaired or impossible.

## Prior evidence and limits

Read all 28 `2026-11-10-upgrade-timeout/attempt-*.json` records, their stage
JSONL and debug/counter records, and
`2026-11-10-expansion-timeout/final-validation.json` before running tests.
Upgrade attempts mixed successful ~67-second copies, native automation errors
and stale AX status; attempt 25/27/28 established a narrower semantic-publication
problem. These timings concern a different pipeline and do not establish either
test flake's cause. Reuse the exact-command, explicit-timeout, per-attempt log
methodology; avoid treating a passing retry as a diagnosis.

## Commands and bounded phases

- A1: ten consecutive `cargo test --workspace` invocations, default test
  parallelism, bounded to ten runs / 30 minutes. All ten passed: 49 core,
  237 desktop, 5 server tests each. Some A1 runs overlapped Docker harness
  preparation/acceptance, as allowed by the plan; no load-generating decoy ran.
- Initial control: `cargo test --workspace -- --test-threads=1` passed all
  291 tests. Its tail overlapped the first contention burst, so a separate
  uncontended serial control is run after contention below.
- A2: at most five bursts, each starting three concurrent
  `cargo test --workspace` invocations through Python `subprocess.run`, each
  with a 180-second timeout. One is labelled target and two decoys; all three
  results are inspected for either named failure. `sysctl -n hw.ncpu` was 12;
  two decoys are below the plan's `ncpu - 2` cap of ten. Stop after the first
  named-flake reproduction or five bursts. No Docker acceptance or GUI
  performance measurement overlaps A2. Detailed commands, roles, elapsed times
  and logs are in the JSON records.

## Additional reproduced test-fixture race

Contention exposed `container_runtime::tests::verify_respects_total_budget_when_catalog_body_stalls`:
its accepted socket's first read failed immediately with macOS `WouldBlock`,
then the test panicked when joining the server. This is a separate observed
failure, not evidence about sync flock or OAuth.

The listener is intentionally nonblocking to bound accept. On this macOS its
accepted socket inherits that flag; setting a read timeout alone does not
change it. [accepted-socket-probe.rs](accepted-socket-probe.rs) creates that
situation with a connected client that has not sent data: the first read returns
`WouldBlock` immediately (0.002 ms), despite a 300 ms read timeout. After
`set_nonblocking(false)`, the same socket receives a delayed byte successfully.
Reproduce with:

```sh
rustc --edition 2021 docs/evidence/2026-11-11-flaky-test-repro/accepted-socket-probe.rs -o /tmp/xcast-accepted-socket-probe
/tmp/xcast-accepted-socket-probe
```

The test-only correction restores blocking mode on the accepted socket before
its existing three-second read timeout. Production readiness deadlines and
locking/worker code are unchanged.

## Results and remaining limits

[parallel-results.json](parallel-results.json) records the ten passing A1 runs;
[serial-results.json](serial-results.json) records the initial serial control.
[contention-results.json](contention-results.json) records all five A2 bursts
and all fifteen invocations: five passed and ten failed, none timed out.
Neither original named flake reproduced in any invocation. No speculative
change was made to `sync.rs` or the OAuth sandbox worker.
Archived logs have trailing spaces and terminal blank lines normalized; test
messages and results are retained, including the interrupted final log.

All ten A2 failures included the catalog-body-stall test. The first failed on
the accepted socket's immediate read; later failures reached the listener's
three-second accept deadline without a connection. Under contention, startup
can consume the caller's 600 ms verification budget before catalog connection.
The blocking-mode correction addresses only the confirmed immediate-read race;
the remaining load-sensitive fixture timing has not been repaired or retested
under contention. Do not read the final ordinary runs as a clean stress result.

Burst 4, worker 2 additionally failed
`extension::tests::oauth_callback_checks_state_and_returns_code` because
`18443` was already in use by another test process. This fixed-port collision
is distinct from the historical sandbox-channel timeout and remains a limit
of simultaneously running multiple workspace test binaries.

[post-fix-results.json](post-fix-results.json) preserves the final commands:

- `cargo build -p xcast-desktop`: passed.
- Exact catalog-body-stall test: passed (one test).
- `cargo test -p xcast-desktop`: passed (237 tests).
- `cargo test --workspace -- --test-threads=1`: passed without contention
  (49 core + 237 desktop + 5 server = 291 tests, 48.405 seconds).

The first final serial invocation was interrupted before completion; its
partial `final-4.log` is retained and is not counted as a pass. `final-5.log`
is the completed uncontended serial control. The socket probe also passed.
The only source-file edits in this plan are the picker error handling
and the test socket mode. A scoped formatting check of `main.rs` exposed
extensive pre-existing formatting differences; these were preserved rather
than applying a broad formatter to unrelated work. Whitespace checks passed
on the resulting changes. There is no claim that either historical flake is
fixed or that all concurrent test fixtures are now isolated.
