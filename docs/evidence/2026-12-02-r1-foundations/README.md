# R1 actionable foundations — 2026-12-02

This slice delivers locally buildable R1 foundations for `xcast-launcher` and
`xcast-core` performance baselines: a searchable `Ctrl+K` / `Cmd+K` Action Panel,
per-profile `lifecycle.json` close-to-background and login autostart management,
optional Linux `StatusNotifierItem` / Windows `Shell_NotifyIconW` system tray
integration, `xcast-launcher lifecycle` CLI subcommands, four-language UI
translations, and deterministic 10,000-entry `xcast-core` release budgets plus
warm-activation and memory/CPU instrumentation in the macOS AX harness.

## Host and build environment

- Host: macOS `27.2.1` (`arm64`, Apple M2 Max, 32 GiB RAM)
- `gpui v0.2.2` note: Xcode's `MetalToolchain` component is uninstalled on this
  host, so local `xcast-launcher` desktop builds/tests used
  `--features gpui/runtime_shaders` without modifying `Cargo.toml` or `Cargo.lock`.
- `git diff Cargo.lock` is empty.

## Checks and observed results

| Check | Command | Result |
| --- | --- | --- |
| Core tests | `cargo test --locked -p xcast-core --all-features --quiet` | 262 unit + 9 integration tests passed |
| Launcher library tests | `cargo test --locked -p xcast-launcher --no-default-features --quiet` | 36 passed |
| Launcher desktop tests | `cargo test --locked -p xcast-launcher --features gpui/runtime_shaders --quiet` | 36 lib + 66 binary = 102 passed |
| Launcher clippy (no-desktop) | `cargo clippy --locked -p xcast-launcher --no-deps --no-default-features --all-targets -- -D warnings` | 0 warnings, 0 errors |
| Launcher clippy (desktop) | `cargo clippy --locked -p xcast-launcher --no-deps --all-targets --features gpui/runtime_shaders -- -D warnings` | 0 warnings, 0 errors |
| Translation JSON | `python3 -m json.tool crates/xcast-desktop/locales/messages.json >/dev/null` | Exit 0 |
| GUI perf script compile | `python3 -m py_compile scripts/acceptance/local-performance.py` | Exit 0 |
| AX perf Swift compile | `swiftc scripts/acceptance/performance-ax.swift -o /tmp/xcast-perf-ax-check && rm -f /tmp/xcast-perf-ax-check` | Exit 0 |
| Lifecycle CLI smoke | `XCAST_DATA_DIR="$tmp" target/debug/xcast-launcher lifecycle status \| background-close off \| status \| background-close on` | Exit 0; JSON toggles persisted |

Note: running `cargo clippy` without `--no-deps` triggers 12 pre-existing lint
errors inside `crates/xcast-core` (`arguments.rs`, `calculator_*.rs`), which were
left untouched in this slice.

## Core 10,000-entry release baseline and budgets

Command:

```sh
cargo run --release --locked -p xcast-core --example perf_budget -- \
  --entries 10000 --rounds 50 --check-budget > docs/evidence/2026-12-02-r1-foundations/core-perf.json
```

Recorded in [core-perf.json](core-perf.json) (`entries = 10000`, `index_rounds = 5`,
`rounds = 50`, `queries_per_round = 8`, `passed = true`):

| Metric | Min | Median | P95 | Max | Budget P95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| `index_build_ms` | 19.274 ms | 21.662 ms | 33.063 ms | 33.063 ms | 100.0 ms |
| `search_ms` (all 8 classes) | 3.134 ms | 16.175 ms | 27.055 ms | 28.741 ms | 45.0 ms |

Per-query P95 (`search_ms`):
- `Orchard project 00000` (exact): `28.294 ms`
- `Satelite` (typo): `19.739 ms`
- `definitely-unmatched-query-99999` (unmatched): `18.914 ms`
- `Harbor draft` (multi-token): `17.514 ms`
- `weixin` (pinyin): `16.020 ms`
- `Telesc` (prefix): `14.304 ms`
- `= 128 km to mi` (calculator/unit): `10.723 ms`
- `wx` (initials): `3.516 ms`

`scripts/acceptance/performance-ax.swift` and `scripts/acceptance/local-performance.py`
now add 3x warm-activation measurement, `/bin/ps` RSS/CPU sampling, and
`--check-budget` thresholds (cold startup P95 ≤ 1500 ms, warm activation P95 ≤ 250 ms,
AX search P95 ≤ 250 ms, peak RSS ≤ 512 MiB). Live macOS GUI AX execution was not
run in this session.

## Remaining gates

- Native Windows compilation and runtime verification of `Shell_NotifyIconW`
  tray and PowerShell Startup `.lnk` autostart (blocked by GitHub Actions billing).
- Live Linux desktop session check of `StatusNotifierItem` tray + `.config/autostart`
  and Wayland global shortcuts/window raising.
- Live macOS GUI AX run of `local-performance.py --gui --check-budget`,
  clean-machine install/upgrade/recovery, signing/notarization, physical keyboard/IME
  and human accessibility testing.
