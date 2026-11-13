# Recovered Bridge failure

The original failing run was on 2026-11-06 at approximately 08:51 UTC. The
retained session tool outputs identify `bridge-final.log` with 250 tests,
249 passing and one failing, and name test 235:
`FilePicker focus and blur expose binary paths as Buffer`.
Only the relevant tool-output excerpts are retained here, not the session
transcript: [summary](original-summary.log), [failure](original-failure.log).
The session also retained the exact two-line test correction and its subsequent
250/250 result. The correction is already in the working source.

## Cause

`ViewSession.start()` focuses the first field, so the FilePicker's first focus
event contains an empty array. Setting its file value does not focus it again.
Calling `focus('files')` on the already focused field is intentionally a no-op.
The old test compared that startup focus event to a Buffer selected afterward.
Its blur event already contained the correct six-byte path, including `0xff`.

The existing correction moves focus to `other`, clears startup events, then
focuses and blurs `files`. Both callbacks consequently observe the selected
Buffer. This is a test-sequence mismatch with initial autofocus, not a random
Bridge connection failure.

## Falsifiable checks

1. Initial autofocus: replaying the old steps should yield an empty first focus
   event, while changing only the focus steps should pass. Confirmed.
2. Shared state from prior tests: running only this test should remove the
   failure if that were necessary. The old test fails in isolation, ruling out
   prior tests as a necessary cause of this failure.
3. Binary-path conversion: if bytes were lost, blur and a fresh focus should
   also lack the path. The old blur preserves it, and the corrected test asserts
   both callbacks receive the exact Buffer.

## Repeatable replay

From the repository root:

```sh
python3 docs/evidence/2026-11-10-bridge-recovered/reproduce.py
```

The script copies the current worker test into temporary sibling files, restores
only the historical test steps for the failing variant, runs each variant in
its own process and removes both files. It asserts exit 1 and the empty-array
versus Buffer difference for the historical variant, then exit 0 for current
source. Working source is never mutated. The two-line historical delta is in
[historical-repro.patch](historical-repro.patch).

Observed on Node v22.17.1: historical 0/1, current 1/1. See
[red replay](historical-repro.log), [green replay](current-repro.log).
`npm test` in `extensions/bridge` passed 250/250; the complete output is in
[full-suite.log](full-suite.log).

No production Bridge code was changed. This resolves the recorded 249/250
failure specifically; it does not certify that every future Bridge failure has
the same cause. Full-log capture remains available for future failures.
