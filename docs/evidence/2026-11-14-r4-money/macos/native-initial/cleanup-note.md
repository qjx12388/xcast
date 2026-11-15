# Initial acceptance run: assertions passed, cleanup failed

The 23 calculator cases and application-search guard completed, and `result.json`
was written. The harness then exited 1 during `TemporaryDirectory` cleanup with
`OSError: [Errno 66] Directory not empty` for its private `xcast-file-icons`
directory. The console traceback was returned by the execution tool and was not
saved to a file; this note records the observed failure, not a transcript.

The launcher can spawn an icon helper that outlives it and continues writing into
its isolated TMPDIR. No matching launcher or fixture process remained afterward;
the remaining unique temporary directory contained one icon PNG and was removed.
The original harness SHA-256 was
`e22403ff64ccb70f89e482c786ecf9eefa642b9476fdaf7e876b435daa50615f`.

The corrected harness starts the launcher and backdrop in private process groups
and stops their remaining children before removing test data. Final acceptance
is recorded separately in `../native/` and `../native-run.log`.
