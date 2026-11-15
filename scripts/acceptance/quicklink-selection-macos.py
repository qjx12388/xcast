#!/usr/bin/env python3
"""Exercise Quicklink selected-text capture through an owned macOS URL receiver."""
import json
import signal
import os
from pathlib import Path
import plistlib
import sqlite3
import subprocess
import sys
import tempfile
import time
from urllib.parse import quote

HERE = Path(__file__).resolve().parent
BINARY = Path(sys.argv[1]).resolve(strict=True)
ROOT = Path(tempfile.mkdtemp(prefix='xcast-quicklink-selection-'))
DATA = ROOT / 'data'; DATA.mkdir()
ENV = dict(os.environ, XCAST_DATA_DIR=str(DATA), XCAST_LANGUAGE='en', XCAST_HOTKEY='ctrl+alt+k')
AX = ROOT / 'native-ax'
EDITOR_APP = ROOT / 'Selection Editor.app/Contents'
EDITOR = EDITOR_APP / 'MacOS/editor'
RECEIVER_APP = ROOT / 'URL Receiver.app'
RECEIVER = RECEIVER_APP / 'Contents/MacOS/receiver'
RESULT = ROOT / 'editor.txt'
CALLS = ROOT / 'urls.txt'
LOG = (ROOT / 'launcher.log').open('w')
editor = launcher = receiver = None
original_source = None

def run(*args, **kw):
    return subprocess.run([str(x) for x in args], check=True, **kw)

def wait(predicate, message, seconds=20):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate(): return
        time.sleep(.1)
    raise AssertionError(message)

def rows(pid):
    p = subprocess.run([str(AX), str(pid)], capture_output=True, text=True)
    return json.loads(p.stdout) if p.returncode == 0 else []

def foreground(pid):
    p = subprocess.run(['osascript', '-e', 'tell application "System Events" to get unix id of first application process whose frontmost is true'], capture_output=True, text=True)
    return p.returncode == 0 and p.stdout.strip() == str(pid)

def activate(pid):
    run('osascript', '-e', f'tell application "System Events" to set frontmost of first application process whose unix id is {pid} to true', capture_output=True)
    wait(lambda: foreground(pid), 'owned app did not become foreground')

def type_owned(proc, value):
    assert proc.poll() is None and foreground(proc.pid), 'owned app not foreground'
    run(EDITOR, 'type', value, '--session-tap')

def selected(value):
    activate(editor.pid)
    assert any(r.get('role') == 'AXTextArea' and r.get('focused') for r in rows(editor.pid)), 'owned editor not focused'
    run('osascript', '-e', 'tell application "System Events" to keystroke "a" using command down', '-e', 'tell application "System Events" to key code 51')
    wait(lambda: RESULT.read_text() == '', 'could not clear editor')
    if value:
        type_owned(editor, value)
        wait(lambda: RESULT.read_text() == value, 'editor text mismatch')
        run('osascript', '-e', 'tell application "System Events" to keystroke "a" using command down')
        expected = len(value.encode('utf-16-le')) // 2
        wait(lambda: any(r.get('role') == 'AXTextArea' and r.get('selection') == [0, expected] for r in rows(editor.pid)), 'editor selection unavailable')

def opened():
    return CALLS.read_text().splitlines() if CALLS.exists() else []

def start():
    global launcher
    launcher = subprocess.Popen([str(BINARY)], env=ENV, stdout=LOG, stderr=subprocess.STDOUT)
    wait(lambda: any(r.get('id') == 'input' for r in rows(launcher.pid)), 'launcher input unavailable')

def stop():
    global launcher
    if launcher and launcher.poll() is None:
        launcher.terminate(); launcher.wait(timeout=10)
    launcher = None

def search_and_open(name, entry):
    run(AX, launcher.pid, 'set', 'input', name, capture_output=True)
    wait(lambda: any(r.get('id') == 'entry:' + entry for r in rows(launcher.pid)), 'entry unavailable: ' + name)
    run(AX, launcher.pid, 'press', 'entry:' + entry, capture_output=True)

def expect_url(n, expected, label):
    wait(lambda: len(opened()) == n, label + ': no URL delivered')
    assert opened()[-1] == expected, (opened()[-1], expected)
    print('PASS:', label, repr(expected), flush=True)

try:
    EDITOR.parent.mkdir(parents=True); RECEIVER.parent.mkdir(parents=True)
    run('swiftc', HERE / 'native-ax.swift', '-o', AX)
    run(AX, '--check-input')
    run('swiftc', HERE / 'text-expansion-fixture.swift', '-o', EDITOR)
    run('swiftc', HERE / 'quicklink-url-receiver.swift', '-o', RECEIVER)
    with (EDITOR_APP / 'Info.plist').open('wb') as f:
        plistlib.dump({'CFBundleIdentifier':'app.xcast.selection-editor', 'CFBundleExecutable':'editor', 'CFBundleName':'Selection Editor', 'CFBundlePackageType':'APPL'}, f)
    with (RECEIVER_APP / 'Contents/Info.plist').open('wb') as f:
        plistlib.dump({'CFBundleIdentifier':'app.xcast.url-receiver', 'CFBundleExecutable':'receiver', 'CFBundleName':'URL Receiver', 'CFBundlePackageType':'APPL', 'XCastCapturePath':str(CALLS), 'CFBundleURLTypes':[{'CFBundleURLSchemes':['https']}]}, f)
    original_source = subprocess.check_output([str(EDITOR), 'source'], text=True).strip()
    print('Original input source:', original_source, flush=True)
    (DATA / 'launcher-settings.json').write_text(json.dumps({'hotkey': 'ctrl+alt+k'}))
    # Verify the explicitly addressed receiver, which records URLs without loading them.
    run('/usr/bin/open', '-a', RECEIVER_APP, 'https://example.invalid/control')
    wait(lambda: opened() == ['https://example.invalid/control'], 'owned URL receiver unavailable')
    CALLS.unlink()
    editor = subprocess.Popen([str(EDITOR), 'editor', str(RESULT)])
    wait(RESULT.exists, 'editor unavailable')
    activate(editor.pid)
    run(EDITOR, 'source', 'com.apple.keylayout.ABC')
    run(BINARY, 'text-expansion', 'status', env=ENV, capture_output=True)
    templates = {
        'sel-immediate': ('Selection Immediate', 'https://example.invalid/?q={selection}'),
        'sel-raw': ('Selection Raw', 'https://example.invalid/?q={selection | raw}'),
        'sel-arg': ('Selection Argument', 'https://example.invalid/?s={selection}&a={argument name="query"}&d={argument name="fallback" default="default & value"}'),
        'sel-missing': ('Selection Missing', 'https://example.invalid/?q={selection}'),
    }
    db = DATA / 'xcast.sqlite'
    with sqlite3.connect(db) as conn:
        for key, (title, template) in templates.items():
            conn.execute('INSERT INTO entries(id,title,kind,target) VALUES(?,?,?,?)', (key, title, 'quicklink', template))
            conn.execute('INSERT INTO quicklink_metadata(id,application) VALUES(?,?)', (key, str(RECEIVER_APP)))
    value = '雪 &/%😀'
    selected(value); start(); search_and_open('Selection Immediate', 'sel-immediate')
    expect_url(1, 'https://example.invalid/?q=' + quote(value, safe=''), 'Unicode and reserved selection encoded once')
    stop()
    selected('a&b=2'); start(); search_and_open('Selection Raw', 'sel-raw')
    expect_url(2, 'https://example.invalid/?q=a&b=2', 'raw selection')
    stop()
    selected(value); start(); search_and_open('Selection Argument', 'sel-arg')
    wait(lambda: any(r.get('id') == 'argument:0' for r in rows(launcher.pid)), 'argument form unavailable')
    # Update the launcher's global selection using the real registered hotkey while the form exists.
    selected('changed selection')
    run('osascript', '-e', 'tell application "System Events" to keystroke "k" using {control down, option down}')
    wait(lambda: foreground(launcher.pid), 'launcher did not reactivate after selection change')
    assert any(r.get('id') == 'argument:0' for r in rows(launcher.pid)), 'argument form lost after reactivation'
    type_owned(launcher, 'A &/%{selection}')
    run(EDITOR, 'key-code', '36', '--session-tap')
    # The second argument uses its default; submit it without edits.
    time.sleep(.3)
    assert foreground(launcher.pid), 'launcher lost focus before default submission'
    run(EDITOR, 'key-code', '36', '--session-tap')
    expect_url(3, 'https://example.invalid/?s=' + quote(value, safe='') + '&a=' + quote('A &/%{selection}', safe='') + '&d=' + quote('default & value', safe=''), 'frozen selection, literal argument and default')
    stop()
    selected(''); start(); search_and_open('Selection Missing', 'sel-missing')
    time.sleep(1)
    assert len(opened()) == 3, 'missing selection opened a URL'
    print('PASS: missing selection does not open a URL', flush=True)
    with sqlite3.connect(db) as conn:
        for key, (_, template) in templates.items():
            assert conn.execute('SELECT target FROM entries WHERE id=?', (key,)).fetchone()[0] == template
    print('PASS: original Quicklink templates remain saved', flush=True)
finally:
    stop()
    if editor and editor.poll() is None: editor.terminate(); editor.wait(timeout=10)
    if original_source:
        run(EDITOR, 'source', original_source)
        wait(lambda: subprocess.check_output([str(EDITOR), 'source'], text=True).strip() == original_source, 'input source restore timed out')
        print('PASS: original input source restored', original_source, flush=True)
    # Terminate only the owned receiver by matching its executable path.
    candidates = subprocess.run(['pgrep', '-f', ROOT.name], capture_output=True, text=True).stdout.splitlines()
    for candidate in candidates:
        command = subprocess.run(['ps', '-p', candidate, '-o', 'command='], capture_output=True, text=True).stdout.strip()
        if command and os.path.realpath(command) == os.path.realpath(RECEIVER):
            os.kill(int(candidate), signal.SIGTERM)
    print('PASS: owned processes stopped', flush=True)
    LOG.close()
    print('Acceptance artifacts:', ROOT, flush=True)
