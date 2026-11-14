#!/usr/bin/env python3
"""Regression for AX publication before input synchronization / rendered geometry.
Build xcast-desktop first. Requires an unlocked macOS session and Accessibility.
Uses isolated data and an unused shortcut; never edits the installed app's settings.
"""
import argparse
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("output", type=Path)
parser.add_argument("--rounds", type=int, default=100)
parser.add_argument("--ax-back", action="store_true")
parser.add_argument("--hidden", action="store_true", help="edit and save while hidden, then test visible navigation")
parser.add_argument("--catalog-refresh", action="store_true", help="check selection through the periodic application catalog refresh")
args = parser.parse_args()
if args.rounds < 1:
    parser.error("--rounds must be positive")
output = args.output.resolve()
output.mkdir(parents=True, exist_ok=True)
(output / "result.json").unlink(missing_ok=True)
binary = Path(os.environ.get("XCAST_ACCEPTANCE_BINARY", ROOT / "target/debug/xcast-desktop")).resolve()
with tempfile.TemporaryDirectory(prefix="xcast-navigation-") as temp:
    base = Path(temp)
    harness = base / "navigation-timing"
    subprocess.run(["swiftc", str(ROOT / "scripts/acceptance/navigation-timing.swift"), "-o", str(harness)], check=True)
    data = base / "data"
    data.mkdir()
    (data / "launcher-settings.json").write_text(json.dumps({"hotkey": "ctrl+alt+meta+F19"}))
    env = {**os.environ, "XCAST_DATA_DIR": str(data)}
    env.pop("XCAST_DEV_LAUNCH", None)
    if args.catalog_refresh:
        subprocess.run([str(binary), "list"], env=env, check=True, capture_output=True)
        with sqlite3.connect(data / "xcast.sqlite") as db:
            db.executemany("INSERT INTO entries (id, kind, title, subtitle, target) VALUES (?, ?, ?, ?, ?)", [
                ("r1:alpha", "application", "R1 Catalog Alpha", "Isolated fixture", "/fixture/Alpha.app"),
                ("r1:beta", "application", "R1 Catalog Beta", "Isolated fixture", "/fixture/Beta.app"),
            ])
    with (output / "launcher.log").open("w") as log:
        gui = subprocess.Popen([str(binary)], env=env, stdout=log, stderr=log)
        try:
            flags = (["--ax-back"] if args.ax_back else []) + (["--hidden"] if args.hidden else [])
            if args.catalog_refresh:
                flags += ["--catalog-refresh", str(data / "xcast.sqlite")]
            subprocess.run([str(harness), str(gui.pid), *flags, str(args.rounds)], check=True, timeout=90 + args.rounds * 10)
        finally:
            gui.terminate()
            try:
                gui.wait(timeout=10)
            except subprocess.TimeoutExpired:
                gui.kill()
                gui.wait()
(output / "result.json").write_text(json.dumps({"passed": True, "rounds": args.rounds, "mouse_back": not args.ax_back, "hidden_setup": args.hidden, "catalog_refresh": args.catalog_refresh, "binary": str(binary)}, indent=2) + "\n")
