#!/usr/bin/env python3
"""Real-window SDK CreateQuicklink acceptance; artifacts remain under /tmp."""
import json, os, pathlib, sqlite3, subprocess, tempfile, time

ROOT = pathlib.Path(__file__).resolve().parents[2]
BINARY = pathlib.Path(os.environ.get("XCAST_BINARY", ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"))
ARTIFACTS = pathlib.Path(tempfile.mkdtemp(prefix="xcast-quicklink-acceptance-", dir="/tmp"))
EXTENSION = ARTIFACTS / "extension"; (EXTENSION / "dist").mkdir(parents=True)
COMMAND_TITLE = "SDK Quicklink command"
LINK_TITLE = "SDK Quicklink metadata acceptance"
RECEIVER = ARTIFACTS / "OwnedURLReceiver.app"
RECEIVED = ARTIFACTS / "received-url.txt"

# Build an owned URL-handler app; no user application or external URL is used.
source = ARTIFACTS / "receiver.applescript"
source.write_text("on open location theURL\nset f to POSIX file " + json.dumps(str(RECEIVED)) + "\nset h to open for access f with write permission\nset eof h to 0\nwrite theURL to h\nclose access h\nend open location\n")
subprocess.run(["osacompile", "-o", str(RECEIVER), str(source)], check=True)
app = str(RECEIVER)
EXTENSION.joinpath("package.json").write_text(json.dumps({"name":"sdk-quicklink-metadata-acceptance","type":"module","commands":[{"name":"create","title":COMMAND_TITLE,"mode":"view"}]}))
EXTENSION.joinpath("dist/create.js").write_text(
    'import React from "react";\n'
    'import { Action, ActionPanel, List } from "@raycast/api";\n'
    'const quicklink = { name: ' + json.dumps(LINK_TITLE) + ', '
    'link: "http://127.0.0.1:18499/accept/{argument}", icon: "compass-16", '
    'application: ' + json.dumps(app) + ' };\n'
    'export default function Command() {\n'
    '  const action = React.createElement(Action.CreateQuicklink, { title: "Create SDK Quicklink", shortcut: { modifiers: ["cmd"], key: "q" }, quicklink });\n'
    '  const panel = React.createElement(ActionPanel, null, action);\n'
    '  const item = React.createElement(List.Item, { title: "CREATE QUICKLINK", actions: panel });\n'
    '  return React.createElement(List, null, item);\n'
    '}\n'
)
subprocess.run(["node", "--check", str(EXTENSION / "dist/create.js")], check=True)
if os.environ.get("XCAST_QUICKLINK_STATIC_CHECK") == "1":
    print(f"PASS: generated Quicklink command passed node --check; fixture={EXTENSION / 'dist/create.js'}")
    raise SystemExit(0)

INPUT_FIXTURE = ARTIFACTS / "input-fixture"
subprocess.run(["swiftc", str(ROOT / "scripts/acceptance/text-expansion-fixture.swift"), "-o", str(INPUT_FIXTURE)], check=True)
original_source = subprocess.check_output([str(INPUT_FIXTURE), "source"], text=True).strip()
subprocess.run([str(INPUT_FIXTURE), "source", "com.apple.keylayout.ABC"], check=True)

def osa(script): return subprocess.run(["osascript", "-e", script], check=True, capture_output=True, text=True)
def focus_launcher(pid):
    """Raise and click the launcher search field so keyboard focus is explicit."""
    osa(('tell application "System Events"\nset p to first application process whose unix id is %d\nset frontmost of p to true\nperform action "AXRaise" of window 1 of p\ndelay 0.3\nend tell') % pid)
    subprocess.run([str(INPUT_FIXTURE), "click-window", str(pid), "300", "40"], check=True)

def window_id(pid):
    result = subprocess.run([str(INPUT_FIXTURE), "window", str(pid)], capture_output=True, text=True)
    return result.stdout.strip() if result.returncode == 0 else None

def capture_window(pid, name):
    wid = window_id(pid)
    if wid:
        subprocess.run(["screencapture", "-x", "-l", wid, str(ARTIFACTS / name)], check=False)

def launch(pid):
    focus_launcher(pid)
    osa(('tell application "System Events"\nset p to first application process whose unix id is %d\nkeystroke "a" using {command down}\nkeystroke %s\ndelay 0.5\nkeystroke return\ndelay 0.8\nkeystroke "q" using {command down}\ndelay 0.8\nkeystroke return\ndelay 0.5\nkeystroke return\nend tell') % (pid, json.dumps(COMMAND_TITLE)))


def execute_saved(pid):
    # The SDK action leaves the launcher in Search after native confirmation.
    # Re-select the saved Quicklink and exercise its argument prompt; this is
    # the only path that proves application metadata reaches open -a.
    focus_launcher(pid)
    osa(('tell application "System Events"\nset p to first application process whose unix id is %d\nkeystroke "a" using {command down}\nkeystroke %s\ndelay 0.5\nkeystroke return\ndelay 0.5\nkeystroke "resolved-value"\nkeystroke return\ndelay 0.8\nend tell') % (pid, json.dumps(LINK_TITLE)))

env = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data")}
subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=env, check=True)
log = (ARTIFACTS / "launcher.log").open("w")
process = subprocess.Popen([str(BINARY)], env=env, stdout=log, stderr=subprocess.STDOUT)
try:
    time.sleep(1.3)
    capture_window(process.pid, "quicklink-row.png")
    launch(process.pid)
    db_path = ARTIFACTS / "data" / "xcast.sqlite"; deadline = time.monotonic() + 12
    while time.monotonic() < deadline:
        if db_path.exists() and sqlite3.connect(db_path).execute("SELECT 1 FROM quicklink_metadata WHERE id=?", (f"link:{LINK_TITLE}",)).fetchone(): break
        time.sleep(.1)
    row = sqlite3.connect(db_path).execute("SELECT icon,application FROM quicklink_metadata WHERE id=?", (f"link:{LINK_TITLE}",)).fetchone()
    if row != ("compass-16", app): raise AssertionError(f"SDK metadata not persisted: {row}; artifacts={ARTIFACTS}")
    capture_window(process.pid, "quicklink-created.png")
    execute_saved(process.pid)
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline and not RECEIVED.exists(): time.sleep(.1)
    if RECEIVED.read_text().strip() != "http://127.0.0.1:18499/accept/resolved-value": raise AssertionError(f"owned app URL mismatch; artifacts={ARTIFACTS}")
    print(f"PASS: SDK CreateQuicklink metadata/icon flow and owned app URL verified; artifacts={ARTIFACTS}")
finally:
    process.terminate(); process.wait(timeout=5); log.close()
    subprocess.run([str(INPUT_FIXTURE), "source", original_source], check=False)
