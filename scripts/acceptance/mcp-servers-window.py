#!/usr/bin/env python3
"""Real-window acceptance for the Raycast-compatible MCP server action.

Normal mode requires a built XCast bundle and macOS Accessibility/Screen
Recording permissions. ``--static`` only validates the public SDK fixture.
"""
import argparse
import hashlib
import json
import os
import signal
import subprocess
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BUNDLE = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
FALLBACK = ROOT / "target/debug/xcast-desktop"
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-mcp-servers-window-", dir="/tmp")).resolve()
EXTENSION = ARTIFACTS / "extension"
HELPER = ARTIFACTS / "window-helper"
OCR = ARTIFACTS / "ocr-helper"

EXTENSION.joinpath("dist").mkdir(parents=True)
EXTENSION.joinpath("package.json").write_text(json.dumps({
    "name": "mcp-servers-acceptance", "type": "module",
    "commands": [{"name": "mcp", "title": "MCP Install Acceptance", "mode": "view"}],
}))
EXTENSION.joinpath("dist/mcp.js").write_text(r'''
import React from "react";
import {Action, ActionPanel, List, LocalStorage} from "@raycast/api";

const server = {name: "Demo", transport: "stdio", command: "echo",
  args: ["mcp-fixture"], env: {}};
async function mark(value) { await LocalStorage.setItem("mcp-state", value); }
export default function MCP() {
  return React.createElement(List, null,
    React.createElement(List.Item, {title: "MCP INSTALL READY", subtitle: "Demo · stdio",
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action.InstallMCPServer, {title: "Install MCP Server", server,
          onAction: () => mark("installed")}))}),
    React.createElement(List.Item, {title: "Server: Demo", subtitle: "Command: echo mcp-fixture"}));
}
''')

parser = argparse.ArgumentParser()
parser.add_argument("--static", action="store_true")
args = parser.parse_args()
if args.static:
    subprocess.run(["node", "--check", str(EXTENSION / "dist/mcp.js")], check=True)
    source = EXTENSION.joinpath("dist/mcp.js").read_text()
    for marker in ("Action.InstallMCPServer", "MCP INSTALL READY", "LocalStorage"):
        assert marker in source, marker
    print(f"PASS static MCP Servers fixture; artifacts {ARTIFACTS}")
    raise SystemExit(0)

for source, output in (("text-expansion-fixture.swift", HELPER), ("oauth-callback.swift", OCR)):
    subprocess.run(["swiftc", str(Path(__file__).with_name(source)), "-o", str(output)], check=True)
subprocess.run([str(OCR), "--check"], check=True)
BINARY = BUNDLE if BUNDLE.exists() else FALLBACK
ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data"),
       "XCAST_DEV_LAUNCH_DEBUG": "1"}
subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=ENV, check=True)
gui = None
log = (ARTIFACTS / "launcher.log").open("w")
original_source = None


def wait_for(predicate, label, seconds=25):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(f"{label}; inspect {ARTIFACTS}")


def osa(script, pid=None):
    if pid is not None:
        script = (f'tell application "System Events"\n'
                  f'set p to first application process whose unix id is {pid}\n'
                  'set frontmost of p to true\n' + script + '\nend tell')
    subprocess.run(["osascript", "-e", script], check=True, stdout=subprocess.DEVNULL)


def screenshot(name, pid=None):
    pid = gui.pid if pid is None else pid
    wid = subprocess.check_output([str(HELPER), "window", str(pid)], text=True).strip()
    path = ARTIFACTS / name
    subprocess.run(["screencapture", "-x", "-l", wid, str(path)], check=True)
    return path


def ocr(path):
    # Vision sometimes recognizes the Latin MCP label as Cyrillic lookalikes.
    return subprocess.check_output([str(OCR), "--read", str(path)], text=True, timeout=8).lower().translate(str.maketrans({"м": "m", "с": "c", "р": "p"}))


def visible_text(name, expected, seconds=20):
    latest = ""
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            latest = ocr(screenshot(name)).lower()
            if expected.lower() in latest:
                return latest
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
            pass
        time.sleep(.2)
    raise AssertionError(f"{expected!r} missing from OCR {latest!r}; inspect {ARTIFACTS}")


def visible_texts(name, expected, seconds=20):
    latest = ""
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            latest = ocr(screenshot(name)).lower()
            if all(value.lower() in latest for value in expected):
                return latest
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
            pass
        time.sleep(.2)
    raise AssertionError(f"{expected!r} missing from OCR {latest!r}; inspect {ARTIFACTS}")


def registries_empty():
    files = list((ARTIFACTS / "data").rglob("mcp-servers.json"))
    return bool(files) and all(json.loads(path.read_text()) == [] for path in files)


def release_modifiers():
    for code in (58, 55, 59, 56):
        osa(f"tell p to key code {code}", pid=gui.pid)


def wait_alert(label):
    wait_for(lambda: alert_pid() is not None, label)
    wait_for(lambda: subprocess.run([str(HELPER), "window", str(alert_pid()), "--any-layer"],
                                    capture_output=True).returncode == 0, label + " window")


def invoke_install():
    # The fixture has one action, so Return is deterministic.
    osa("tell p to key code 40 using command down", pid=gui.pid)  # Cmd-K
    time.sleep(.2)
    osa("tell p to key code 36", pid=gui.pid)


def alert_pid():
    for line in subprocess.check_output(["ps", "-axo", "pid=,ppid=,args="], text=True).splitlines():
        parts = line.split(None, 2)
        if (len(parts) == 3 and parts[1] == str(gui.pid)
                and parts[2].startswith("/usr/bin/osascript ")
                and "Install MCP Server?" in parts[2]):
            return int(parts[0])
    return None


def stop():
    if gui is not None:
        gui.send_signal(signal.SIGTERM)
        try:
            gui.wait(timeout=5)
        except subprocess.TimeoutExpired:
            gui.kill()
            gui.wait(timeout=5)


try:
    original_source = subprocess.check_output([str(HELPER), "source"], text=True).strip()
    subprocess.run([str(HELPER), "source", "com.apple.keylayout.ABC"], check=True)
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(HELPER), "window", str(gui.pid)], capture_output=True).returncode == 0,
             "launcher window")
    osa('perform action "AXRaise" of window 1 of p', pid=gui.pid)
    release_modifiers()
    visible_text("root-ready.png", "Search apps and commands")
    osa('tell p to keystroke "MCP Install Acceptance"', pid=gui.pid)
    visible_texts("command-search.png", ("mcp-servers-acceptance", "extension"))
    osa("tell p to key code 36", pid=gui.pid)
    visible_text("fixture.png", "MCP INSTALL READY")

    # Open the same native InstallMCPServer action and cancel its host alert.
    invoke_install()
    wait_alert("MCP install cancellation confirmation")
    osa("tell p to key code 53", pid=alert_pid())
    wait_for(lambda: alert_pid() is None, "MCP install cancellation dismissal")
    assert not list((ARTIFACTS / "data").rglob("mcp-servers.json")), "cancel created registry"
    assert gui.poll() is None, "cancel crashed the launcher"

    # Installation goes through the host confirmation, with no process launch.
    invoke_install()
    wait_for(lambda: alert_pid() is not None, "MCP install confirmation")
    apid = alert_pid()
    wait_for(lambda: subprocess.run([str(HELPER), "window", str(apid), "--any-layer"],
                                    capture_output=True).returncode == 0,
             "MCP install alert window")
    alert_window = subprocess.check_output([str(HELPER), "window", str(apid), "--any-layer"], text=True).strip()
    alert_image = ARTIFACTS / "install-confirmation.png"
    subprocess.run(["screencapture", "-x", "-l", alert_window, str(alert_image)], check=True)
    alert_text = ocr(alert_image).lower()
    for marker in ("install mcp server", "server", "demo", "transport", "stdio", "command", "echo"):
        assert marker in alert_text, f"confirmation missing {marker!r}: {alert_text!r}"
    osa("tell p to key code 36", pid=apid)
    wait_for(lambda: alert_pid() is None, "MCP install confirmation dismissal")
    wait_for(lambda: bool(list((ARTIFACTS / "data").rglob("mcp-servers.json"))), "registry write")
    registry = list((ARTIFACTS / "data").rglob("mcp-servers.json"))
    value = json.loads(registry[0].read_text())
    assert value[0]["name"] == "Demo" and value[0]["transport"] == "stdio"
    exported = subprocess.check_output([str(BINARY), "mcp-servers", "export"], env=ENV, text=True)
    assert json.loads(exported)["mcpServers"]["Demo"] == {"command": "echo", "args": ["mcp-fixture"], "env": {}}
    subprocess.run([str(BINARY), "mcp-servers", "remove", "Demo"], env=ENV, check=True)
    wait_for(registries_empty, "CLI remove")
    # Reinstall for the Launcher action checks.
    invoke_install()
    wait_alert("MCP reinstall confirmation")
    osa("tell p to key code 36", pid=alert_pid())
    wait_for(lambda: alert_pid() is None, "MCP reinstall dismissal")
    wait_for(lambda: not registries_empty(), "MCP reinstall")

    # Launcher surface lists the host-owned server.
    osa("tell p to key code 53", pid=gui.pid)
    subprocess.run([str(HELPER), "click-window", str(gui.pid), "300", "40"], check=True)
    osa('tell p to keystroke "MCP Servers"', pid=gui.pid)
    visible_text("mcp-list.png", "MCP Servers")
    osa("tell p to key code 36", pid=gui.pid)
    visible_text("mcp-list-demo.png", "Demo")

    # Exercise Launcher actions. Export is the first item action; Remove is
    # the second and is selected by one ArrowDown.
    osa("tell p to key code 40 using command down", pid=gui.pid)
    time.sleep(.2)
    osa("tell p to key code 36", pid=gui.pid)
    visible_text("mcp-ui-export.png", '"mcpServers"')
    osa("tell p to key code 53", pid=gui.pid)
    # Export is a detail view; Escape returns to root search, so re-enter the
    # MCP Servers command before exercising the remove action.
    subprocess.run([str(HELPER), "click-window", str(gui.pid), "300", "40"], check=True)
    osa('tell p to keystroke "MCP Servers"', pid=gui.pid)
    visible_text("mcp-list-again.png", "MCP Servers")
    osa("tell p to key code 36", pid=gui.pid)
    visible_text("mcp-list-again-demo.png", "Demo")
    osa("tell p to key code 40 using command down", pid=gui.pid)
    time.sleep(.2)
    osa("tell p to key code 125", pid=gui.pid)
    osa("tell p to key code 36", pid=gui.pid)
    wait_for(registries_empty, "UI remove")

    remaining = subprocess.check_output([str(BINARY), "mcp-servers", "list"], env=ENV, text=True)
    assert "Demo" not in remaining
    print(f"PASS: MCP install cancellation, confirmation, launcher list, export and remove; artifacts {ARTIFACTS}")
finally:
    stop()
    log.close()
    if original_source:
        subprocess.run([str(HELPER), "source", original_source], check=True)
