# Bridge intermittent test investigation

The original 249/250 failure is now identified. Although the temporary log had
been lost, the 2026-11-06 session transcript retained its summary, failure excerpt
and subsequent test correction. See the [recovered evidence](2026-11-10-bridge-recovered/README.md).

The failing test was `FilePicker focus and blur expose binary paths as Buffer`.
`ViewSession.start()` automatically focuses the first field before a file has
been selected, producing a focus event with `value: []`. After setting the file,
the old test focused that same field again. Since it was already focused, this
did not emit another focus event. The assertion mistakenly compared the initial
empty-value event with the subsequently selected binary path.

The existing test correction first moves focus away and clears the startup
events, then verifies a fresh focus/blur pair. Replaying the recovered old test
in isolation reproduces the same failure; the current test passes. The full
Bridge suite also passes 250/250. This establishes a test-sequence mismatch,
not an unexplained intermittent transport or binary-path conversion failure.
No production Bridge code was changed during this investigation.

On macOS 27.2.1 (26B131), Node v22.17.1 and npm 10.9.2, three rounds of four
concurrent `npm test` processes each completed with 250/250 tests passing. The
individual, complete logs were retained in the local temporary directory
`xcast-bridge-capture-5yatcib5`. These earlier reruns alone did not establish the
cause; the recovered failure and red/green replay above do.

For future captures run `python3 scripts/acceptance/bridge-test-capture.py
--rounds 3 --jobs 4`. The tool prints its temporary log directory, records each
full output and result, and terminates timed-out process groups. The timeout
cleanup has a self-test: `python3 -m unittest scripts/acceptance/test_bridge_capture.py`.
