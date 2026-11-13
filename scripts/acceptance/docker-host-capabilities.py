#!/usr/bin/env python3
"""Manual Docker/native host-capability acceptance in an unlocked macOS session."""
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import tempfile
import time
import uuid

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / 'target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop'
IMAGE = 'xcast-capabilities-example-test:latest'
ARTIFACTS = Path(tempfile.mkdtemp(prefix='xcast-capabilities-acceptance-'))
DATA = Path(tempfile.mkdtemp(prefix='xcast-capabilities-data-'))
ENV = dict(os.environ, XCAST_DATA_DIR=str(DATA))
for name in ('XCAST_EXTENSIONS_URL', 'XCAST_EXTENSIONS_TOKEN', 'XCAST_DEV_LAUNCH'):
    ENV.pop(name, None)
fixture = ARTIFACTS / 'selected.txt'
contents = b'XCAST_HOST_CAPABILITY_FIXTURE_123'
fixture.write_bytes(contents)
marker = 'XCAST_HOST_CAPABILITY_' + uuid.uuid4().hex
checks = []
gui = None
runtime_id = None
source = None
backup = None
backup_dir = None
owned = None
sha = hashlib.file_digest(BINARY.open('rb'), 'sha256').hexdigest()
spec = importlib.util.spec_from_file_location('clipboard_formats', Path(__file__).with_name('clipboard-formats.py'))
clipboard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(clipboard)


def run(*args, **kwargs):
    return subprocess.run([str(x) for x in args], env=ENV, check=True, capture_output=True, text=True, **kwargs)


def rows():
    result = subprocess.run([str(ARTIFACTS / 'ax'), str(gui.pid)], capture_output=True, text=True)
    return json.loads(result.stdout) if result.returncode == 0 else []


def wait(predicate, message, timeout=30):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = predicate()
        if value:
            return value
        time.sleep(.2)
    raise AssertionError(message)


def has(text):
    return any(text in str(r.get(k, '')) for r in rows() for k in ('label', 'value', 'title', 'id'))


def press(label):
    run(ARTIFACTS / 'ax', gui.pid, 'press', label)


def set_field(label, value):
    run(ARTIFACTS / 'ax', gui.pid, 'set', label, value)
    wait(lambda: any((r.get('label') == label or r.get('id') == label) and r.get('value') == value for r in rows()), 'set ' + label)


def key(code, modifiers=''):
    run('osascript', '-e', 'tell application "System Events"\n'
        f'set p to first application process whose unix id is {gui.pid}\n'
        'set frontmost of p to true\n'
        f'tell p to key code {code}{modifiers}\nend tell')


def passed(name):
    checks.append(name)
    write_result('running')


def write_result(result, error=None):
    payload = {'result': result, 'checks': checks, 'executable_sha256': sha}
    if error:
        payload['error'] = error
    (ARTIFACTS / 'result.json').write_text(json.dumps(payload, indent=2) + '\n')


def action(label):
    key(40, ' using {command down}')
    wait(lambda: has(label), 'action ' + label)
    press(label)


def permission_pid():
    children = subprocess.run(['pgrep', '-P', str(gui.pid)], capture_output=True, text=True).stdout.split()
    for child in children:
        proc = subprocess.run([str(ARTIFACTS / 'helper'), 'window', child, '--any-layer'], capture_output=True, text=True)
        if proc.returncode == 0:
            return child, proc.stdout.strip()
    return None


def answer(allow):
    pid, window = wait(permission_pid, 'native permission dialog')
    screenshot = ARTIFACTS / 'permission.png'
    run('screencapture', '-x', '-l', window, screenshot)
    # This calibration is display-specific; refuse to click if geometry changes.
    size = run('sips', '-g', 'pixelWidth', '-g', 'pixelHeight', screenshot).stdout
    if 'pixelWidth: 1412' not in size or 'pixelHeight: 1280' not in size:
        raise RuntimeError('permission screenshot geometry changed; recalibration required')
    run(ARTIFACTS / 'helper', 'click-window-id', window, '280' if allow else '402', '518')
    wait(lambda: not permission_pid(), 'permission dialog closes')


try:
    clipboard.check_unlocked_session()
    clipboard.check_accessibility()
    run('docker', 'image', 'inspect', IMAGE)
    for src, dest in [('native-ax.swift', 'ax'), ('text-expansion-fixture.swift', 'helper')]:
        run('swiftc', Path(__file__).with_name(src), '-o', ARTIFACTS / dest)
    run(ARTIFACTS / 'ax', '--check')
    source = run(ARTIFACTS / 'helper', 'source').stdout.strip()
    run(ARTIFACTS / 'helper', 'source', 'com.apple.keylayout.ABC')
    with open(os.devnull, 'w') as log:
        gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
        wait(lambda: any(r.get('role') == 'AXWindow' for r in rows()), 'launcher window')
        run('osascript', '-e', 'tell application "System Events"\n'
            f'set p to first application process whose unix id is {gui.pid}\n'
            'set frontmost of p to true\nperform action "AXRaise" of window 1 of p\nend tell')
        set_field('input', 'Docker Extensions')
        wait(lambda: has('entry:xcast:docker-extensions'), 'Docker Extensions command')
        press('entry:xcast:docker-extensions')
        wait(lambda: has('Install Container…'), 'connections')
        press('Install Container…')
        wait(lambda: has('Container image'), 'install form')
        set_field('Connection name', 'Capability acceptance')
        set_field('Container image', IMAGE)
        key(36)
        wait(lambda: has('Connected ·'), 'container installed', 120)
        runtime_id = json.loads((DATA / 'extension-runtime.json').read_text())['runtimes'][0]['id']
        wait(lambda: 'Host capabilities' in run(BINARY, 'list').stdout, 'capability discovery')
        passed('native managed Docker installation and discovery')
        set_field('input', 'Host capabilities')
        wait(lambda: has('Host capabilities'), 'capability search')
        key(36)
        wait(lambda: has('Selected file') and has('Path to test'), 'capability form')
        set_field('Path to test', str(fixture))
        action('Try entered path')
        wait(lambda: has('not selected in FilePicker'), 'unselected path denied')
        passed('unselected host path denied')
        press('Selected file')
        time.sleep(1)
        run('osascript', '-e', 'tell application "System Events" to keystroke "g" using {command down, shift down}')
        time.sleep(.5)
        run('osascript', '-e', 'tell application "System Events" to keystroke ' + json.dumps(str(fixture)))
        run('osascript', '-e', 'tell application "System Events" to key code 36')
        time.sleep(.5)
        run('osascript', '-e', 'tell application "System Events" to key code 36')
        (ARTIFACTS / 'picker-ax.json').write_text(json.dumps(rows(), indent=2))
        wait(lambda: any(r.get('label') == 'Selected file' and str(fixture) in str(r.get('value', '')) for r in rows()), 'native picker selected file')
        action('Read selected file')
        answer(False)
        wait(lambda: has('sharing was declined'), 'file read denied')
        passed('selected file read denied')
        action('Read selected file')
        answer(True)
        wait(lambda: has(f'File: {len(contents)} bytes; first bytes (hex): {contents[:32].hex()}'), 'selected file bytes')
        passed('selected file read approved with fixture length and first 32 bytes')
        action('Read selected file')
        answer(False)
        wait(lambda: has('sharing was declined'), 'repeat file read denied')
        passed('file read asks again')
        backup = clipboard.board({'op': 'read'})
        backup_dir = clipboard.durable_backup(backup)
        expected_items = [[['public.utf8-plain-text', clipboard.encoded(marker)]]]
        written = clipboard.board({'op': 'write', 'expected': backup['count'], 'items': expected_items})
        owned = {'count': written['count'], 'items': expected_items}
        if clipboard.board({'op': 'read'}) != owned:
            raise RuntimeError('clipboard ownership changed; private backup retained')
        action('Read clipboard text')
        answer(False)
        wait(lambda: has('sharing was declined'), 'clipboard read denied')
        passed('clipboard read denied')
        if clipboard.board({'op': 'read'}) != owned:
            raise RuntimeError('clipboard changed before approval; current clipboard retained')
        action('Read clipboard text')
        if clipboard.board({'op': 'read'}) != owned:
            raise RuntimeError('clipboard changed during approval; current clipboard retained')
        answer(True)
        wait(lambda: has('Clipboard: ' + marker), 'clipboard marker received')
        passed('clipboard read approved for fixture')
        action('Read clipboard text')
        answer(False)
        wait(lambda: has('sharing was declined'), 'repeat clipboard read denied')
        passed('clipboard read asks again')
        set_field('HTTPS URL', 'http://example.invalid/')
        action('Open HTTPS URL')
        wait(lambda: has('invalid HTTPS URL'), 'unsafe URL denied')
        assert not permission_pid(), 'unsafe URL unexpectedly prompted'
        passed('insecure URL rejected before prompt')
        set_field('HTTPS URL', 'https://example.invalid/')
        action('Open HTTPS URL')
        answer(False)
        wait(lambda: has('opening HTTPS URL was declined'), 'HTTPS denied')
        passed('HTTPS open denied')
        action('Open HTTPS URL')
        answer(True)
        wait(lambda: has('Open request accepted.'), 'HTTPS accepted')
        passed('HTTPS open approved')
        action('Read clipboard text')
        wait(permission_pid, 'pending read permission')
        key(53)
        wait(lambda: not permission_pid(), 'pending permission cancelled')
        passed('closing session cancels pending permission')
    write_result('passed')
    print('PASS Docker host capabilities; artifacts', ARTIFACTS)
except Exception as error:
    if gui and gui.poll() is None:
        safe = [r for r in rows() if not str(r.get('id', '')).startswith('entry:app:')]
        (ARTIFACTS / 'failure-ax.json').write_text(json.dumps(safe, indent=2).replace(marker, '[fixture]'))
    write_result('failed', str(error))
    print('FAIL Docker host capabilities; artifacts', ARTIFACTS)
    raise
finally:
    if gui and gui.poll() is None:
        os.killpg(gui.pid, signal.SIGKILL)
        gui.wait(timeout=5)
    if source:
        subprocess.run([str(ARTIFACTS / 'helper'), 'source', source], check=False)
    clipboard_error = None
    if backup_dir:
        try:
            current = clipboard.board({'op': 'read'})
            if owned and current == owned:
                restored = clipboard.board({'op': 'write', 'expected': owned['count'], 'items': backup['items']})
                check = clipboard.board({'op': 'read'})
                if check != {'count': restored['count'], 'items': backup['items']}:
                    raise RuntimeError('clipboard restoration differs')
                shutil.rmtree(backup_dir)
                print('Original clipboard restored and verified')
            elif current != backup:
                raise RuntimeError('clipboard changed externally; current clipboard preserved')
            else:
                shutil.rmtree(backup_dir)
        except Exception as error:
            print(f'{error}; private clipboard backup retained at {backup_dir}')
            clipboard_error = error
    if runtime_id is None and (DATA / 'extension-runtime.json').exists():
        saved = json.loads((DATA / 'extension-runtime.json').read_text()).get('runtimes', [])
        if len(saved) == 1:
            runtime_id = str(uuid.UUID(saved[0]['id']))
    if runtime_id:
        label = 'label=org.xcast.runtime=' + runtime_id
        for container in run('docker', 'ps', '-aq', '--filter', label).stdout.splitlines():
            run('docker', 'rm', '-f', container)
        for volume in run('docker', 'volume', 'ls', '-q', '--filter', label).stdout.splitlines():
            run('docker', 'volume', 'rm', volume)
        assert not run('docker', 'ps', '-aq', '--filter', label).stdout.strip()
        assert not run('docker', 'volume', 'ls', '-q', '--filter', label).stdout.strip()
    shutil.rmtree(DATA, ignore_errors=True)
    if clipboard_error:
        write_result('failed', 'clipboard restore failed; private backup retained')
        raise clipboard_error
