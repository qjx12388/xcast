# Local macOS performance measurements — 2026-11-14

The current `target/release/xcast-desktop` was built with the release profile on
macOS 27.2.1 (26B131), arm64, Apple M2 Max, 12 logical CPUs and 32 GiB RAM.
Its SHA-256 was `dce7aeb290d65783f01c1e89af5185b9514de33126e5a107f46ee5ab064638b1`
before and after measurement. The sequential comparison used the older ad-hoc
signed `target/release/bundle/XCast.app/Contents/MacOS/xcast-desktop` (built
November 14 at 04:16), SHA-256
`4cdbf24a4d485d348e5a0fa56de88e2fd1a9a286a2aa863372e0bcb5e8eb0c4a`.
The binaries differ, including in their bundle/signature context.

The following commands generated an isolated, deterministic synthetic fixture
and then measured 20 freshly launched GUI processes and 40 searches per binary:

```sh
python3 scripts/acceptance/varied-performance-fixture.py /tmp/varied.sqlite --entries 10000
python3 scripts/acceptance/local-performance.py --gui --binary target/release/xcast-desktop \
  --source-db /tmp/varied.sqlite --entries 10000 --samples 20 --build-profile release
python3 scripts/acceptance/local-performance.py --gui \
  --binary target/release/bundle/XCast.app/Contents/MacOS/xcast-desktop \
  --source-db /tmp/varied.sqlite --entries 10000 --samples 20 --build-profile release
```

The fixture has 10,000 synthetic records across nine kinds, including similar
names of varying length. Each run samples those records into a temporary database
and adds two unique search probes. All 10,000 sampled records and both probes
remained after each run; background app indexing brought the total to 10,161.
The current build's complete summary is in [performance.json](performance.json).

| Binary and measurement | Median | P95 | Maximum |
| --- | ---: | ---: | ---: |
| Current: process start to accessible input | 1,108.94 ms | 1,154.34 ms | 1,162.22 ms |
| Current: AX input set to expected result | 178.64 ms | 194.07 ms | 202.26 ms |
| Older bundle: process start to accessible input | 1,153.81 ms | 1,286.15 ms | 2,758.18 ms |
| Older bundle: AX input set to expected result | 176.17 ms | 200.94 ms | 203.62 ms |

A preliminary run of the current source before the final async-refresh call-site
changes had startup median 1,102.96 ms, P95 1,130.32 ms, and search median
180.08 ms, P95 197.32 ms. Its binary hash was
`fa6419b3d72819e1a884f4b78284966d959f9bc98e18b05c41d744f203ec9313`.
The November 11 recorded varied-fixture run reported startup median 302.74 ms,
P95 325.09 ms and search median 158.87 ms, P95 239.72 ms. That exact binary is
no longer available locally, so these observations do not identify whether the
startup difference comes from code, environment, machine load, or measurement
conditions. During the final and bundle comparison the one-minute system load
average fell from 8.32 to 6.38; no causal conclusion follows from that alone.

The GUI process starts under `sandbox-exec` with IP networking and
`/usr/bin/osascript` execution denied, and clipboard watching disabled. This
prevents selected-text capture in the measurement; normal startup can have
different costs. Time to input includes process creation, XCast startup, and
AX polling. Search timing includes accessibility automation overhead. OS caches
were retained, not cleared between processes. These timings do not measure
physical keyboard input, warm launcher activation, production-signed packaging,
Windows/Linux, or human assistive technology use. No numeric release budget has
been established or demonstrated; the R1 performance gate remains open.
