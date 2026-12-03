#!/usr/bin/env python3
"""Measure performance with an isolated synthetic or read-only sampled library."""
import argparse
import hashlib
import json
import math
import os
import platform
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import time
import uuid
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PROFILE = '(version 1)(allow default)(deny network* (remote ip "*:*"))(deny process-exec (literal "/usr/bin/osascript"))'
GUI_TITLES = ("Zircon Sapphire Widget 31415", "Mahogany Umbrella Article 27182")
KNOWN_KINDS = {"application", "file", "quicklink", "snippet", "note", "script_command", "extension", "command", "calculator"}


def sample_entries(path, limit):
    # mode=ro keeps SQLite's WAL handling while forbidding writes to the source.
    uri = path.resolve(strict=True).as_uri() + "?mode=ro"
    with sqlite3.connect(uri, uri=True) as source:
        source.execute("BEGIN")
        total = source.execute("SELECT COUNT(*) FROM entries").fetchone()[0]
        rows = source.execute("SELECT id, kind, title, subtitle, target FROM entries LIMIT ?", (limit,)).fetchall()
    counts = {}
    for _, kind, _, _, _ in rows:
        kind = kind if kind in KNOWN_KINDS else "other"
        counts[kind] = counts.get(kind, 0) + 1
    return total, rows, counts


def build_profile(binary, explicit):
    if explicit:
        return explicit
    for index, component in enumerate(binary.parts[:-1]):
        if component == "target" and binary.parts[index + 1] in ("debug", "release"):
            return binary.parts[index + 1]
    return "unknown"


def measure(binary, env, *args):
    start = time.perf_counter()
    result = subprocess.run([str(binary), *args], env=env, capture_output=True,
                            text=True, check=True, timeout=60)
    return (time.perf_counter() - start) * 1000, json.loads(result.stdout)


def summary(values):
    assert values and all(value >= 0 for value in values)
    ordered = sorted(values)
    return {"min": ordered[0], "median": statistics.median(ordered),
            "p95": ordered[math.ceil(len(ordered) * 0.95) - 1], "max": ordered[-1]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--gui", action="store_true", help="measure fresh native GUI processes with AX")
    parser.add_argument("--entries", type=int, default=10000)
    parser.add_argument("--samples", type=int, default=20)
    parser.add_argument("--source-db", type=Path, help="read-only source of entries; sampled into a temporary library")
    parser.add_argument("--build-profile", choices=("debug", "release", "unknown"), help="label the binary's build profile")
    parser.add_argument("--check-budget", action="store_true", help="exit nonzero if GUI measurements exceed declared release budgets")
    parser.add_argument("--budget-cold-p95-ms", type=float, default=1500.0)
    parser.add_argument("--budget-warm-p95-ms", type=float, default=250.0)
    parser.add_argument("--budget-search-p95-ms", type=float, default=250.0)
    parser.add_argument("--budget-rss-mib", type=float, default=512.0)
    args = parser.parse_args()
    if args.entries < (2 if args.gui else 1) or args.samples < 1:
        parser.error("--entries must be at least 2 for GUI (1 for CLI); --samples must be positive")
    default_binary = (ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
                      if args.gui else ROOT / "target/debug/xcast-desktop")
    binary = (args.binary or default_binary).resolve(strict=True)
    profile = build_profile(binary, args.build_profile)
    source_total, source_rows, kind_counts = sample_entries(args.source_db, args.entries) if args.source_db else (None, None, None)
    if args.gui and source_rows is not None and any(row[2] in GUI_TITLES for row in source_rows):
        raise RuntimeError("source sample conflicts with a GUI probe")
    with tempfile.TemporaryDirectory(prefix="xcast-performance-") as directory:
        env = {**os.environ, "XCAST_DATA_DIR": directory}
        for name in ("XCAST_EXTENSIONS_URL", "XCAST_EXTENSIONS_TOKEN", "XCAST_ACCESS_TOKEN", "XCAST_REFRESH_TOKEN"):
            env.pop(name, None)
        startup_ms, initial = measure(binary, env, "list")
        if initial != []:
            raise RuntimeError("isolated library was not empty")
        with sqlite3.connect(Path(directory) / "xcast.sqlite") as db:
            if args.gui:
                db.execute("INSERT OR REPLACE INTO clipboard_settings VALUES(1, ?)",
                           (json.dumps({"enabled": False, "max_age_days": 30, "max_count": 500, "excluded_apps": []}),))
            rows = source_rows if source_rows is not None else (
                (f"benchmark:{i}", "file" if args.gui and i % 2 else "application",
                  GUI_TITLES[i] if args.gui and i < len(GUI_TITLES) else f"Fixture Application {i:08d}",
                  "Synthetic entry", f"/fixture/Benchmark-{i}")
                 for i in range(args.entries))
            db.executemany("INSERT INTO entries (id, kind, title, subtitle, target) VALUES (?, ?, ?, ?, ?)", rows)
            assert db.execute("SELECT COUNT(*) FROM entries").fetchone()[0] == (len(source_rows) if source_rows is not None else args.entries)
            if args.gui and source_rows is not None:
                probe_ids = [f"performance-probe:{uuid.uuid4()}" for _ in GUI_TITLES]
                db.executemany("INSERT INTO entries (id, kind, title, subtitle, target) VALUES (?, ?, ?, ?, ?)",
                               [(probe_ids[i], "application" if i == 0 else "file", title,
                                 "Synthetic entry", f"/fixture/Performance-Probe-{i}")
                                for i, title in enumerate(GUI_TITLES)])
        if args.gui:
            # Prevent the app's startup selected-text capture, even if another app takes focus.
            blocked = subprocess.run(["/usr/bin/sandbox-exec", "-p", PROFILE, "/usr/bin/osascript", "-e", "return 1"],
                                     capture_output=True)
            if blocked.returncode == 0:
                raise RuntimeError("sandbox did not block selected-text helper")
            helper = Path(directory) / "performance-ax"
            subprocess.run(["swiftc", str(Path(__file__).with_name("performance-ax.swift")), "-o", str(helper)], check=True)
            probe = subprocess.run([str(helper), str(binary), PROFILE, str(args.samples), *GUI_TITLES],
                                   env=env, capture_output=True, text=True, timeout=120 + args.samples * 40)
            if probe.returncode:
                if source_rows is not None:
                    stage = next((stage for stage in ("startup", "focus", "clear results", "search result", "warm hide", "warm activation")
                                  if f"AX observation timed out at {stage}" in probe.stderr), None)
                    raise RuntimeError(f"GUI measurement timed out at {stage}" if stage else "GUI measurement failed")
                raise RuntimeError(f"GUI measurement failed: {probe.stderr}")
            result = json.loads(probe.stdout)
            assert (len(result["startup_ms"]) == args.samples
                    and len(result["search_ms"]) == 2 * args.samples
                    and len(result["warm_activation_ms"]) == 3 * args.samples
                    and len(result["rss_kib"]) == args.samples
                    and len(result["cpu_ms"]) == args.samples)
            cold_summary = summary(result["startup_ms"])
            warm_summary = summary(result["warm_activation_ms"])
            search_summary = summary(result["search_ms"])
            rss_summary = summary(result["rss_kib"])
            cpu_summary = summary(result["cpu_ms"])
            budget = {
                "cold_startup_p95_ms": args.budget_cold_p95_ms,
                "warm_activation_p95_ms": args.budget_warm_p95_ms,
                "ax_search_p95_ms": args.budget_search_p95_ms,
                "peak_rss_mib": args.budget_rss_mib,
            }
            budget_passed = (
                cold_summary["p95"] <= args.budget_cold_p95_ms
                and warm_summary["p95"] <= args.budget_warm_p95_ms
                and search_summary["p95"] <= args.budget_search_p95_ms
                and (rss_summary["max"] / 1024.0) <= args.budget_rss_mib
            )
            with sqlite3.connect(Path(directory) / "xcast.sqlite") as db:
                fixture_count = (db.execute("SELECT COUNT(*) FROM entries WHERE id IN (?, ?)", probe_ids).fetchone()[0]
                                 if source_rows is not None else db.execute("SELECT COUNT(*) FROM entries WHERE id LIKE 'benchmark:%'").fetchone()[0])
                total_count = db.execute("SELECT COUNT(*) FROM entries").fetchone()[0]
                retained_count = (sum(db.execute("SELECT EXISTS(SELECT 1 FROM entries WHERE id = ?)", (row[0],)).fetchone()[0]
                                      for row in source_rows) if source_rows is not None else None)
            assert fixture_count == (2 if source_rows is not None else args.entries)
            if source_rows is not None:
                print(json.dumps({"build_profile": profile, "source_total_entries": source_total,
                                  "sample_entries": len(source_rows), "sample_kind_counts": kind_counts,
                                  "source_sample_truncated": source_total > len(source_rows),
                                  "probe_entries_after_test": fixture_count,
                                  "sample_entries_after_test": retained_count,
                                  "total_entries_after_test": total_count,
                                  "gui_process_samples": args.samples, "search_samples": 2 * args.samples,
                                  "warm_activation_samples": 3 * args.samples,
                                  "fresh_gui_process_to_ax_input_ms": cold_summary,
                                  "warm_activation_ms": warm_summary,
                                  "ax_set_to_expected_result_ms": search_summary,
                                  "rss_kib": rss_summary,
                                  "cpu_ms": cpu_summary,
                                  "budget": budget,
                                  "budget_passed": budget_passed}, indent=2))
                if args.check_budget and not budget_passed:
                    sys.exit(1)
                return
            cpu = subprocess.run(["sysctl", "-n", "machdep.cpu.brand_string"], capture_output=True, text=True, check=True).stdout.strip()
            memory = int(subprocess.run(["sysctl", "-n", "hw.memsize"], capture_output=True, text=True, check=True).stdout)
            print(json.dumps({"platform": platform.platform(), "machine": platform.machine(), "cpu": cpu,
                              "logical_cpus": os.cpu_count(), "memory_bytes": memory, "binary": str(binary),
                              "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(), "build_profile": profile,
                              "fixture_entries": fixture_count, "total_entries_after_test": total_count,
                              "gui_process_samples": args.samples,
                              "search_samples": 2 * args.samples,
                              "warm_activation_samples": 3 * args.samples,
                              "fresh_gui_process_to_ax_input_ms": cold_summary,
                              "warm_activation_ms": warm_summary,
                              "ax_set_to_expected_result_ms": search_summary,
                              "rss_kib": rss_summary,
                              "cpu_ms": cpu_summary,
                              "budget": budget,
                              "budget_passed": budget_passed,
                              "measurements": result,
                              "scope": "GUI, isolated synthetic application/file entries, fresh processes with OS caches not cleared; AX observation includes automation overhead and is not physical keyboard latency. Clipboard watching disabled; osascript and IP networking denied."}, indent=2))
            if args.check_budget and not budget_passed:
                sys.exit(1)
            return
        durations = []
        for _ in range(args.samples):
            query = "a" if source_rows is not None else "Fixture Application 00000000"
            duration, results = measure(binary, env, "search", query)
            if source_rows is None and (not results or results[0]["id"] != "benchmark:0"):
                raise RuntimeError("fixture search returned an unexpected result")
            durations.append(duration)
        if source_rows is not None:
            print(json.dumps({"build_profile": profile, "source_total_entries": source_total,
                              "sample_entries": len(source_rows), "sample_kind_counts": kind_counts,
                              "source_sample_truncated": source_total > len(source_rows),
                              "samples": args.samples, "empty_store_cli_startup_ms": startup_ms,
                              "search_cli_process_ms": summary(durations)}, indent=2))
            return
        print(json.dumps({
            "platform": platform.platform(), "machine": platform.machine(),
            "processor": platform.processor(), "logical_cpus": os.cpu_count(),
            "binary": str(binary), "build_profile": profile,
            "fixture_entries": args.entries,
            "samples": args.samples, "empty_store_cli_startup_ms": startup_ms,
            "search_cli_process_ms": summary(durations),
            "scope": "CLI process startup, store open and search; excludes native GUI startup and in-process interaction; OS caches are not cleared",
        }, indent=2))


if __name__ == "__main__":
    main()
