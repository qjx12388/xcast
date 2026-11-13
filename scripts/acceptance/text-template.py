#!/usr/bin/env python3
"""Interactive macOS acceptance for automatic text templates; isolated data and editor.

Requires an unlocked desktop, Accessibility/Input Monitoring and a built XCast
bundle. This script owns its editor and launcher and restores the input source.
"""
import json
import importlib.util
import os
from pathlib import Path
import plistlib
import secrets
import shutil
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / 'target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop'
ARTIFACTS = Path(tempfile.mkdtemp(prefix='xcast-template-', dir='/tmp'))
os.chmod(ARTIFACTS, 0o700)
AX = ARTIFACTS / 'native-ax'
APP = ARTIFACTS / 'Template Test.app/Contents'
FIXTURE = APP / 'MacOS/editor'
RESULT = ARTIFACTS / 'editor.txt'
ENV = {**{key: value for key, value in os.environ.items() if not key.startswith('XCAST_')},
       'XCAST_DATA_DIR': str(ARTIFACTS / 'data')}
editor = launcher = None
original_source = None


def run(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


def cli(*args):
    return subprocess.check_output([str(BINARY), *args], env=ENV, text=True)


def wait(predicate, message, seconds=20):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError(message)


def rows(pid):
    result = subprocess.run([str(AX), str(pid)], text=True, capture_output=True)
    return json.loads(result.stdout) if result.returncode == 0 else []


def keys(*codes):
    run(str(FIXTURE), 'key-code', *map(str, codes), '--session-tap')


def type_text(text):
    run(str(FIXTURE), 'type', text, '--session-tap')


def start_editor(secure=False):
    global editor
    if editor:
        editor.terminate()
        editor.wait(timeout=5)
    RESULT.unlink(missing_ok=True)
    editor = subprocess.Popen([str(FIXTURE), 'editor', str(RESULT), *(['--secure'] if secure else [])])
    wait(RESULT.exists, 'editor did not start')
    run('osascript', '-e', f'''tell application "System Events"
set p to first application process whose unix id is {editor.pid}
set frontmost of p to true
delay 0.3
perform action "AXRaise" of window 1 of p
end tell''', capture_output=True)
    time.sleep(.5)


def configure(body):
    cli('add-snippet', 'Acceptance', body)
    cli('snippet-keyword', 'snippet:Acceptance', ';tpl')
    time.sleep(.8)


def prompt(delimiter=None):
    type_text(';tpl')
    if delimiter is None:
        type_text(' ')
    else:
        keys(delimiter)
    try:
        wait(lambda: any(row.get('id') == 'argument:0' for row in rows(launcher.pid)),
             'argument prompt did not appear')
    except AssertionError:
        (ARTIFACTS / 'launcher-ax.json').write_text(json.dumps(rows(launcher.pid), ensure_ascii=False, indent=2))
        (ARTIFACTS / 'editor-ax.json').write_text(json.dumps(rows(editor.pid), ensure_ascii=False, indent=2))
        raise


def editor_value():
    matches = [row.get('value') for row in rows(editor.pid) if row.get('role') == 'AXTextArea']
    return matches[0] if matches else None


def foreground(pid):
    run('osascript', '-e', f'tell application "System Events" to set frontmost of (first application process whose unix id is {pid}) to true', capture_output=True)


def expect(value, label):
    try:
        wait(lambda: RESULT.exists() and RESULT.read_bytes().decode('utf-8') == value,
             f'{label}: editor content mismatch; inspect {RESULT}')
    except AssertionError:
        if launcher and launcher.poll() is None:
            (ARTIFACTS / 'launcher-ax.json').write_text(json.dumps(rows(launcher.pid), ensure_ascii=False, indent=2))
        raise
    print('PASS:', label, flush=True)


def clipboard_case():
    spec = importlib.util.spec_from_file_location('clipboard_fixture', ROOT / 'scripts/acceptance/clipboard-formats.py')
    fixture = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(fixture)
    snapshot = fixture.board({'op': 'read'})
    backup = fixture.durable_backup(snapshot)
    text = 'XCast template acceptance ' + secrets.token_hex(16)
    items = [[['public.utf8-plain-text', fixture.encoded(text)]]]
    owned = None
    try:
        owned = fixture.write_test(items, snapshot['count'])
        baseline = fixture.board({'op': 'read'})
        assert baseline['count'] == owned and baseline['items'] == items
        configure('内容={clipboard}')
        for code, suffix, label in [(None, ' ', 'Space'), (36, '\n', 'Return'), (48, '\t', 'Tab')]:
            start_editor()
            type_text(';tpl')
            if code is None:
                type_text(' ')
            else:
                keys(code)
            expect('内容=' + text + suffix, f'clipboard template with {label}')
        current = fixture.board({'op': 'read'})
        assert current == baseline, 'clipboard changed during template expansion'
    finally:
        if owned is not None:
            current = fixture.board({'op': 'read'})
            if current['count'] != owned or current['items'] != items:
                raise RuntimeError(f'clipboard changed externally; original backup retained at {backup}')
            fixture.board({'op': 'write', 'expected': owned, 'items': snapshot['items']})
            restored = fixture.board({'op': 'read'})
            if restored['items'] != snapshot['items']:
                raise RuntimeError(f'clipboard restore mismatch; backup retained at {backup}')
            shutil.rmtree(backup)


def main():
    global launcher, original_source
    APP.joinpath('MacOS').mkdir(parents=True)
    run('swiftc', str(ROOT / 'scripts/acceptance/native-ax.swift'), '-o', str(AX))
    run(str(AX), '--check-input')
    run('swiftc', str(ROOT / 'scripts/acceptance/text-expansion-fixture.swift'), '-o', str(FIXTURE))
    with APP.joinpath('Info.plist').open('wb') as out:
        plistlib.dump({'CFBundleIdentifier': 'app.xcast.template-test', 'CFBundleExecutable': 'editor',
                       'CFBundleName': 'Template Test', 'CFBundlePackageType': 'APPL'}, out)
    original_source = subprocess.check_output([str(FIXTURE), 'source'], text=True).strip()
    start_editor()
    run(str(FIXTURE), 'source', 'com.apple.keylayout.ABC')
    foreground_pid = int(subprocess.check_output(['osascript', '-e', 'tell application "System Events" to get unix id of first application process whose frontmost is true'], text=True))
    assert foreground_pid == editor.pid, f'fixture is not frontmost: {foreground_pid} != {editor.pid}'
    type_text('control')
    expect('control', 'unobserved input control')
    configure('你好 {argument name="who"} / {argument name="who"} / {argument name="fallback" default="默认"}')
    cli('text-expansion', 'enable')
    launcher = subprocess.Popen([str(BINARY)], env=ENV, stdout=(ARTIFACTS / 'launcher.log').open('w'), stderr=subprocess.STDOUT)
    wait(lambda: subprocess.run(['pgrep', '-P', str(launcher.pid), '-f', 'text-expander'],
                                stdout=subprocess.DEVNULL).returncode == 0, 'text expander did not start')
    start_editor()
    prompt()
    type_text('中文{date}')
    keys(36, 36)
    expect('你好 中文{date} / 中文{date} / 默认 ', 'repeated argument, default, literal placeholder and Chinese')
    for code, suffix, label in [(36, '\n', 'Return'), (48, '\t', 'Tab')]:
        start_editor()
        prompt(code)
        type_text('name')
        keys(36, 36)
        expect('你好 name / name / 默认' + suffix, f'argument template with {label}')
    start_editor()
    prompt()
    keys(53)
    expect(';tpl ', 'Escape keeps original keyword')
    start_editor()
    prompt()
    # Mutate the owned editor through AX while XCast is asking for arguments.
    # Do not send text to whichever unrelated app happens to be frontmost.
    run('osascript', '-e', f'''tell application "System Events"
set value of text area 1 of window 1 of (first application process whose unix id is {editor.pid}) to "changed externally"
end tell''', capture_output=True)
    wait(lambda: editor_value() == 'changed externally', 'owned editor AX mutation failed')
    foreground(launcher.pid)
    type_text('name')
    keys(36, 36)
    time.sleep(1)
    assert editor_value() == 'changed externally', 'changed target was overwritten'
    print('PASS: changed original target refuses replacement', flush=True)
    start_editor()
    prompt()
    other_result = ARTIFACTS / 'other-editor.txt'
    other = subprocess.Popen([str(FIXTURE), 'editor', str(other_result)])
    try:
        wait(other_result.exists, 'second owned editor did not start')
        foreground(other.pid)
        time.sleep(.5)
        foreground(launcher.pid)
        type_text('name')
        keys(36, 36)
        time.sleep(1)
        assert editor_value() == ';tpl ', 'focus change overwrote original target'
        print('PASS: focus change refuses replacement', flush=True)
    finally:
        other.terminate()
        other.wait(timeout=5)
    start_editor(secure=True)
    type_text(';tpl ')
    expect(';tpl ', 'secure field refuses template')
    clipboard_case()
    print('NOTE: marked IME composition is not verified by this script.', flush=True)


if __name__ == '__main__':
    try:
        main()
    finally:
        for proc in [launcher, editor]:
            if proc and proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=5)
        if original_source:
            run(str(FIXTURE), 'source', original_source)
        print('Private acceptance artifacts:', ARTIFACTS, flush=True)
