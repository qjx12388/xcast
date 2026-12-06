#!/usr/bin/env python3
"""Native macOS cursor expansion acceptance in an owned editor and profile.

Usage: python3 scripts/acceptance/cursor-snippets.py PATH/TO/xcast-desktop
Requires Accessibility and input-monitoring grants; artifacts remain in /tmp.
The test posts input only after checking the owned editor/launcher is foreground.
"""
import json
import os
from pathlib import Path
import plistlib
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
BINARY = Path(sys.argv[1]).resolve(strict=True)
ROOT = Path(tempfile.mkdtemp(prefix='xcast-cursor-acceptance-'))
DATA = ROOT / 'data'
DATA.mkdir()
ENV = dict(os.environ, XCAST_DATA_DIR=str(DATA))
AX = ROOT / 'native-ax'
APP = ROOT / 'Cursor Fixture.app' / 'Contents'
APP.joinpath('MacOS').mkdir(parents=True)
FIXTURE = APP / 'MacOS' / 'cursor-editor'
RESULT = ROOT / 'editor.txt'
gui = editor = None
original_source = None
source_changed = False
log = ROOT.joinpath('launcher.log').open('w')


def call(*args, **kwargs):
    return subprocess.check_output([str(a) for a in args], text=True, **kwargs).strip()


def wait(check, label, seconds=20):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if check():
            return
        time.sleep(.1)
    raise AssertionError(label)


def rows(pid):
    result = subprocess.run([str(AX), str(pid)], capture_output=True, text=True, timeout=5)
    return json.loads(result.stdout) if result.returncode == 0 else []


def foreground(pid):
    result = subprocess.run(
        [
            'osascript', '-l', 'JavaScript', '-e',
            'ObjC.import("AppKit"); const app = $.NSWorkspace.sharedWorkspace.frontmostApplication; app ? String(app.processIdentifier) : ""',
        ],
        capture_output=True, text=True, timeout=5,
    )
    return result.returncode == 0 and result.stdout.strip() == str(pid)


def type_owned(process, value):
    assert process.poll() is None and foreground(process.pid), 'owned window is not foreground'
    subprocess.run([str(AX), '--check-input'], check=True, capture_output=True)
    subprocess.run([str(FIXTURE), 'type', value, '--session-tap'], check=True)


def start_editor():
    global editor
    existing = editor is not None
    if not existing:
        RESULT.unlink(missing_ok=True)
        editor = subprocess.Popen([str(FIXTURE), 'editor', str(RESULT)])
        wait(RESULT.exists, 'owned editor failed to start')
    script = f'''tell application "System Events"
        set p to first application process whose unix id is {editor.pid}
        set frontmost of p to true
        delay 0.3
        perform action "AXRaise" of window 1 of p
    end tell'''
    subprocess.run(['osascript', '-e', script], check=True, capture_output=True, text=True)
    wait(lambda: foreground(editor.pid) and any(r.get('focused') and r.get('role') == 'AXTextArea' for r in rows(editor.pid)), 'owned editor focus or accessibility unavailable')
    if existing:
        assert foreground(editor.pid), 'owned editor lost focus before reset'
        subprocess.run(['osascript', '-e', 'tell application "System Events" to keystroke "a" using command down', '-e', 'tell application "System Events" to key code 51'], check=True)
        wait(lambda: RESULT.read_text() == '', 'owned editor reset failed')
    time.sleep(.5)


def check(keyword, expanded, expected, label, argument=False):
    start_editor()
    assert call(FIXTURE, 'source') == 'com.apple.keylayout.ABC', 'input source changed after editor focus'
    type_owned(editor, keyword + ' ')
    if argument:
        wait(lambda: foreground(gui.pid) and any(r.get('id') == 'argument:0' for r in rows(gui.pid)), 'argument form unavailable')
        type_owned(gui, '{cursor}')
        assert foreground(gui.pid), 'launcher lost focus before submitting argument'
        subprocess.run([str(FIXTURE), 'key-code', '36', '--session-tap'], check=True)
        wait(lambda: foreground(editor.pid), 'editor not restored after argument submission')
    wait(lambda: RESULT.exists() and RESULT.read_text() == expanded, label + ': expansion')
    type_owned(editor, 'Z')
    wait(lambda: RESULT.read_text() == expected, label + ': insertion position')
    print('PASS: ' + label, flush=True)


try:
    subprocess.run(['swiftc', str(HERE / 'native-ax.swift'), '-o', str(AX)], check=True)
    subprocess.run([str(AX), '--check-input'], check=True)
    subprocess.run(['swiftc', str(HERE / 'text-expansion-fixture.swift'), '-o', str(FIXTURE)], check=True)
    with APP.joinpath('Info.plist').open('wb') as f:
        plistlib.dump({'CFBundleIdentifier':'app.xcast.cursor-test', 'CFBundleExecutable':FIXTURE.name, 'CFBundleName':'Cursor Fixture', 'CFBundlePackageType':'APPL'}, f)
    start_editor()  # TCC and owned focus preflight before posting events.
    original_source = call(FIXTURE, 'source')
    subprocess.run([str(FIXTURE), 'source', 'com.apple.keylayout.ABC'], check=True)
    source_changed = True
    print('Input source:', call(FIXTURE, 'source'), flush=True)
    entries = [
        ('Begin', '{cursor}😀e\u0301尾', ';cb'),
        ('Middle', '😀e\u0301{cursor}尾', ';cm'),
        ('End', '😀e\u0301尾{cursor}', ';ce'),
        ('Child', '😀{cursor}e\u0301', None),
        ('Reference', 'A{snippet name="Child"}尾', ';cr'),
        ('Argument', 'A{argument name="value"}{cursor}尾', ';ca'),
    ]
    for name, body, keyword in entries:
        call(BINARY, 'add-snippet', name, body, env=ENV)
        if keyword:
            call(BINARY, 'snippet-keyword', 'snippet:' + name, keyword, env=ENV)
    call(BINARY, 'text-expansion', 'enable', env=ENV)
    print('Expansion settings:', call(BINARY, 'text-expansion', 'status', env=ENV), flush=True)
    gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT)
    wait(lambda: any(r.get('id') == 'input' for r in rows(gui.pid)), 'launcher input unavailable')
    subprocess.run([str(AX), str(gui.pid), 'set', 'input', 'Text Expansion'], check=True, capture_output=True)
    wait(lambda: any(r.get('id') == 'entry:xcast:text-expansion' for r in rows(gui.pid)), 'Text Expansion command unavailable')
    subprocess.run([str(AX), str(gui.pid), 'press', 'entry:xcast:text-expansion'], check=True, capture_output=True)
    wait(lambda: any(r.get('label') == 'Text Expansion active · local only' for r in rows(gui.pid)), 'native helper failed to become active')
    subprocess.run([str(AX), str(gui.pid), 'press', 'back'], check=True, capture_output=True)
    wait(lambda: not any(r.get('label') == 'Text Expansion active · local only' for r in rows(gui.pid)), 'launcher did not return to search')
    check(';cb', '😀e\u0301尾 ', 'Z😀e\u0301尾 ', 'cursor beginning with Unicode')
    check(';cm', '😀e\u0301尾 ', '😀e\u0301Z尾 ', 'cursor middle with Unicode')
    check(';ce', '😀e\u0301尾 ', '😀e\u0301尾Z ', 'cursor end before delimiter')
    check(';cr', 'A😀e\u0301尾 ', 'A😀Ze\u0301尾 ', 'cursor in referenced child')
    check(';ca', 'A{cursor}尾 ', 'A{cursor}Z尾 ', 'argument containing literal cursor', argument=True)
finally:
    for process in (gui, editor):
        if process and process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
    if source_changed:
        subprocess.run([str(FIXTURE), 'source', original_source], check=True)
        assert call(FIXTURE, 'source') == original_source, 'original input source was not restored'
        print('PASS: original input source restored:', original_source, flush=True)
    assert all(process is None or process.poll() is not None for process in (gui, editor)), 'owned process cleanup failed'
    print('PASS: owned launcher and editor stopped', flush=True)
    log.close()
    print('Acceptance artifacts:', ROOT, flush=True)
