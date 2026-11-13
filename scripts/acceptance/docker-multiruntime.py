#!/usr/bin/env python3
"""Verify two isolated runtime connections with private, disposable app data."""
import json
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
import urllib.error
import urllib.request

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / 'target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop'
artifacts = Path(tempfile.mkdtemp(prefix='xcast-multiruntime-acceptance-'))
data = Path(tempfile.mkdtemp(prefix='xcast-multiruntime-data-'))
env = dict(os.environ, XCAST_DATA_DIR=str(data))
for name in ('XCAST_EXTENSIONS_URL', 'XCAST_EXTENSIONS_TOKEN', 'XCAST_DEV_LAUNCH',
             'XCAST_ACCEPTANCE_URL', 'XCAST_ACCEPTANCE_URL2', 'XCAST_ACCEPTANCE_TOKEN',
             'XCAST_ACCEPTANCE_TOKEN2', 'XCAST_ACCEPTANCE_CONTAINER2'):
    env.pop(name, None)
checks = []
executable_sha256 = hashlib.file_digest(BINARY.open('rb'), 'sha256').hexdigest()
gui = None
stopped = False
container = os.environ['XCAST_ACCEPTANCE_CONTAINER2']


def run(*args, **kwargs):
    return subprocess.run([str(arg) for arg in args], env=env, check=True, capture_output=True, text=True, **kwargs)


def cli(*args, **kwargs):
    return run(BINARY, 'docker-extensions', *args, **kwargs).stdout.strip()


def passed(name):
    checks.append(name)
    (artifacts / 'result.json').write_text(json.dumps({'result': 'running', 'checks': checks, 'executable_sha256': executable_sha256}, indent=2) + '\n')


def entries():
    return [entry for entry in json.loads(run(BINARY, 'search', 'Hello from Docker').stdout)
            if entry['id'].startswith('remote-extension:')]


def rows():
    result = subprocess.run([str(artifacts / 'ax'), str(gui.pid)], capture_output=True, text=True)
    return json.loads(result.stdout) if result.returncode == 0 else []


def wait_for(predicate, description):
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(.15)
    (artifacts / 'failure-ax.json').write_text(json.dumps(
        [row for row in rows() if not str(row.get('id', '')).startswith('entry:app:')], indent=2) + '\n')
    raise AssertionError(description)


def has_label(label):
    return any(label == row.get('label') or label == row.get('title') for row in rows())


def press(label):
    run(artifacts / 'ax', gui.pid, 'press', label)


def key(code, modifiers=''):
    run('osascript', '-e', 'tell application "System Events"\n'
        f'set p to first application process whose unix id is {gui.pid}\n'
        'set frontmost of p to true\n'
        f'tell p to key code {code}{modifiers}\nend tell')


def open_connections():
    run(artifacts / 'ax', gui.pid, 'set', 'input', 'Docker Extensions')
    wait_for(lambda: any(row.get('id') == 'entry:xcast:docker-extensions' for row in rows()), 'Docker Extensions command')
    press('entry:xcast:docker-extensions')
    wait_for(lambda: has_label('First') and has_label('Second edited'), 'connection list')
    wait_for(lambda: has_label('Docker connection status loaded'), 'connection status loaded')


def second_action(label):
    for _ in range(8):
        if any(row.get('label') == 'Second edited' and row.get('selected') for row in rows()):
            break
        key(125)
    else:
        raise AssertionError('second connection selection')
    key(40, ' using {command down}')
    wait_for(lambda: has_label(label), 'connection action ' + label)
    press(label)


try:
    urls = [os.environ['XCAST_ACCEPTANCE_URL'], os.environ['XCAST_ACCEPTANCE_URL2']]
    tokens = [os.environ['XCAST_ACCEPTANCE_TOKEN'], os.environ['XCAST_ACCEPTANCE_TOKEN2']]
    ids = [cli('add', name, url, input=token) for name, url, token in zip(('First', 'Second'), urls, tokens)]
    assert ids[0] != ids[1]
    cli('refresh')
    found = entries()
    assert len(found) == 2 and all(any(entry['id'].startswith('remote-extension:' + id + ':') for entry in found) for id in ids)
    assert any('First' in entry['subtitle'] for entry in found) and any('Second' in entry['subtitle'] for entry in found)
    passed('two same-name commands have isolated runtime identities')
    run('swiftc', ROOT / 'scripts/acceptance/native-ax.swift', '-o', artifacts / 'ax')
    run(artifacts / 'ax', '--check')
    with (artifacts / 'gui.log').open('w') as log:
        gui = subprocess.Popen([str(BINARY)], env=env, stdout=log, stderr=subprocess.STDOUT)
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline:
            result = subprocess.run([str(artifacts / 'ax'), str(gui.pid)], capture_output=True, text=True)
            if result.returncode == 0 and any(row.get('role') == 'AXWindow' for row in json.loads(result.stdout)):
                break
            time.sleep(.15)
        else:
            raise AssertionError('launcher window unavailable')
        run('osascript', '-e', 'tell application "System Events"\n'
            f'set p to first application process whose unix id is {gui.pid}\n'
            'set frontmost of p to true\nperform action "AXRaise" of window 1 of p\nend tell')
        run(artifacts / 'ax', gui.pid, 'set', 'input', 'Hello from Docker')
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline:
            result = subprocess.run([str(artifacts / 'ax'), str(gui.pid)], capture_output=True, text=True)
            tree = json.loads(result.stdout) if result.returncode == 0 else []
            matching = [row for row in tree if str(row.get('id', '')).startswith('entry:remote-extension:')]
            if len(matching) == 2:
                break
            time.sleep(.15)
        else:
            raise AssertionError('two remote commands not visible in launcher')
        (artifacts / 'two-commands.json').write_text(json.dumps(matching, indent=2) + '\n')
        passed('two commands visible in native launcher')
    subprocess.run(['docker', 'stop', container], check=True, stdout=subprocess.DEVNULL)
    stopped = True
    result = subprocess.run([str(BINARY), 'docker-extensions', 'refresh'], env=env, capture_output=True, text=True)
    assert result.returncode != 0 and 'Second' in result.stderr
    found = entries()
    assert len(found) == 2 and any(entry['id'].startswith('remote-extension:' + ids[0] + ':') for entry in found)
    passed('one offline runtime does not remove the other runtime command')
    run('docker', 'start', container)
    stopped = False
    port = run('docker', 'port', container, '8790/tcp').stdout.strip().rsplit(':', 1)[1]
    urls[1] = 'http://127.0.0.1:' + port
    deadline = time.monotonic() + 15
    while True:
        try:
            request = urllib.request.Request(urls[1] + '/v1/extensions', headers={'Authorization': 'Bearer ' + tokens[1]})
            with urllib.request.urlopen(request, timeout=2):
                break
        except (OSError, urllib.error.URLError):
            if time.monotonic() >= deadline:
                raise RuntimeError('restarted runtime did not become ready') from None
            time.sleep(.2)
    # Navigate, edit, refresh and remove via the native interface.
    run(artifacts / 'ax', gui.pid, 'set', 'input', 'Docker Extensions')
    wait_for(lambda: any(row.get('id') == 'entry:xcast:docker-extensions' for row in rows()), 'Docker Extensions command')
    press('entry:xcast:docker-extensions')
    wait_for(lambda: has_label('First') and has_label('Second'), 'connection list before editing')
    wait_for(lambda: has_label('Docker connection status loaded'), 'connection status loaded')
    press('Second')
    wait_for(lambda: has_label('Runtime URL') and has_label('Connection name'), 'edit connection form')
    run(artifacts / 'ax', gui.pid, 'set', 'Runtime URL', urls[1])
    wait_for(lambda: any(row.get('label') == 'Runtime URL' and row.get('value') == urls[1] for row in rows()), 'edited URL in form')
    run(artifacts / 'ax', gui.pid, 'set', 'Connection name', 'Second edited')
    wait_for(lambda: any(row.get('label') == 'Connection name' and row.get('value') == 'Second edited' for row in rows()), 'edited name in form')
    key(36)
    wait_for(lambda: any(item['name'] == 'Second edited' for item in json.loads(cli('connections'))), 'edited connection saved')
    connections = json.loads(cli('connections'))
    (artifacts / 'connections-after-edit.json').write_text(json.dumps(connections, indent=2) + '\n')
    assert {item['name'] for item in connections} == {'First', 'Second edited'}
    assert next(item for item in connections if item['name'] == 'Second edited')['url'] == urls[1], 'edited URL was not persisted'
    passed('edit one connection in native interface')
    open_connections()
    second_action('Refresh Connection')
    wait_for(lambda: any('Second edited' in entry['subtitle'] for entry in entries()), 'edited connection rediscovered')
    wait_for(lambda: has_label('Connected · 1 Docker extension commands available'), 'native refresh completed')
    assert any(entry['id'].startswith('remote-extension:' + ids[0] + ':') for entry in entries())
    passed('refresh edited connection in native interface')
    open_connections()
    second_action('Remove Connection')
    wait_for(lambda: len(json.loads(cli('connections'))) == 1, 'connection removed')
    connections = json.loads(cli('connections'))
    assert len(connections) == 1 and connections[0]['id'] == ids[0]
    found = entries()
    assert len(found) == 1 and found[0]['id'].startswith('remote-extension:' + ids[0] + ':')
    passed('remove one connection in native interface without removing the other')
    (artifacts / 'result.json').write_text(json.dumps({'result': 'passed', 'checks': checks, 'executable_sha256': executable_sha256}, indent=2) + '\n')
    print(f'PASS Docker multi-runtime; artifacts {artifacts}')
except Exception as error:
    (artifacts / 'result.json').write_text(json.dumps({'result': 'failed', 'checks': checks, 'error': str(error), 'executable_sha256': executable_sha256}, indent=2) + '\n')
    print(f'FAIL Docker multi-runtime; artifacts {artifacts}')
    raise
finally:
    if stopped:
        subprocess.run(['docker', 'start', container], stdout=subprocess.DEVNULL, check=False)
    if gui and gui.poll() is None:
        gui.terminate()
        gui.wait(timeout=5)
    shutil.rmtree(data, ignore_errors=True)
