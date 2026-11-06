#!/usr/bin/env python3
"""Real macOS useAI/useFrecencySorting acceptance, with isolated data and a local SSE provider.

Run scripts/bundle-macos.sh first. Requires the existing terminal Accessibility
and screen-recording grants. Restores input source and stops only owned processes.
Artifacts are retained under /tmp/xcast-utils-window-* for inspection.
"""
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import queue
import subprocess
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-utils-window-", dir="/tmp")).resolve()
EXTENSION = ARTIFACTS / "extension"
EXTENSION.mkdir()
EXTENSION.joinpath("dist").mkdir()
FIXTURE = ARTIFACTS / "input-fixture"
subprocess.run(["swiftc", str(Path(__file__).with_name("text-expansion-fixture.swift")), "-o", str(FIXTURE)], check=True)
original_source = subprocess.check_output([str(FIXTURE), "source"], text=True).strip()
scenarios = queue.Queue()
requests = []
gui = None
log = ARTIFACTS.joinpath("launcher.log").open("w")


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        requests.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
        ARTIFACTS.joinpath("requests.json").write_text(json.dumps(requests))
        scenario = scenarios.get(timeout=20)
        if scenario == "error":
            self.send_response(503)
            self.end_headers()
            self.wfile.write(b'{"error":{"message":"acceptance provider unavailable"}}')
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        try:
            while True:
                chunk = scenario.get(timeout=20)
                if chunk is None:
                    self.wfile.write(b"data: [DONE]\n\n")
                    self.wfile.flush()
                    break
                payload = {"choices": [{"delta": {"content": chunk}}]}
                self.wfile.write(f"data: {json.dumps(payload)}\n\n".encode())
                self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError):
            pass


server = ThreadingHTTPServer(("127.0.0.1", 0), Provider)
threading.Thread(target=server.serve_forever, daemon=True).start()
ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data"),
       "XCAST_AI_ENDPOINT": f"http://127.0.0.1:{server.server_port}/chat", "XCAST_AI_MODEL": "acceptance-model"}
STORAGE = ARTIFACTS / "data/extensions" / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / "storage.json"
EXTENSION.joinpath("package.json").write_text(json.dumps({
    "name": "utils-acceptance", "type": "module", "commands": [
        {"name": "hooks", "title": "Utils Hooks Acceptance", "mode": "view"}]}))
EXTENSION.joinpath("dist/hooks.js").write_text('''
import React from "react";
import { Action, ActionPanel, List, LocalStorage } from "@raycast/api";
import { useAI, useFrecencySorting } from "@raycast/utils";
const items = [{id:"ALPHA"}, {id:"BETA"}, {id:"GAMMA"}];
export default function Command() {
  const ai = useAI("acceptance prompt", {creativity:"low"});
  const sorted = useFrecencySorting(items, {namespace:"acceptance"});
  const order = sorted.data.map(item => item.id).join(" ");
  React.useEffect(() => {
    void LocalStorage.setItem("snapshot", JSON.stringify({data:ai.data,
      loading:ai.isLoading, error:ai.error?.message, order}));
  }, [ai.data, ai.isLoading, ai.error, order]);
  const actions = React.createElement(ActionPanel, null,
    React.createElement(Action, {title:"Visit BETA", shortcut:{modifiers:["cmd"], key:"b"},
      onAction:() => sorted.visitItem(items[1])}),
    React.createElement(Action, {title:"Reset BETA", shortcut:{modifiers:["cmd"], key:"d"},
      onAction:() => sorted.resetRanking(items[1])}),
    React.createElement(Action, {title:"Reload AI", shortcut:{modifiers:["cmd"], key:"r"},
      onAction:ai.revalidate}));
  return React.createElement(List, {isLoading:ai.isLoading},
    React.createElement(List.Item, {title:(ai.isLoading?"LOADING ":"COMPLETE ") + (ai.data||"EMPTY"), actions}),
    React.createElement(List.Item, {title:"ORDER " + order}),
    ...sorted.data.map(item => React.createElement(List.Item, {key:item.id, title:item.id})));
}
''')


def wait_for(predicate, label, seconds=15):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(f"{label}; inspect {ARTIFACTS}")


def snapshot():
    try:
        return json.loads(json.loads(STORAGE.read_text())["snapshot"])
    except (FileNotFoundError, KeyError, json.JSONDecodeError):
        return {}


def osa(lines):
    subprocess.run(["osascript", "-e", 'tell application "System Events"\n' + "\n".join(lines) + "\nend tell"], check=True, stdout=subprocess.DEVNULL)


def key(code, command=False):
    osa([f"key code {code}" + (" using {command down}" if command else "")])
    time.sleep(.3)


def capture(label):
    # Allow the 25 ms bridge publish and the host render tick to reach the window.
    time.sleep(.3)
    window = subprocess.check_output([str(FIXTURE), "window", str(gui.pid)], text=True).strip()
    subprocess.run(["screencapture", "-x", "-l", window, str(ARTIFACTS / f"{label}.png")], check=True)
    print(f"PASS: {label}", flush=True)


def launch():
    global gui
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    time.sleep(1.3)
    osa([f"set p to first application process whose unix id is {gui.pid}",
         "set frontmost of p to true", "delay 0.3", 'perform action "AXRaise" of window 1 of p',
         "delay 0.3", 'keystroke "a" using {command down}',
         'keystroke "Utils Hooks Acceptance"'])
    time.sleep(.4)
    key(36)


def stop():
    global gui
    if gui is not None:
        gui.terminate()
        gui.wait(timeout=10)
        gui = None


try:
    subprocess.run([str(FIXTURE), "source", "com.apple.keylayout.ABC"], check=True)
    subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=ENV, check=True)
    first = queue.Queue()
    scenarios.put(first)
    launch()
    wait_for(lambda: len(requests) == 1, "AI host request")
    assert requests[0]["temperature"] == .3
    first.put("STREAM")
    wait_for(lambda: snapshot().get("data") == "STREAM" and snapshot().get("loading"), "first visible chunk")
    capture("stream-partial")
    first.put(" ACCEPTED")
    first.put(None)
    wait_for(lambda: snapshot().get("data") == "STREAM ACCEPTED" and not snapshot().get("loading"), "complete answer")
    capture("stream-complete")
    key(11, True)
    wait_for(lambda: snapshot().get("order") == "BETA ALPHA GAMMA", "visit ranking")
    capture("ranking-visited")
    stop()
    second = queue.Queue()
    scenarios.put(second)
    launch()
    wait_for(lambda: len(requests) == 2, "reopened command request")
    second.put("REOPENED")
    second.put(None)
    wait_for(lambda: snapshot().get("data") == "REOPENED" and not snapshot().get("loading"), "reopened answer")
    assert snapshot()["order"] == "BETA ALPHA GAMMA"
    capture("ranking-persisted-after-restart")
    key(2, True)
    wait_for(lambda: snapshot().get("order") == "ALPHA BETA GAMMA", "reset ranking")
    capture("ranking-reset")
    scenarios.put("error")
    key(48)
    key(48)
    key(36)
    wait_for(lambda: len(requests) == 3, "reload action request")
    wait_for(lambda: snapshot().get("error") and not snapshot().get("loading"), "provider failure")
    capture("provider-error")
    retry = queue.Queue()
    scenarios.put(retry)
    # The launcher is 700 x 600 points; click the visible inline Retry button.
    subprocess.run([str(FIXTURE), "click-window", str(gui.pid), "100", "463"], check=True)
    wait_for(lambda: len(requests) == 4, "toast Retry request")
    retry.put("RECOVERED")
    retry.put(None)
    wait_for(lambda: snapshot().get("data") == "RECOVERED" and not snapshot().get("loading"), "retry answer")
    assert not snapshot().get("error")
    capture("provider-recovered")
    print(f"Artifacts: {ARTIFACTS}", flush=True)
finally:
    stop()
    server.shutdown()
    server.server_close()
    log.close()
    subprocess.run([str(FIXTURE), "source", original_source], check=True)
