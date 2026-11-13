#!/usr/bin/env python3
"""Exercise local script arguments and confirmation in an isolated data directory."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
OUT = Path(tempfile.mkdtemp(prefix="xcast-script-arguments-", dir="/tmp"))
APP = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
AX = OUT / "ax"
INPUT = OUT / "input"
SCRIPTS = OUT / "scripts"
SCRIPTS.mkdir()
fixture = SCRIPTS / "acceptance.sh"
fixture.write_text('''#!/bin/sh
# @xcast.schemaVersion 1
# @xcast.title Script Arguments Acceptance
# @xcast.mode silent
# @xcast.needsConfirmation true
# @xcast.argument1 {"type":"password","placeholder":"Secret"}
# @xcast.argument2 {"type":"dropdown","placeholder":"Choice","data":[{"title":"First option","value":"first"},{"title":"Second option","value":"second"}]}
printf '%s\\n%s\\n' "$1" "$2" > "$XCAST_SCRIPT_STORAGE/result"
''')
fixture.chmod(0o700)
ENV = {**os.environ, "XCAST_DATA_DIR": str(OUT / "data")}
for source, target in (("native-ax.swift", AX), ("text-expansion-fixture.swift", INPUT)):
    subprocess.run(["swiftc", str(Path(__file__).with_name(source)), "-o", str(target)], check=True)
subprocess.run([str(AX), "--check-input"], check=True)
permission = subprocess.run(["osascript", "-e", 'tell application "System Events" to get UI elements enabled'],
                            capture_output=True, text=True)
if permission.returncode or permission.stdout.strip() != "true":
    raise RuntimeError(f"System Events Accessibility permission unavailable: {permission.stderr.strip()}")

gui = None
log = (OUT / "launcher.log").open("w")

def tree():
    return json.loads(subprocess.check_output([str(AX), str(gui.pid)], text=True))

def find(label):
    return next((row for row in tree() if label in (row.get("label"), row.get("title"), row.get("id"))), {})

def wait(predicate, label):
    end = time.monotonic() + 25
    while time.monotonic() < end:
        if predicate():
            return
        time.sleep(.15)
    (OUT / "failure.json").write_text(json.dumps(tree(), indent=2))
    raise AssertionError(f"{label}; artifacts {OUT}")

def ax(op, label, *args):
    subprocess.run([str(AX), str(gui.pid), op, label, *args], check=True, stdout=subprocess.DEVNULL)

def key(code, modifier=""):
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set p to first application process whose unix id is {gui.pid}
set frontmost of p to true
tell p to key code {code}''' + (f" using {modifier}" if modifier else "") + "\nend tell"], check=True)

def result_files():
    return list((OUT / "data").rglob("result"))

def open_form():
    wait(lambda: bool(find("input")), "launcher search")
    ax("set", "input", "Script Arguments Acceptance")
    wait(lambda: bool(find("Script Arguments Acceptance")), "script search result")
    ax("press", "Script Arguments Acceptance")
    wait(lambda: bool(find("Argument 1")) and bool(find("Argument 2")), "script argument form")
    assert find("Argument 1").get("subrole") == "AXSecureTextField"
    ax("focus", "Argument 1")
    subprocess.run([str(INPUT), "type", "fixture-secret", "--session-tap"], check=True)
    rows = tree()
    assert "fixture-secret" not in json.dumps(rows), "secret exposed in accessibility tree"
    (OUT / "form.json").write_text(json.dumps(rows, indent=2))
    ax("press", "Argument 2")
    wait(lambda: bool(find("Second option")), "dropdown options")
    ax("press", "Second option")
    key(36, "command down")
    wait(lambda: bool(find("Cancel")) and bool(find("Run Script")), "confirmation prompt")

try:
    original = subprocess.check_output([str(INPUT), "source"], text=True).strip()
    subprocess.run([str(INPUT), "source", "com.apple.keylayout.ABC"], check=True)
    subprocess.run([str(APP), "script-commands-add", str(SCRIPTS)], env=ENV, check=True)
    gui = subprocess.Popen([str(APP)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    end = time.monotonic() + 25
    while time.monotonic() < end:
        if subprocess.run([str(INPUT), "window", str(gui.pid)], capture_output=True).returncode == 0:
            break
        time.sleep(.15)
    else:
        raise AssertionError(f"window creation; artifacts {OUT}")
    raise_window = f'''tell application "System Events"
set p to first application process whose unix id is {gui.pid}
set frontmost of p to true
perform action "AXRaise" of window "XCast" of p
end tell'''
    end = time.monotonic() + 15
    while time.monotonic() < end:
        if subprocess.run(["osascript", "-e", raise_window], capture_output=True).returncode == 0:
            break
        time.sleep(.2)
    else:
        raise AssertionError(f"accessibility window unavailable; artifacts {OUT}")
    open_form()
    ax("press", "Cancel")
    time.sleep(1)
    assert not result_files(), "cancelled script ran"
    open_form()
    ax("press", "Run Script")
    wait(lambda: bool(result_files()), "confirmed script execution")
    assert result_files()[0].read_text() == "fixture-secret\nsecond\n"
    print(f"PASS: secure field, dropdown, cancel and confirmed execution; artifacts {OUT}", flush=True)
finally:
    if gui:
        gui.terminate()
        try:
            gui.wait(timeout=10)
        except subprocess.TimeoutExpired:
            gui.kill()
            gui.wait()
    log.close()
    if "original" in globals():
        subprocess.run([str(INPUT), "source", original], check=True)
