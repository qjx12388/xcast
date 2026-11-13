# Varied synthetic library performance — 2026-11-11

This is a synthetic stress substitute, not a larger real library. The
deterministic fixture contains 10,000 entries across all nine entry kinds, title
lengths of 20–107 characters, and groups of four near-duplicate titles. The
generator refuses to replace an existing file and checks the count, kinds,
title variation and first near-duplicate group. It uses only synthetic paths.

```sh
python3 scripts/acceptance/varied-performance-fixture.py /tmp/xcast-varied-performance-20261111.sqlite
python3 scripts/acceptance/local-performance.py --gui \
  --binary target/release/bundle/XCast.app/Contents/MacOS/xcast-desktop \
  --build-profile release --source-db /tmp/xcast-varied-performance-20261111.sqlite \
  --entries 10000 --samples 10
```

The release app was the existing ad-hoc-signed artifact, SHA-256
`e36676b0891d24709c8d053f56ee93cf5a78309c48ed50e9cf5f551c7ad9f18b`;
`codesign --verify --deep --strict` passed. This predates the later file-picker
error-message edit and is not a newly built release. The machine was an Apple
M2 Max with 12 logical CPUs and 32 GiB RAM, running macOS 27.2.1.

| Measurement | Samples | Min | Median | P95 | Max |
| --- | ---: | ---: | ---: | ---: | ---: |
| Fresh process to accessible input | 10 | 281.62 ms | 288.69 ms | 316.54 ms | 316.54 ms |
| AX input set to expected result visible | 20 | 119.46 ms | 143.41 ms | 164.91 ms | 173.15 ms |

The machine-readable summary and per-kind counts are in
[gui-measurements.json](gui-measurements.json). All 10,000 source entries and
both measurement probes remained after the run; background application
indexing brought the total to 10,149 entries. The source database is read-only
sampled into a temporary isolated store. Each GUI process was fresh, but OS
caches were not cleared; timings include AX automation overhead, not physical
keyboard latency. Clipboard watching, `osascript`, and IP networking were
disabled during measurement.

The existing GUI harness searches for two unique synthetic probe titles. The
near-duplicate entries therefore load the search corpus, but the run does not
establish their relative ranking, and is not a general ranking benchmark.
Current `Store::search` uses string matching and Jaro-Winkler scoring rather
than SQLite FTS. These observations do not establish real-user large-library
performance or a performance target.
