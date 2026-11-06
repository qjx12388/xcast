#!/usr/bin/env python3
"""Exercise BrowserExtension through a real isolated Chromium Native Messaging session.

Run with --browser pointing at a Chromium executable. Requires Accessibility and
screen recording permission. It uses an isolated Chromium profile and removes
only processes it creates.
"""
import argparse
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import shlex
import shutil
import signal
import subprocess
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"
ARTIFACTS = Path(tempfile.mkdtemp(prefix="xcast-chromium-acceptance-", dir="/tmp")).resolve()
EXTENSION = ARTIFACTS / "extension"
(EXTENSION / "dist").mkdir(parents=True)
HELPER = ARTIFACTS / "window-helper"
OCR = ARTIFACTS / "ocr-helper"
parser = argparse.ArgumentParser()
parser.add_argument("--browser", type=Path, required=True, help="Chromium executable")
args = parser.parse_args()
if not args.browser.is_file():
    raise SystemExit(f"Browser executable missing: {args.browser}")
node = shutil.which("node")
if not node:
    raise SystemExit("Node is required")

class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        page = b"<!doctype html><html><head><title>XCast Browser Fixture</title></head><body><main><h1>Chromium Bridge Fixture</h1><p>Native messaging acceptance marker</p></main></body></html>"
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(page)))
        self.end_headers()
        self.wfile.write(page)
    def log_message(self, *_):
        pass

server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
threading.Thread(target=server.serve_forever, daemon=True).start()
url = f"http://127.0.0.1:{server.server_port}/fixture"
(EXTENSION / "package.json").write_text(json.dumps({"name": "browser-chromium-acceptance", "type": "module", "commands": [{"name": "browser", "title": "Chromium Browser Acceptance", "mode": "view"}]}))
(EXTENSION / "dist/browser.js").write_text(f'''\
import React from 'react';
import {{BrowserExtension, Detail, environment, LocalStorage}} from '@raycast/api';
const url = {json.dumps(url)};
export default function Command() {{
  const [status, setStatus] = React.useState('WAITING');
  React.useEffect(() => {{ void (async () => {{
    try {{
      const access = environment.canAccess(BrowserExtension);
      const tabs = await BrowserExtension.getTabs();
      const tab = tabs.find(item => item.url === url);
      if (!tab) throw new Error('fixture tab missing');
      const html = await BrowserExtension.getContent({{format: 'html', tabId: tab.id}});
      const text = await BrowserExtension.getContent({{format: 'text', tabId: tab.id}});
      const markdown = await BrowserExtension.getContent({{format: 'markdown', tabId: tab.id}});
      const result = {{access, tabFound: true, html, text, markdown}};
      await LocalStorage.setItem('result', JSON.stringify(result));
      setStatus('BROWSER ACCEPTED');
    }} catch (error) {{
      await LocalStorage.setItem('result', JSON.stringify({{error: String(error?.message ?? error)}}));
      setStatus('BROWSER FAILED');
    }}
  }})(); }}, []);
  return React.createElement(Detail, {{markdown: '# ' + status}});
}}
''')
subprocess.run([node, "--check", str(EXTENSION / "dist/browser.js")], check=True)
subprocess.run(["swiftc", str(Path(__file__).with_name("text-expansion-fixture.swift")), "-o", str(HELPER)], check=True)
subprocess.run(["swiftc", str(Path(__file__).with_name("oauth-callback.swift")), "-o", str(OCR)], check=True)
subprocess.run([str(OCR), "--check"], check=True)

wrapper = ARTIFACTS / "native-host.sh"
pid_file = ARTIFACTS / "native-host.pid"
wrapper.write_text(f"#!/bin/sh\necho $$ > {shlex.quote(str(pid_file))}\nexec {shlex.quote(node)} {shlex.quote(str(ROOT / 'browser/native-host.mjs'))}\n")
wrapper.chmod(0o700)
manifest = {"name": "com.xcast.browser", "description": "XCast acceptance host", "path": str(wrapper), "type": "stdio", "allowed_origins": ["chrome-extension://gfoncphelbnhancjlplelbogdgbekimj/"]}
profile_host_dir = ARTIFACTS / "chromium-profile/NativeMessagingHosts"
profile_host_dir.mkdir(parents=True)
(profile_host_dir / "com.xcast.browser.json").write_text(json.dumps(manifest))

env = {**os.environ, "XCAST_DATA_DIR": str(ARTIFACTS / "data"), "XCAST_DEV_LAUNCH_DEBUG": "1"}
storage = ARTIFACTS / "data/extensions" / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / "storage.json"
gui = browser = None
original_source = None
log = (ARTIFACTS / "launcher.log").open("w")
browser_log = (ARTIFACTS / "browser.log").open("w")

def wait_for(predicate, label, seconds=30):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate(): return
        time.sleep(.2)
    raise AssertionError(f"{label}; inspect {ARTIFACTS}")

def snapshot():
    try: return json.loads(json.loads(storage.read_text()).get("result", "{}"))
    except (FileNotFoundError, json.JSONDecodeError): return {}

def native_host_alive():
    try:
        pid = int(pid_file.read_text())
        os.kill(pid, 0)
        return True
    except (ValueError, OSError): return False

def stop_process(proc):
    if proc is None: return
    try: os.killpg(proc.pid, signal.SIGTERM)
    except ProcessLookupError: return
    try: proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        try: os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError: pass
        proc.wait(timeout=5)

try:
    original_source = subprocess.check_output([str(HELPER), "source"], text=True).strip()
    subprocess.run([str(HELPER), "source", "com.apple.keylayout.ABC"], check=True)
    subprocess.run([str(BINARY), "extension-add", str(EXTENSION)], env=env, check=True)
    gui = subprocess.Popen([str(BINARY)], env=env, stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
    wait_for(lambda: subprocess.run([str(HELPER), "window", str(gui.pid)], capture_output=True).returncode == 0, "XCast window")
    browser = subprocess.Popen([str(args.browser), f"--user-data-dir={ARTIFACTS / 'chromium-profile'}", "--no-first-run", "--no-default-browser-check", "--enable-logging=stderr", "--v=1", f"--disable-extensions-except={ROOT / 'browser/chrome'}", f"--load-extension={ROOT / 'browser/chrome'}", url], env=env, stdout=browser_log, stderr=subprocess.STDOUT, start_new_session=True)
    wait_for(native_host_alive, "Chromium native messaging host connection")
    time.sleep(2)
    assert native_host_alive(), "Native messaging host disconnected"
    subprocess.run(["osascript", "-e", f'''tell application "System Events"
set p to first application process whose unix id is {gui.pid}
set frontmost of p to true
perform action "AXRaise" of window 1 of p
end tell'''], check=True)
    subprocess.run([str(HELPER), "click-window", str(gui.pid), "300", "40"], check=True)
    subprocess.run(["osascript", "-e", '''tell application "System Events"
keystroke "a" using command down
key code 51
keystroke "Chromium Browser Acceptance"
delay 2
key code 36
end tell'''], check=True)
    wait_for(lambda: bool(snapshot()), "BrowserExtension result")
    result = snapshot()
    (ARTIFACTS / "result.json").write_text(json.dumps(result, indent=2))
    assert not result.get("error"), result
    assert result.get("access") is True and result.get("tabFound") is True, result
    assert "Chromium Bridge Fixture" in result["html"] and "<main>" in result["html"], result
    assert "Native messaging acceptance marker" in result["text"], result
    assert "# Chromium Bridge Fixture" in result["markdown"] and "Native messaging acceptance marker" in result["markdown"], result
    def accepted_window():
        window = subprocess.check_output([str(HELPER), "window", str(gui.pid)], text=True).strip()
        image = ARTIFACTS / "browser-accepted.png"
        subprocess.run(["screencapture", "-x", "-l", window, str(image)], check=True)
        text = subprocess.check_output([str(OCR), "--read", str(image)], text=True)
        return "browser accepted" in text.lower()
    wait_for(accepted_window, "accepted result rendered in XCast window")
    print(f"PASS Chromium BrowserExtension live session: canAccess, tabs, HTML, text, Markdown; artifacts {ARTIFACTS}")
finally:
    stop_process(browser)
    stop_process(gui)
    server.shutdown()
    log.close()
    browser_log.close()
    if original_source:
        subprocess.run([str(HELPER), "source", original_source], check=True)
