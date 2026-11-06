#!/usr/bin/env python3
"""Requires a logged-in macOS desktop and the existing XCast/terminal TCC grants.
Build with scripts/bundle-macos.sh first. Uses only isolated test data/windows;
restores the keyboard input source and stops owned processes even on failure.
"""
import os
from pathlib import Path
import plistlib
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-a7-", dir="/tmp"))
APP = ARTIFACTS / "Expansion Test.app/Contents"
APP.joinpath("MacOS").mkdir(parents=True)
FIXTURE = APP / "MacOS/expansion-editor"
subprocess.run(["swiftc", str(Path(__file__).with_name("text-expansion-fixture.swift")), "-o", str(FIXTURE)], check=True)
with APP.joinpath("Info.plist").open("wb") as stream:
    plistlib.dump({"CFBundleIdentifier": "app.xcast.expansion-test", "CFBundleExecutable": FIXTURE.name, "CFBundleName": "Expansion Test", "CFBundlePackageType": "APPL"}, stream)
ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data")}
RESULT = ARTIFACTS / "editor.txt"
original_source = subprocess.check_output([str(FIXTURE), "source"], text=True).strip()
gui = editor = None
log = ARTIFACTS.joinpath("launcher.log").open("w")


def cli(*args):
    return subprocess.check_output([str(BINARY), *args], env=ENV, text=True)


def wait_for(predicate, message, seconds=15):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(message)


def start_editor(secure=False):
    global editor
    if editor:
        editor.terminate()
        editor.wait()
    RESULT.unlink(missing_ok=True)
    editor = subprocess.Popen([str(FIXTURE), "editor", str(RESULT), *(["--secure"] if secure else [])])
    wait_for(RESULT.exists, "editor did not start")
    script = f'''tell application "System Events"
        set p to first application process whose unix id is {editor.pid}
        set frontmost of p to true
        delay 0.3
        perform action "AXRaise" of window 1 of p
    end tell'''
    subprocess.run(["osascript", "-e", script], check=True, stdout=subprocess.DEVNULL)
    time.sleep(.5)  # Let the helper verify the new field through AX.


def check(typed, expected, label, burst=False):
    subprocess.run([str(FIXTURE), "type", typed, *(["--burst"] if burst else [])], check=True)
    wait_for(lambda: RESULT.exists() and RESULT.read_text() == expected,
             f"{label}: expected {len(expected)} characters; inspect {RESULT}")
    print(f"PASS: {label}", flush=True)


try:
    subprocess.run([str(FIXTURE), "source", "com.apple.keylayout.ABC"], check=True)
    body = "😀" * 8192
    cli("add-snippet", "Acceptance", body)
    cli("snippet-keyword", "snippet:Acceptance", ";max")
    cli("text-expansion", "disable")
    start_editor()
    check(";max xyz", ";max xyz", "unobserved fast-input control", burst=True)
    cli("text-expansion", "enable")
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    # A running child is necessary, but focus checks below still fail closed if
    # macOS grants have not been made. This script never changes TCC permissions.
    wait_for(lambda: subprocess.run(
        ["pgrep", "-P", str(gui.pid), "-f", "/helpers/text-expander-"],
        stdout=subprocess.DEVNULL).returncode == 0,
        "launcher did not start its native helper")
    start_editor()
    check(";max ", body + " ", "maximum UTF-16 body and Space delimiter")
    start_editor()
    check(";max xyz", body + " xyz", "input buffered during expansion stays ordered", burst=True)
    # Force a surrogate pair across the chunk boundary, and expand a second
    # keyword while the first replacement is still replaying queued events.
    body = "a" + "😀" * 4096 + "\n尾部"
    cli("add-snippet", "Acceptance", body)
    time.sleep(.8)
    start_editor()
    check(";max ;max ", body + " " + body + " ", "surrogate boundary and consecutive queued expansions", burst=True)
    cli("add-snippet", "Acceptance", "你好 👋")
    time.sleep(.8)
    start_editor()
    check("x;max ", "x;max ", "keyword suffix does not expand")
    start_editor()
    check(";max\t", "你好 👋\t", "Tab delimiter")
    start_editor()
    check(";max\n", "你好 👋\n", "Return delimiter")
    start_editor(secure=True)
    check(";max ", ";max ", "secure field is excluded")
    keyword = ";" + "x" * 63
    cli("snippet-keyword", "snippet:Acceptance", keyword)
    time.sleep(.8)
    start_editor()
    check(keyword + " ", "你好 👋 ", "64-character keyword removal")
    window = subprocess.check_output([str(FIXTURE), "window", str(editor.pid)], text=True).strip()
    subprocess.run(["screencapture", "-x", "-l", window, str(ARTIFACTS / "accepted.png")], check=True)
finally:
    for process in [gui, editor]:
        if process:
            process.terminate()
            process.wait()
    subprocess.run([str(FIXTURE), "source", original_source], check=True)
    log.close()
    print(f"Acceptance artifacts: {ARTIFACTS}", flush=True)
