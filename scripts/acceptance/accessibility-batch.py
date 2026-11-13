#!/usr/bin/env python3
"""Exercise consecutive AX focus/value requests against one disposable XCast process."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import signal
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
parser = argparse.ArgumentParser()
parser.add_argument('--binary', default=os.environ.get('BINARY', str(ROOT / 'target/debug/xcast-desktop')))
args = parser.parse_args()
binary = str(Path(args.binary).resolve())
out = Path(tempfile.mkdtemp(prefix='xcast-ax-batch-', dir='/tmp')).resolve()
ext = out / 'extension'
(ext / 'dist').mkdir(parents=True)
(ext / 'package.json').write_text(json.dumps({'name': 'ax-batch-acceptance', 'type': 'module', 'commands': [{'name': 'test', 'title': 'AX Batch Acceptance', 'mode': 'view'}]}))
(ext / 'dist/test.js').write_text('''
import React from 'react';
import {Form, LocalStorage} from '@raycast/api';
export default function Command() {
 const [first,setFirst]=React.useState('A');
 const [second,setSecond]=React.useState('B');
 React.useEffect(()=>{void LocalStorage.setItem('state',JSON.stringify({first,second}));},[first,second]);
 return React.createElement(Form,null,
  React.createElement(Form.TextField,{id:'first',title:'First',value:first,onChange:setFirst}),
  React.createElement(Form.TextField,{id:'second',title:'Second',value:second,onChange:setSecond}));
}
''')
source = out / 'ax.swift'
source.write_text(r'''
import AppKit
import ApplicationServices
let args = CommandLine.arguments
let session = CGSessionCopyCurrentDictionary() as? [String: Any]
let locked = (session?["CGSSessionScreenIsLocked"] as? Bool) == true ||
             (session?["kCGSSessionScreenIsLocked"] as? Bool) == true
guard !locked else { fputs("macOS session is locked\n", stderr); exit(2) }
guard AXIsProcessTrusted() else { fputs("Accessibility permission missing\n", stderr); exit(2) }
if args.count == 2 && args[1] == "--check" { exit(0) }
guard args.count >= 4, let pid = Int32(args[1]) else { exit(2) }
func attr(_ node: AXUIElement, _ key: String) -> CFTypeRef? {
    var value: CFTypeRef?
    AXUIElementCopyAttributeValue(node, key as CFString, &value)
    return value
}
func find(_ node: AXUIElement, _ label: String, _ depth: Int = 0) -> AXUIElement? {
    if depth > 30 { return nil }
    if [kAXTitleAttribute, kAXDescriptionAttribute, kAXIdentifierAttribute].contains(where: { attr(node, $0) as? String == label }) { return node }
    for child in attr(node, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
        if let found = find(child, label, depth + 1) { return found }
    }
    return nil
}
let app = AXUIElementCreateApplication(pid)
let windows = attr(app, kAXWindowsAttribute) as? [AXUIElement] ?? []
guard let target = windows.lazy.compactMap({ find($0, args[3]) }).first else { exit(3) }
let focus = AXUIElementSetAttributeValue(target, kAXFocusedAttribute as CFString, kCFBooleanTrue)
guard focus == .success else { fputs("focus failed: \(focus.rawValue)\n", stderr); exit(4) }
if args[2] == "batch" {
    guard args.count == 5 else { exit(2) }
    let result = AXUIElementSetAttributeValue(target, kAXValueAttribute as CFString, args[4] as CFString)
    guard result == .success else { fputs("set failed: \(result.rawValue)\n", stderr); exit(5) }
}
''')
ax = out / 'ax'
env = {key: value for key, value in os.environ.items() if key not in ('XCAST_EXTENSIONS_URL', 'XCAST_EXTENSIONS_TOKEN')}
env.update({'XCAST_DATA_DIR': str(out / 'data'), 'XCAST_DEV_LAUNCH': 'AX Batch Acceptance'})
storage = out / 'data/extensions' / hashlib.sha256(str(ext).encode()).hexdigest() / 'storage.json'
def state():
    try:
        return json.loads(json.loads(storage.read_text()).get('state', '{}'))
    except (OSError, ValueError, TypeError):
        return {}
def wait(predicate, label, timeout=20):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(f'{label}; state={state()}; artifacts={out}')

gui = None
try:
    subprocess.run(['swiftc', str(source), '-o', str(ax)], check=True)
    subprocess.run([str(ax), '--check'], check=True)
    subprocess.run([binary, 'extension-add', str(ext)], env=env, check=True)
    with (out / 'launcher.log').open('w') as log:
        gui = subprocess.Popen([binary], env=env, stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
    wait(lambda: state().get('second') == 'B', 'initial fixture')
    for i in range(10):
        subprocess.run([str(ax), str(gui.pid), 'focus', 'First'], check=True)
        time.sleep(.4)
        value = f'batch-value-{i}'
        subprocess.run([str(ax), str(gui.pid), 'batch', 'Second', value], check=True)
        wait(lambda: state().get('second') == value, f'batch {i + 1}', timeout=3)
    print(f'PASS: 10 focus/value batches; artifacts {out}', flush=True)
finally:
    if gui is not None:
        try:
            os.killpg(gui.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        try:
            gui.wait(timeout=5)
        except subprocess.TimeoutExpired:
            os.killpg(gui.pid, signal.SIGKILL)
            gui.wait()
    print(f'Artifacts: {out}', flush=True)
