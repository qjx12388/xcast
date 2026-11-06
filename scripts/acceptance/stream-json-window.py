#!/usr/bin/env python3
"""Real XCast window acceptance for streamed useStreamJSON."""
import hashlib, json, os, subprocess, tempfile, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / 'target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop'
ARTIFACTS = Path(tempfile.mkdtemp(prefix='xcast-stream-window-', dir='/tmp')).resolve()
EXTENSION = ARTIFACTS / 'extension'; (EXTENSION / 'dist').mkdir(parents=True)
FIXTURE = ARTIFACTS / 'window-helper'; CALLBACK = ARTIFACTS / 'ocr-helper'
subprocess.run(['swiftc', str(Path(__file__).with_name('text-expansion-fixture.swift')), '-o', str(FIXTURE)], check=True)
subprocess.run(['swiftc', str(Path(__file__).with_name('oauth-callback.swift')), '-o', str(CALLBACK)], check=True)
first_sent = threading.Event(); release = threading.Event(); state = {'connections': 0}

class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_): pass
    def do_GET(self):
        if self.path.startswith('/stream'):
            state['connections'] += 1; body = b'[{"id":1},'
            self.send_response(200); self.send_header('Content-Type','application/json'); self.end_headers()
            self.wfile.write(body); self.wfile.flush(); first_sent.set()
            release.wait(15); self.wfile.write(b'{"id":2}]'); self.wfile.flush(); return
        self.send_response(404); self.end_headers()

server = ThreadingHTTPServer(('127.0.0.1', 0), Provider); threading.Thread(target=server.serve_forever, daemon=True).start()
base = f'http://127.0.0.1:{server.server_port}'
ENV = {**os.environ, 'XCAST_DATA_DIR': str(ARTIFACTS / 'data'), 'XCAST_DEV_LAUNCH': 'Stream JSON Acceptance'}
storage = ARTIFACTS / 'data/extensions' / hashlib.sha256(str(EXTENSION).encode()).hexdigest() / 'storage.json'
EXTENSION.joinpath('package.json').write_text(json.dumps({'name':'stream-json-acceptance','type':'module','commands':[{'name':'stream','title':'Stream JSON Acceptance','mode':'view'}]}))
EXTENSION.joinpath('dist/stream.js').write_text(f'''import React from 'react'; import {{Action,ActionPanel,List,LocalStorage}} from '@raycast/api'; import {{useStreamJSON}} from '@raycast/utils';
const url={json.dumps(base+'/stream')}; export default function Command() {{ const h=useStreamJSON(url,{{pageSize:1}}); React.useEffect(()=>{{void LocalStorage.setItem('snapshot',JSON.stringify({{data:h.data,loading:h.isLoading,error:h.error?.message,more:h.pagination.hasMore}}));}},[h.data,h.isLoading,h.error,h.pagination.hasMore]); const actions=React.createElement(ActionPanel,null,React.createElement(Action,{{title:'More',shortcut:{{modifiers:['cmd'],key:'l'}},onAction:h.pagination.onLoadMore}}),React.createElement(Action,{{title:'Reload',shortcut:{{modifiers:['cmd'],key:'r'}},onAction:h.revalidate}})); return React.createElement(List,{{isLoading:h.isLoading}},React.createElement(List.Item,{{title:'DATA '+JSON.stringify(h.data),subtitle:'LOADING '+h.isLoading,actions}})); }}''')
gui = None; log = (ARTIFACTS/'launcher.log').open('w')
def wait_for(pred, label, seconds=20):
    end=time.monotonic()+seconds
    while time.monotonic()<end:
        if pred(): return
        time.sleep(.1)
    raise AssertionError(label)
def snapshot():
    try: return json.loads(json.loads(storage.read_text()).get('snapshot','{}'))
    except (FileNotFoundError,json.JSONDecodeError): return {}
def osa(body):
    subprocess.run(['osascript','-e',f'''tell application "System Events"\nset targetProcess to first application process whose unix id is {gui.pid}\nset frontmost of targetProcess to true\n{body}\nend tell'''],check=True,stdout=subprocess.DEVNULL)
def launch():
    global gui; gui=subprocess.Popen([str(BINARY)],env=ENV,stdout=log,stderr=subprocess.STDOUT)
    wait_for(lambda: subprocess.run([str(FIXTURE),'window',str(gui.pid)],capture_output=True).returncode==0,'window')
    osa('perform action "AXRaise" of window 1 of targetProcess'); subprocess.run([str(FIXTURE),'click-window',str(gui.pid),'300','40'],check=True)
def key(letter): osa(f'tell targetProcess to keystroke "{letter}" using command down')
def capture(label, expected):
    image = ARTIFACTS / f'{label}.png'
    def visible():
        window = subprocess.check_output([str(FIXTURE), 'window', str(gui.pid)], text=True).strip()
        subprocess.run(['screencapture', '-x', '-l', window, str(image)], check=True)
        text = subprocess.check_output([str(CALLBACK), '--read', str(image)], text=True)
        # Vision may insert spaces around JSON punctuation. State assertions
        # above establish exact data; OCR establishes the visible row.
        compact = ''.join(text.split())
        return all(''.join(value.split()) in compact for value in expected)
    wait_for(visible, label)
    print(f'PASS {label} screenshot OCR', flush=True)
try:
    subprocess.run([str(BINARY),'extension-add',str(EXTENSION)],env=ENV,check=True); launch()
    wait_for(lambda: first_sent.is_set(),'first streamed chunk')
    wait_for(lambda: snapshot().get('data') == [{'id':1}],'first item before EOF')
    capture('first-item-before-eof', ['DATA [{"id":1}]', 'LOADING true'])
    print('PASS first item visible before response EOF', flush=True)
    release.set(); wait_for(lambda: snapshot().get('loading') is False and snapshot().get('more') is True,'stream completion')
    key('l'); wait_for(lambda: snapshot().get('data') == [{'id':1},{'id':2}],'pagination')
    capture('second-item-after-cmd-l', ['DATA [{"id":1},{"id":2}]'])
    print('PASS streamed completion and pagination', flush=True)
    key('r'); wait_for(lambda: state['connections'] >= 2,'reload request'); release.set()
    print(f'PASS desktop stream-json acceptance; artifacts {ARTIFACTS}', flush=True)
finally:
    release.set()
    if gui: gui.terminate(); gui.wait(timeout=10)
    server.shutdown(); server.server_close(); log.close()
