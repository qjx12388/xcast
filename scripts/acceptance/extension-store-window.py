#!/usr/bin/env python3
"""Serial native Store UI acceptance; requires an unlocked Mac and GUI permissions."""
import argparse
import json
import os
from pathlib import Path
import signal
import shutil
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--output", type=Path)
args = parser.parse_args()
ARTIFACTS = (args.output or Path(tempfile.mkdtemp(prefix="xcast-store-window-"))).resolve()
ARTIFACTS.mkdir(parents=True, exist_ok=True)
# Never register fixtures in the user's database, including on a repeated run.
# Browser-bridge Unix sockets require a short absolute data path on macOS.
DATA = Path(tempfile.mkdtemp(prefix="xcast-store-data-"))
ENV = {**os.environ, "XCAST_DATA_DIR": str(DATA)}
HELPER, OCR = ARTIFACTS / "window-helper", ARTIFACTS / "ocr-helper"
gui = None
log = None
original_source = None


def run(*command, **kwargs):
    return subprocess.run([str(c) for c in command], check=True, **kwargs)


def wait_for(predicate, label, seconds=20):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(f"{label}; inspect {ARTIFACTS}")


def osa(body):
    script = (f'tell application "System Events"\n'
              f'set p to first application process whose unix id is {gui.pid}\n'
              'set frontmost of p to true\n' + body + '\nend tell')
    run("osascript", "-e", script, stdout=subprocess.DEVNULL)


def key(code, modifiers=""):
    osa(f'tell p to key code {code}' + (f" using {modifiers}" if modifiers else ""))


def type_text(text):
    osa(f'tell p to keystroke {json.dumps(text)}')


def capture(name, expected):
    path = ARTIFACTS / f"{name}.png"

    def matches():
        wid = subprocess.check_output([str(HELPER), "window", str(gui.pid)], text=True).strip()
        run("screencapture", "-x", "-l", wid, path)
        text = subprocess.check_output([str(OCR), "--read", str(path)], text=True, timeout=8)
        path.with_suffix(".txt").write_text(text)
        normalized = text.lower().replace("o local extension", "0 local extension")
        return all(marker.lower() in normalized for marker in expected)

    wait_for(matches, f"{name}: {expected}")


def stop():
    global gui, log
    if gui is not None and gui.poll() is None:
        gui.send_signal(signal.SIGTERM)
        try:
            gui.wait(timeout=5)
        except subprocess.TimeoutExpired:
            gui.kill()
            gui.wait(timeout=5)
    if log is not None:
        log.close()
    gui, log = None, None


def start(name):
    global gui, log
    log = (ARTIFACTS / f"{name}.log").open("w")
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(HELPER), "window", str(gui.pid)],
                                   capture_output=True).returncode == 0, "launcher window")
    osa('perform action "AXRaise" of window 1 of p')
    run(HELPER, "click-window", gui.pid, "300", "40")
    capture(f"{name}-root", ["Search apps and commands"])


def open_store(name):
    type_text("Browse Extension Store")
    capture(f"{name}-command", ["Browse Extension Store"])
    key(36)
    capture(f"{name}-welcome", ["Discover", "Not available yet", "Extension Store"])


try:
    assert BINARY.is_file(), "Build scripts/bundle-macos.sh first"
    for source, output in (("text-expansion-fixture.swift", HELPER), ("oauth-callback.swift", OCR)):
        run("swiftc", Path(__file__).with_name(source), "-o", output)
    run(OCR, "--check")
    original_source = subprocess.check_output([str(HELPER), "source"], text=True).strip()
    run(HELPER, "source", "com.apple.keylayout.ABC")
    start("empty")
    open_store("empty")
    capture("empty-local-catalog", ["0 local extension"])
    stop()

    marker = ARTIFACTS / "extension-executed"
    for name, title, commands in (
        ("alpha-tools", "Alpha Tools", ["Find Notes", "Open Notes"]),
        ("beta-tools", "Beta Tools", ["Beta Command"]),
    ):
        directory = ARTIFACTS / name
        (directory / "dist").mkdir(parents=True, exist_ok=True)
        manifest = {"name": name, "title": title, "version": "1.2.3", "author": "Local Author",
                    "description": f"{title} local acceptance package", "commands": []}
        for index, title in enumerate(commands):
            command = f"command-{index}"
            manifest["commands"].append({"name": command, "title": title, "mode": "view"})
            (directory / "dist" / f"{command}.js").write_text(
                'require("fs").writeFileSync(' + json.dumps(str(marker)) + ', "executed");\n')
        (directory / "package.json").write_text(json.dumps(manifest))
        run(BINARY, "extension-add", directory, env=ENV)
    # Existing registrations survive a missing/corrupt manifest.
    (ARTIFACTS / "beta-tools/package.json").write_text("{invalid")
    start("installed")
    open_store("installed")
    capture("local-catalog", ["2 local extension", "Alpha Tools", "beta-tools"])
    key(125)
    capture("package-details", ["Local Author", "1.2.3", "Find Notes, Open Notes"])
    key(125)
    capture("unavailable-metadata", ["missing or invalid"])
    key(126)
    capture("keyboard-up", ["Local Author"])
    type_text("find notes")
    capture("search-command", ["Alpha Tools", "Local Author"])
    key(36)  # Return must never launch an extension from the Store.
    key(40, "command down")  # No action panel for this read-only surface.
    capture("read-only", ["Alpha Tools", "Local Author"])
    key(0, "command down")
    type_text("does-not-exist")
    capture("no-matches", ["No matching local extensions"])
    key(0, "command down")
    key(51)
    capture("search-cleared", ["Discover", "2 local extension"])
    # Click the second package, independent of the previous keyboard selection.
    run(HELPER, "click-window", gui.pid, "120", "267")
    capture("mouse-selection", ["missing or invalid"])
    key(53)
    capture("back-to-root", ["Search apps and commands"])
    open_store("reopened")
    assert not marker.exists(), "Store browsing executed extension code"
    assert gui.poll() is None, "launcher exited"
    (ARTIFACTS / "result.json").write_text(json.dumps({
        "result": "passed", "catalog": "local only", "executedExtensions": False,
        "checks": ["root command", "empty catalog", "grouped local packages", "details",
                   "up/down", "command search", "no matches", "clear", "mouse selection",
                   "missing metadata", "read only", "escape/back", "reopen"],
    }, indent=2) + "\n")
    print(f"PASS native Store UI; artifacts {ARTIFACTS}")
finally:
    stop()
    if original_source:
        run(HELPER, "source", original_source)
    shutil.rmtree(DATA)
