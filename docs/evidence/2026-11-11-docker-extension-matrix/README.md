# Docker extension matrix — 2026-11-11

Executed `python3 scripts/acceptance/docker-matrix.py` on macOS against Docker
Engine 29.8.2. [result.json](result.json) is the final run's assertion output;
all six checks passed on each of two runs. The test creates unique images, runtime IDs and data under
an isolated temporary directory, and verifies that its labelled containers and
volumes are gone after cleanup. The final runner terminates and reaps its own unfinished child processes before
container cleanup on failure. The successful run recorded the labelled-resource
cleanup checks in the result file.

The harness compiles the actual `container_runtime.rs`, `remote_extensions.rs`,
and `remote_files.rs` sources into a temporary Cargo project; clipboard and path
encoding are minimal stubs that are not invoked by these checks. A Node HTTP
fixture runs in real Docker containers, and the host module uses its real HTTP
session, control allow-list, host-call handling, and Docker CLI lifecycle paths.
It uses no native window or synthesized keyboard events.

- All seven controls (`toast_action`, `link`, `metadata_link`, `pop`, `load_more`,
  `dropdown`, `focus`) were separately observed by the container. Five host
  requests (`sql_query`, `http_fetch`, `ai_ask`, `apple_script`,
  `oauth_authorize`) each returned `ok: false` and `host operation is not
  permitted` to the container. This tests transport and dispatch, not the visual
  behavior of native UI controls or an exhaustive adversarial security audit.
- Port 0 and installation over a runtime with a different image were rejected.
  A working image with `/bin/sh` removed was installed and upgraded. Snapshot
  creation failed at the actual `/bin/sh` entrypoint; the original container
  was running again with its original image and a volume marker intact. This
  does not independently test an image with `/bin/sh` but without `cp -a`.
- A separate process held the runtime's actual flock while install, upgrade,
  and rollback were started concurrently; all three were observed waiting. The
  lock was released, all calls completed with an accepted success or a
  state-dependent no-rollback error, and the owned container remained running.
  This is one scheduling interleaving, not proof against every crash or race.

No extension-facing behavior changed. Independent external security testing
remains pending.
