#!/usr/bin/env python3
"""Check inline timed executions and their native accessible output."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
OUT = Path(tempfile.mkdtemp(prefix="xcast-script-inline-", dir="/tmp"))
APP = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
AX = OUT / "ax"
SCRIPTS = OUT / "scripts"
SCRIPTS.mkdir()
fixture = SCRIPTS / "inline.sh"
fixture.write_text('''#!/bin/sh
# @xcast.schemaVersion 1
# @xcast.title Inline Refresh Acceptance
# @xcast.mode inline
# @xcast.refreshTime 10s
file="$XCAST_SCRIPT_STORAGE/count"
count=0
if [ -f "$file" ]; then read -r count < "$file"; fi
count=$((count + 1))
printf '%s\\n' "$count" > "$file"
printf 'Inline refresh %s\\n' "$count"
''')
fixture.chmod(0o700)
ENV = {**os.environ, "XCAST_DATA_DIR": str(OUT / "data")}
subprocess.run(["swiftc", str(Path(__file__).with_name("native-ax.swift")), "-o", str(AX)], check=True)
subprocess.run([str(AX), "--check"], check=True)
gui = None

def tree():
    result = subprocess.run([str(AX), str(gui.pid)], text=True, capture_output=True)
    if result.returncode:
        if gui.poll() is not None:
            raise RuntimeError(f"launcher exited: {result.stderr}; artifacts {OUT}")
        return []  # AX can be unavailable briefly while the process starts.
    return json.loads(result.stdout)

def find(label):
    return next((row for row in tree() if label in (row.get("label"), row.get("title"), row.get("id"))), {})

def wait(predicate, label, seconds=25):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if predicate():
            return
        time.sleep(.15)
    raise AssertionError(f"{label}; artifacts {OUT}")

def ax(op, label, *args):
    subprocess.run([str(AX), str(gui.pid), op, label, *args], check=True, stdout=subprocess.DEVNULL)

def count():
    paths = list((OUT / "data").rglob("count"))
    if not paths:
        return 0
    try:
        return int(paths[0].read_text())
    except ValueError:
        return 0

try:
    subprocess.run([str(APP), "script-commands-add", str(SCRIPTS)], env=ENV, check=True)
    with (OUT / "launcher.log").open("w") as log:
        gui = subprocess.Popen([str(APP)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
        wait(lambda: bool(find("input")), "launcher search")
        subprocess.run(["osascript", "-e", f'''tell application "System Events"
set p to first application process whose unix id is {gui.pid}
set frontmost of p to true
perform action "AXRaise" of window "XCast" of p
end tell'''], check=True)
        ax("set", "input", "Inline Refresh Acceptance")
        wait(lambda: bool(find("Inline Refresh Acceptance")), "script search result")
        ax("press", "Inline Refresh Acceptance")
        wait(lambda: count() >= 1, "first inline execution")
        first = time.monotonic()
        wait(lambda: find("status").get("label") == "Inline refresh 1", "first inline output in AX tree")
        (OUT / "first-output.json").write_text(json.dumps(tree(), indent=2))
        wait(lambda: count() >= 2, "scheduled inline refresh", seconds=20)
        elapsed = time.monotonic() - first
        assert elapsed >= 8, f"refresh ran too early: {elapsed:.2f}s"
        wait(lambda: find("status").get("label") == "Inline refresh 2", "refreshed inline output in AX tree")
        (OUT / "refreshed-output.json").write_text(json.dumps(tree(), indent=2))
        (OUT / "result.json").write_text(json.dumps({"count": count(), "seconds_between_observations": elapsed,
                                                      "first_output": "Inline refresh 1", "refreshed_output": "Inline refresh 2"}, indent=2))
        print(f"PASS: inline output refreshed in AX tree after {elapsed:.2f}s; artifacts {OUT}", flush=True)
finally:
    if gui:
        gui.terminate()
        try:
            gui.wait(timeout=10)
        except subprocess.TimeoutExpired:
            gui.kill()
            gui.wait()
