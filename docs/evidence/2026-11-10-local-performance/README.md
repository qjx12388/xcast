# Local CLI performance sample — 2026-11-10

After `cargo build -p xcast-desktop`, the following command used an isolated
synthetic library and the debug binary:

```sh
python3 scripts/acceptance/local-performance.py --entries 10000 --samples 20
```

Environment: macOS 27.2.1, arm64, 12 logical CPUs. The initial empty-store CLI
startup took 2,735.18 ms. For 20 separate CLI processes opening the populated
store and performing a search, the minimum was 112.09 ms, median 113.07 ms,
95th percentile 117.18 ms and maximum 120.64 ms.

This is a single local run, not a release-build benchmark or a comparison with
Raycast. It includes process startup and store opening, does not measure native
GUI startup or in-process typing latency, and does not clear operating-system
caches between samples. No performance target is implied by these numbers.

## Native GUI sample

The signed debug app bundle was measured with an isolated synthetic library:

```sh
python3 scripts/acceptance/local-performance.py --gui --entries 10000 --samples 10
```

The executable SHA-256 was `ade81682a4c900a94f287d8dcaa1a40b6ac205b0a780df6a65be5f260c486b0f`.
The machine had an Apple M2 Max, 12 logical CPUs and 32 GiB RAM, running
macOS 27.2.1. The fixture retained all 10,000 synthetic application and file
entries; background application indexing brought the isolated store to 10,147
entries by the end of the run.

| Measurement | Samples | Min | Median | P95 | Max |
| --- | ---: | ---: | ---: | ---: | ---: |
| Fresh process to accessible input | 10 | 314.01 ms | 326.25 ms | 348.17 ms | 348.17 ms |
| AX input set to expected result visible | 20 | 190.84 ms | 254.78 ms | 277.52 ms | 278.55 ms |

Raw observations and environment details are in [gui-measurements.json](gui-measurements.json).
The operating system caches were not cleared between fresh processes. Timings
include accessibility automation and observation overhead, and do not measure
physical keyboard latency. Clipboard monitoring, `osascript` and IP networking
were disabled during this run, so those background functions are not covered.
The synthetic fixture and local application index do not represent a typical
user library; this is a single debug-build run, not a Raycast comparison.
