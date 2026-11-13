# Accessibility snapshot JSON parsing microbenchmark

This independent microbenchmark measures part of `xcast_ax_update`, not the
end-to-end periodic accessibility update. It calls the actual Objective-C
function with synthetic JSON and no initialized `NSApplication` or window. The
function parses the JSON, finds no window, and returns; it does not measure
snapshot comparison, accessibility node publication, Rust scene hashing,
node construction, JSON serialization, layout, or an extension process. No
user data is read. It does not create or interact with a GUI window.

Run from the repository root on macOS with Xcode command-line tools:

```sh
xcrun clang -O2 -fno-objc-arc -isysroot "$(xcrun --sdk macosx --show-sdk-path)" \
  -framework AppKit -framework Foundation \
  docs/evidence/2026-11-10-upgrade-timeout/snapshot-parse-benchmark.m \
  -o /tmp/xcast-ax-parse-bench
/tmp/xcast-ax-parse-bench
```

The run on 2026-11-11 used macOS 27.2.1, Apple M2 Max, 12 logical CPUs and
32 GiB memory. Each input was warmed once and measured 30 times. Byte counts
refer to the synthetic UTF-8 JSON; timings are arithmetic means, in
milliseconds per call:

| Synthetic nodes | JSON bytes | Iterations | Mean parse and no-window return |
| ---: | ---: | ---: | ---: |
| 100 | 19,861 | 30 | 0.126 ms |
| 1,000 | 198,961 | 30 | 1.267 ms |
| 10,000 | 1,998,961 | 30 | 13.208 ms |

The 10,000-node mean is about 8.8% of a 150 ms interval for this one stage.
That ratio is not CPU usage or the latency of a complete update. Data shape,
machine load and build settings affect results; other agents were working
concurrently. These synthetic sizes are not claimed to represent real user
extensions, and this single run does not establish whether a user sees stalls.
