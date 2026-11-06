#!/usr/bin/env python3
"""Isolated real-window acceptance for Detail markdown link hit targets.

This fixture uses a loopback HTTP spy.  It records each URL opened by the
metadata-link control and OCRs the screenshot to prove the rendered text.
No external host is contacted.
"""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-markdown-links-", dir="/tmp"))
EXTENSION = ARTIFACTS / "extension"
EXTENSION.joinpath("dist").mkdir(parents=True)
requests = []


class Spy(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        requests.append(self.path)
        body = b"ok"
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


server = ThreadingHTTPServer(("127.0.0.1", 0), Spy)
threading.Thread(target=server.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{server.server_port}"
EXTENSION.joinpath("package.json").write_text(json.dumps({
    "name": "markdown-links-acceptance", "type": "module",
    "commands": [{"name": "links", "title": "Markdown Links Acceptance", "mode": "view"}],
}))
EXTENSION.joinpath("dist/links.js").write_text(f'''
import React from 'react';
import {{Detail}} from '@raycast/api';
export default function Command() {{
  return React.createElement(Detail, {{markdown:
    'Click [one]({base}/one) or [two]({base}/two).\\n\\n' +
    '| Column | Link |\\n| --- | --- |\\n| row | [table]({base}/table) |'}});
}}
''')
FIXTURE = ARTIFACTS / "input-fixture"
CALLBACK = ARTIFACTS / "window-helper"
for source, output in [("text-expansion-fixture.swift", FIXTURE), ("oauth-callback.swift", CALLBACK)]:
    subprocess.run(["swiftc", str(Path(__file__).with_name(source)), "-o", str(output)], check=True)
subprocess.run([str(CALLBACK), "--check"], check=True)
ENV = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data"),
       "XCAST_DEV_LAUNCH": "Markdown Links Acceptance"}
log = (ARTIFACTS / "launcher.log").open("w")
gui = None


def wait_for(predicate, label, seconds=20):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(f"{label}; inspect {ARTIFACTS}")


def osa(body):
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set targetProcess to first application process whose unix id is {gui.pid}
set frontmost of targetProcess to true
{body}
end tell'''], check=True, stdout=subprocess.DEVNULL)


def screenshot_text():
    window = subprocess.check_output([str(FIXTURE), "window", str(gui.pid)], text=True).strip()
    image = ARTIFACTS / "markdown-links.png"
    subprocess.run(["screencapture", "-x", "-l", window, str(image)], check=True)
    return subprocess.check_output([str(CALLBACK), "--read", str(image)], text=True)


try:
    subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=ENV, check=True)
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(FIXTURE), "window", str(gui.pid)], capture_output=True).returncode == 0,
             "window creation")
    osa('perform action "AXRaise" of window 1 of targetProcess')
    wait_for(lambda: all(value in screenshot_text() for value in ["one", "two", "table"]),
             "markdown links visible")
    # Relative positions are stable for this fixed Detail fixture.  First
    # click plain text and prove the controlled HTTP spy remains untouched.
    subprocess.run([str(FIXTURE), "click-window", str(gui.pid), "25", "125"], check=True)
    time.sleep(.3)
    assert requests == [], f"non-link text unexpectedly opened a URL: {requests}"
    for label, x, y in [("first", 75, 125), ("second", 125, 125), ("table", 335, 210)]:
        subprocess.run([str(FIXTURE), "click-window", str(gui.pid), str(x), str(y)], check=True)
        (ARTIFACTS / f"clicked-{label}").write_text(f"{x},{y}\n")
    wait_for(lambda: all(path in requests for path in ["/one", "/two", "/table"]),
             "all three metadata link URLs observed")
    assert requests.count("/one") == requests.count("/two") == requests.count("/table") == 1
    print(f"PASS: Detail markdown rendered; non-link ignored; HTTP spy observed /one /two /table; artifacts {ARTIFACTS}")
finally:
    if gui is not None:
        gui.terminate()
        gui.wait(timeout=10)
    server.shutdown()
    server.server_close()
    log.close()
