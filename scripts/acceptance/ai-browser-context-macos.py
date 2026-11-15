#!/usr/bin/env python3
"""Exercise AI browser preview against owned Chromium and loopback fixtures on macOS."""
import argparse
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import shlex
import shutil
import signal
import socket
import subprocess
import tempfile
import threading
import time
import uuid

ROOT = Path(__file__).resolve().parents[2]
p = argparse.ArgumentParser()
p.add_argument('binary', type=Path)
p.add_argument('--browser', type=Path)
p.add_argument('--stub', action='store_true')
p.add_argument('--output', required=True, type=Path)
a = p.parse_args()
binary, out = a.binary.resolve(strict=True), a.output.resolve()
browser = a.browser.resolve(strict=True) if a.browser else None
if not a.stub and browser is None: p.error('--browser required unless --stub')
out.mkdir(parents=True, exist_ok=True)
requests, errors = [], []
state = {'text': 'ORIGINAL fixture body', 'gets': []}

class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_): pass
    def do_GET(self):
        state['gets'].append(self.path)
        if self.path == '/state':
            payload = state['text'].encode()
            kind = 'text/plain'
        elif self.path == '/fixture':
            payload = b'''<!doctype html><html><body><main><h1>Fixture Heading</h1><p id="content">ORIGINAL fixture body</p><p class="pick">Selected fixture</p></main><script>setInterval(async()=>{document.querySelector('#content').textContent=await (await fetch('/state')).text()},200)</script></body></html>'''
            kind = 'text/html'
        else:
            self.send_error(404); return
        self.send_response(200); self.send_header('Content-Type', kind); self.send_header('Content-Length', str(len(payload))); self.end_headers(); self.wfile.write(payload)
    def do_POST(self):
        try:
            assert self.path == '/v1/chat/completions', self.path
            body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
            assert self.headers.get('Authorization') == 'Bearer fixture-secret'
            requests.append(body)
            self.send_response(200); self.send_header('Content-Type', 'text/event-stream'); self.end_headers()
            self.wfile.write(b'data: {"choices":[{"delta":{"content":"fixture reply"}}]}\n\ndata: [DONE]\n\n'); self.wfile.flush()
        except Exception as e: errors.append(repr(e))

server = ThreadingHTTPServer(('127.0.0.1', 0), Handler)
threading.Thread(target=server.serve_forever, daemon=True).start()
def run(*args, **kwargs):
    return subprocess.run(list(map(str, args)), check=True, capture_output=True, text=True, **kwargs).stdout.strip()
def wait(check, label, seconds=30):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if check(): return
        time.sleep(.1)
    raise AssertionError(label)
def stop(proc):
    if proc is not None and proc.poll() is None:
        os.killpg(proc.pid, signal.SIGTERM)
        try: proc.wait(timeout=10)
        except subprocess.TimeoutExpired: os.killpg(proc.pid, signal.SIGKILL); proc.wait(timeout=5)

with tempfile.TemporaryDirectory(prefix='xcast-ai-browser-') as temp:
    base = Path(temp); data = base / 'data'; data.mkdir()
    ax = base / 'ax'; window_helper = base / 'window-helper'; native_pid = base / 'native.pid'
    service = 'dev.xcast.acceptance.' + uuid.uuid4().hex
    env = dict(os.environ, XCAST_DATA_DIR=str(data), XCAST_LANGUAGE='en', XCAST_SAAS_KEYCHAIN_SERVICE=service)
    for key in ('XCAST_DEV_LAUNCH', 'XCAST_SYNC_URL', 'XCAST_SYNC_TOKEN', 'XCAST_FILE_SEARCH_ROOTS'): env.pop(key, None)
    (data / 'launcher-settings.json').write_text('{"hotkey":"ctrl+alt+meta+F16"}')
    (data / 'file-search.json').write_text(json.dumps([str(base)]))
    run('swiftc', ROOT / 'scripts/acceptance/native-ax.swift', '-o', ax); run(ax, '--check-input')
    run('swiftc', ROOT / 'scripts/acceptance/text-expansion-fixture.swift', '-o', window_helper)
    config = Path(run(binary, 'ai-provider', 'init', env=env))
    config.write_text(json.dumps({'protocol':'openai','base_url':f'http://127.0.0.1:{server.server_port}/v1','model':'fixture-model','api_key':'fixture-secret'})); config.chmod(0o600)
    wrapper = base / 'native-host.sh'
    host_script = base / 'native-host-debug.mjs'
    source = (ROOT / 'browser/native-host.mjs').read_text().removeprefix('#!/usr/bin/env node\n')
    debug_log = str(out / 'native-host.log')
    source = 'import { appendFileSync } from \"node:fs\";\nconst trace = text => appendFileSync(' + json.dumps(debug_log) + ', text + \"\\n\");\n' + source
    source = source.replace("process.stdin.on('data', chunk => {", "process.stdin.on('data', chunk => { trace('stdin bytes: ' + chunk.length);")
    source = source.replace("socket.on('data', chunk => {", "socket.on('data', chunk => { trace('socket request: ' + chunk.toString('utf8'));")
    source = source.replace("socket.on('error', () => process.exit(1));", "socket.on('error', e => { trace('socket error: ' + e); process.exit(1); });")
    source = source.replace('process.stdout.write(header);', "trace('frame payload length: ' + payload.length); trace('header write: ' + process.stdout.write(header));")
    source = source.replace('process.stdout.write(payload);', "trace('payload write: ' + process.stdout.write(payload));")
    host_script.write_text(source)
    wrapper.write_text(f'#!/bin/sh\necho $$ > {shlex.quote(str(native_pid))}\nexec {shlex.quote(run("which", "node"))} {shlex.quote(str(host_script))}\n'); wrapper.chmod(0o700)
    profile = base / 'chromium-profile'; host = profile / 'NativeMessagingHosts'; host.mkdir(parents=True)
    (host / 'com.xcast.browser.json').write_text(json.dumps({'name':'com.xcast.browser','description':'XCast test host','path':str(wrapper),'type':'stdio','allowed_origins':['chrome-extension://gfoncphelbnhancjlplelbogdgbekimj/']}))
    extension = base / 'extension'
    shutil.copytree(ROOT / 'browser/chrome', extension)
    worker = extension / 'service-worker.js'
    code = worker.read_text().replace('connection.onMessage.addListener(async request => {', "connection.onMessage.addListener(async request => { console.log('XCAST RECEIVED', JSON.stringify(request));")
    code = code.replace('if (port === connection) connection.postMessage({ id: request.id, ok: true, value });', "console.log('XCAST REPLY', JSON.stringify(value)); if (port === connection) connection.postMessage({ id: request.id, ok: true, value });")
    code = code.replace('} catch (error) {', "} catch (error) { console.log('XCAST ERROR', String(error));")
    code = code.replace('async function getContentBatch(options) {', "async function getContentBatch(options) { console.error('XCAST BATCH ENTER');")
    code = code.replace("  if (!Number.isSafeInteger(tab?.id) || tab.id < 0) throw new Error('no active browser tab');\n  return extractContent(tab.id, options.requests, 40000);", "  console.error('XCAST TAB', JSON.stringify(tab)); if (!Number.isSafeInteger(tab?.id) || tab.id < 0) throw new Error('no active browser tab');\n  return extractContent(tab.id, options.requests, 40000);")
    code = code.replace('  if (!Array.isArray(result)', "  console.error('XCAST EXTRACT DONE'); if (!Array.isArray(result)")
    worker.write_text(code)
    bridge_requests = []
    bridge = None
    gui = chrome = None
    with (out / 'launcher.log').open('w') as log, (out / 'browser.log').open('w') as browserlog:
        try:
            gui = subprocess.Popen([str(binary)], env=env, stdout=log, stderr=log, start_new_session=True)
            def rows():
                result = subprocess.run([str(ax), str(gui.pid)], capture_output=True, text=True)
                return json.loads(result.stdout) if result.returncode == 0 else []
            def find(key): return next((r for r in rows() if key in (r.get('id'),r.get('title'),r.get('label'))), {})
            def press(key): run(ax, gui.pid, 'press', key)
            def set_(key, value):
                run(ax, gui.pid, 'set', key, value)
                wait(lambda: find(key).get('value') == value, 'field value: '+key)
            def action(name):
                press('actions'); wait(lambda: find(name), 'action: '+name); press(name)
            def capture(name):
                (out / (name + '.json')).write_text(json.dumps(rows(), ensure_ascii=False, indent=2))
                window = run(window_helper, 'window', gui.pid)
                run('screencapture', '-x', '-l', window, out / (name + '.png'))
            wait(lambda: find('settings'), 'launcher')
            if a.stub:
                wait(lambda: (data / 'browser.sock').exists(), 'browser socket')
                bridge = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM); bridge.connect(str(data / 'browser.sock'))
                def respond():
                    with bridge.makefile('rwb') as io:
                        for line in io:
                            request = json.loads(line); bridge_requests.append(request)
                            values = {'markdown':'# Fixture Heading\n\n' + state['text'], 'text':'Fixture Heading\n' + state['text'], 'html':'<html><body>' + state['text'] + '</body></html>'}
                            result = ['Selected fixture' if item.get('cssSelector') else values[item['format']] for item in request['options']['requests']]
                            io.write((json.dumps({'id':request['id'], 'ok':True, 'value':result})+'\n').encode()); io.flush()
                threading.Thread(target=respond, daemon=True).start(); time.sleep(1)
            else:
                chrome = subprocess.Popen([str(browser), f'--user-data-dir={profile}', '--no-first-run', '--no-default-browser-check', '--disable-background-networking', '--no-proxy-server', '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1', '--disable-features=AsyncDns,DnsOverHttps', '--enable-logging=stderr', '--v=1', f'--disable-extensions-except={extension}', f'--load-extension={extension}', f'http://127.0.0.1:{server.server_port}/fixture'], env=env, stdout=browserlog, stderr=browserlog, start_new_session=True)
                wait(native_pid.exists, 'native host connection'); wait(lambda: '/state' in state['gets'], 'fixture page script ready'); time.sleep(1)
            set_('input', 'AI Commands'); wait(lambda: find('entry:xcast:ai-commands').get('selected'), 'AI Commands entry'); press('entry:xcast:ai-commands')
            wait(lambda: find('field:1'), 'AI form')
            prompt = '{argument name="topic"} | {browser-tab} | {browser-tab format="text"} | {browser-tab format="html"} | {browser-tab format="text" selector=".pick"} | {browser-tab}'
            set_('field:1', prompt); action('Prepare AI Command Preview…')
            wait(lambda: find('field:0'), 'arguments'); set_('field:0', 'literal {browser-tab}')
            assert not requests and not bridge_requests, 'request during preparation'
            press('submit'); wait(lambda: find('actions') and 'ORIGINAL fixture body' in json.dumps(rows()), 'browser preview')
            capture('preview'); assert not requests, 'network request during preview'
            if a.stub:
                assert len(bridge_requests) == 1 and len(bridge_requests[0]['options']['requests']) == 4, bridge_requests
                (out / 'bridge-requests.json').write_text(json.dumps(bridge_requests, indent=2))
            state['text'] = 'CHANGED fixture body'; time.sleep(1)
            press('submit'); wait(lambda: len(requests) == 1, 'send')
            sent = requests[0]['messages'][-1]['content']
            assert 'ORIGINAL fixture body' in sent and 'CHANGED fixture body' not in sent, sent
            assert 'literal {browser-tab}' in sent and '# Fixture Heading' in sent and '<html' in sent and 'Selected fixture' in sent, sent
            if a.stub: assert len(bridge_requests) == 1, bridge_requests
            assert not errors, errors
            (out / 'requests.json').write_text(json.dumps(requests, ensure_ascii=False, indent=2))
            print('PASS: ' + ('controlled bridge' if a.stub else 'live Chromium') + ' default Markdown, text, HTML, selector, repeated spec and opaque argument', flush=True)
            print('PASS: prepare and preview made no provider request; Send used frozen preview after fixture change', flush=True)
        except Exception:
            failure_rows = [row for row in rows() if not str(row.get('id', '')).startswith('entry:')] if gui else []
            (out / 'failure.json').write_text(json.dumps({'ax':failure_rows, 'requests':requests, 'errors':errors, 'fixture_gets':state['gets']}, ensure_ascii=False, indent=2))
            raise
        finally:
            if bridge: bridge.close()
            stop(chrome); stop(gui); server.shutdown()
            subprocess.run(['security','delete-generic-password','-s',service,'-a','ai-history-key:'+hashlib.sha256(str(data / 'ai-conversations.json').encode()).hexdigest()], capture_output=True)
