#!/usr/bin/env python3
"""Exercise a Docker extension in the native GUI using isolated application data.

Set XCAST_ACCEPTANCE_URL and XCAST_ACCEPTANCE_TOKEN to a demo runtime containing
Docker Demo / Hello from Docker with the Copy greeting action. Requires macOS
Accessibility permission and an unlocked GUI; this script only denies clipboard access.
"""
import json
import importlib.util
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import tempfile
import threading
import time
import urllib.error
import urllib.request

ROOT = Path(__file__).resolve().parents[2]
BINARY = ROOT / 'target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop'
ARTIFACTS = Path(tempfile.mkdtemp(prefix='xcast-docker-acceptance-'))
DATA = Path(tempfile.mkdtemp(prefix='xcast-docker-data-'))
ENV = dict(os.environ, XCAST_DATA_DIR=str(DATA))
for name in ('XCAST_EXTENSIONS_URL', 'XCAST_EXTENSIONS_TOKEN', 'XCAST_DEV_LAUNCH',
             'XCAST_ACCEPTANCE_URL', 'XCAST_ACCEPTANCE_TOKEN', 'XCAST_ACCEPTANCE_CLIPBOARD_MARKER'):
    ENV.pop(name, None)
gui = None
source = None
proxy = None
proxy_events = []
checks = []
observations = {}
upstream_url = None
token = None


def run(*args, **kwargs):
    return subprocess.run([str(arg) for arg in args], check=True, **kwargs)


def passed(name):
    checks.append(name)
    (ARTIFACTS / 'result.json').write_text(json.dumps({'result': 'running', 'checks': checks, 'observations': observations}, indent=2) + '\n')


def wait(predicate, description, timeout=20):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if predicate():
            return
        time.sleep(.15)
    raise AssertionError(description)


def tree(pid):
    result = subprocess.run([str(ARTIFACTS / 'ax'), str(pid)], capture_output=True, text=True)
    return json.loads(result.stdout) if result.returncode == 0 else []


def contains(rows, text):
    return any(text.lower() in str(row.get(field, '')).lower()
               for row in rows for field in ('title', 'label', 'value', 'id'))


def save_tree(name, rows):
    # The root search screen can contain the user's installed applications.
    safe = [row for row in rows if not str(row.get('id', '')).startswith('entry:app:')]
    text = json.dumps(safe, indent=2)
    if token:
        text = text.replace(token, '[REDACTED]')
    (ARTIFACTS / name).write_text(text)


def check_tree(name, *labels):
    def match():
        rows = tree(gui.pid)
        if all(contains(rows, label) for label in labels):
            save_tree(name + '.json', rows)
            return True
        return False
    wait(match, name + ': ' + ', '.join(labels))


def check_root_search(name):
    def match():
        rows = tree(gui.pid)
        if (any(row.get('id') == 'settings' for row in rows)
                and not any(row.get('id') in ('extension-permission', 'end-extension') for row in rows)
                and any(str(row.get('id', '')).startswith('entry:') for row in rows)):
            save_tree(name + '.json', rows)
            return True
        return False
    wait(match, name + ': root search')


def frontmost_pid():
    result = subprocess.run(
        ['osascript', '-e', 'tell application "System Events" to unix id of first application process whose frontmost is true'],
        capture_output=True, text=True,
    )
    try:
        return int(result.stdout.strip())
    except ValueError:
        return None


def activate_gui():
    # Modal osascript permission dialogs run as a separate process; raise XCast
    # and verify it holds focus before delivering Escape/Return keystrokes.
    def ready():
        subprocess.run(
            ['osascript', '-e', 'tell application "System Events"\n'
             f'set p to first application process whose unix id is {gui.pid}\n'
             'set frontmost of p to true\n'
             'perform action "AXRaise" of window 1 of p\nend tell'],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        if frontmost_pid() != gui.pid:
            return False
        time.sleep(.15)
        return frontmost_pid() == gui.pid
    wait(ready, 'XCast window did not become frontmost', timeout=5)


def key(code):
    activate_gui()
    run('osascript', '-e', 'tell application "System Events"\n'
        f'set p to first application process whose unix id is {gui.pid}\n'
        'set frontmost of p to true\n'
        f'tell p to key code {code}\nend tell', stdout=subprocess.DEVNULL)


def search_demo():
    activate_gui()
    run('osascript', '-e', 'tell application "System Events"\n'
        f'set p to first application process whose unix id is {gui.pid}\n'
        'set frontmost of p to true\n'
        'tell p to key code 0 using command down\n'
        'tell p to key code 51\n'
        'tell p to keystroke "Hello from Docker"\nend tell')
    check_tree('search', 'Hello from Docker', 'Docker Demo')
    key(36)
    wait(lambda: contains(tree(gui.pid), 'Hello from Docker') and
         not any(str(row.get('id', '')).startswith('entry:remote-extension:')
                 for row in tree(gui.pid)),
         'Docker extension rendered')


def session_request(session_id, method):
    request = urllib.request.Request(f'{upstream_url}/v1/sessions/{session_id}',
                                     headers={'Authorization': f'Bearer {token}'}, method=method)
    try:
        with urllib.request.urlopen(request, timeout=3) as response:
            return response.status
    except urllib.error.HTTPError as error:
        return error.code


def connection(online):
    prior = len(proxy_events)
    proxy.stdin.write(json.dumps({'online': online}) + '\n')
    proxy.stdin.flush()
    wait(lambda: any(event.get('type') == 'connection' and event.get('online') == online
                     for event in proxy_events[prior:]), 'proxy connection state')


def permission_dialog():
    # Permission dialog belongs to an osascript child spawned by this GUI.
    children = subprocess.run(['pgrep', '-P', str(gui.pid)], capture_output=True, text=True)
    for item in children.stdout.split():
        pid = int(item)
        rows = tree(pid)
        if contains(rows, 'XCast Extension Permission') and contains(rows, 'Deny'):
            return pid
    return None


def deny_dialog():
    pid = permission_dialog()
    if pid is None:
        return False
    run(ARTIFACTS / 'ax', pid, 'press', 'Deny', stdout=subprocess.DEVNULL)
    return True


def allow_clipboard(marker):
    """Approve exactly one uniquely marked write, then restore only owned data."""
    spec = importlib.util.spec_from_file_location('clipboard_formats', Path(__file__).with_name('clipboard-formats.py'))
    clipboard = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(clipboard)
    clipboard.check_unlocked_session()
    clipboard.check_accessibility()
    backup = clipboard.board({'op': 'read'})
    backup_dir = clipboard.durable_backup(backup)
    print(f'Private pasteboard backup: {backup_dir}', flush=True)
    expected_items = [[['public.utf8-plain-text', clipboard.encoded(marker)]]]
    restored = False
    try:
        current = clipboard.board({'op': 'read'})
        if current != backup:
            raise RuntimeError('clipboard changed before approval; current clipboard retained')
        pid = permission_dialog()
        if pid is None:
            raise RuntimeError('clipboard permission dialog disappeared before approval')
        run(ARTIFACTS / 'ax', pid, 'press', 'Allow', stdout=subprocess.DEVNULL)
        wait(lambda: clipboard.board({'op': 'count'})['count'] != backup['count'],
             'approved clipboard write')
        current = clipboard.board({'op': 'read'})
        if current != {'count': backup['count'] + 1, 'items': expected_items}:
            raise RuntimeError('clipboard write did not match unique fixture; current clipboard retained')
        check_tree('permission-allowed', 'Clipboard write: allowed for this session')
        passed('approved unique clipboard write')
    finally:
        # End the isolated process group, including any pending clipboard writer.
        if gui:
            try:
                os.killpg(gui.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            gui.wait(timeout=5)
            def group_gone():
                try:
                    os.killpg(gui.pid, 0)
                    return False
                except ProcessLookupError:
                    return True
            try:
                wait(group_gone, 'clipboard writer process group exit', timeout=5)
            except AssertionError:
                raise RuntimeError(f'clipboard writer may still be running; private backup at {backup_dir}') from None
        current = clipboard.board({'op': 'read'})
        if current == {'count': backup['count'] + 1, 'items': expected_items}:
            result = clipboard.board({'op': 'write', 'expected': current['count'], 'items': backup['items']})
            check = clipboard.board({'op': 'read'})
            if check != {'count': result['count'], 'items': backup['items']}:
                raise RuntimeError(f'clipboard restore verification failed; private backup retained at {backup_dir}')
            restored = True
            passed('original clipboard restored and verified')
        elif current != backup:
            raise RuntimeError(f'clipboard ownership changed; current clipboard retained; private backup at {backup_dir}')
        if restored:
            shutil.rmtree(backup_dir)
        else:
            print(f'Private backup retained at {backup_dir}', flush=True)


try:
    url = upstream_url = os.environ['XCAST_ACCEPTANCE_URL'].rstrip('/')
    token = os.environ['XCAST_ACCEPTANCE_TOKEN']
    marker = os.environ.get('XCAST_ACCEPTANCE_CLIPBOARD_MARKER')
    if marker and not re.fullmatch(r'XCAST_DOCKER_ACCEPTANCE_[0-9a-f]{32}', marker):
        raise ValueError('invalid acceptance clipboard marker')
    assert BINARY.is_file(), 'Build the macOS bundle first'
    for src, dest in [('native-ax.swift', 'ax'), ('text-expansion-fixture.swift', 'helper')]:
        run('swiftc', Path(__file__).with_name(src), '-o', ARTIFACTS / dest)
    run(ARTIFACTS / 'ax', '--check')
    proxy = subprocess.Popen(['node', str(ROOT / 'extensions/runtime/fixtures/gui-test-proxy.mjs'), url],
                             stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    def read_proxy():
        for line in proxy.stdout:
            proxy_events.append(json.loads(line))
    threading.Thread(target=read_proxy, daemon=True).start()
    wait(lambda: any(event['type'] == 'listening' for event in proxy_events), 'test proxy starts')
    port = next(event['port'] for event in proxy_events if event['type'] == 'listening')
    url = f'http://127.0.0.1:{port}'
    paste = ARTIFACTS / 'paste.swift'
    paste.write_text('import AppKit\nprint(NSPasteboard.general.changeCount)\n')
    run('swiftc', paste, '-o', ARTIFACTS / 'paste')
    source = subprocess.check_output([str(ARTIFACTS / 'helper'), 'source'], text=True).strip()
    run(ARTIFACTS / 'helper', 'source', 'com.apple.keylayout.ABC')
    with (ARTIFACTS / 'gui.log').open('w') as log:
        gui = subprocess.Popen([str(BINARY)], env=ENV, stdout=log, stderr=subprocess.STDOUT,
                               start_new_session=True)
        wait(lambda: any(row.get('role') == 'AXWindow' for row in tree(gui.pid)),
             'launcher accessibility window')
        run('osascript', '-e', 'tell application "System Events"\n'
            f'set p to first application process whose unix id is {gui.pid}\n'
            'set frontmost of p to true\n'
            'perform action "AXRaise" of window 1 of p\nend tell')
        run('osascript', '-e', 'tell application "System Events"\n'
            f'set p to first application process whose unix id is {gui.pid}\n'
            'tell p to keystroke "Docker Extensions"\nend tell')
        check_tree('settings-search', 'entry:xcast:docker-extensions')
        key(36)
        check_tree('connections', 'Add Connection…', 'Install Container…')
        run(ARTIFACTS / 'ax', gui.pid, 'press', 'Add Connection…', stdout=subprocess.DEVNULL)
        check_tree('settings', 'Runtime URL', 'Runtime token')
        run(ARTIFACTS / 'ax', gui.pid, 'set', 'Runtime URL', url, stdout=subprocess.DEVNULL)
        wait(lambda: any(row.get('label') == 'Runtime URL' and row.get('value') == url for row in tree(gui.pid)),
             'runtime URL applied')
        run(ARTIFACTS / 'ax', gui.pid, 'focus', 'Runtime token', stdout=subprocess.DEVNULL)
        wait(lambda: any(row.get('label') == 'Runtime token' and row.get('focused') for row in tree(gui.pid)),
             'runtime token focused')
        # Pass the token over stdin, not in a process argument or evidence file.
        script = ('tell application "System Events"\n'
                  f'set p to first application process whose unix id is {gui.pid}\n'
                  'set frontmost of p to true\n'
                  f'tell p to keystroke {json.dumps(token)}\nend tell\n')
        run('osascript', '-', input=script, text=True, stdout=subprocess.DEVNULL)
        key(36)
        config = DATA / 'extension-runtime.json'
        wait(lambda: config.is_file(), 'native settings saved')
        runtimes = json.loads(config.read_text())['runtimes']
        assert len(runtimes) == 1 and runtimes[0]['url'] == url and runtimes[0]['token'] == token
        assert runtimes[0]['name'] == 'Docker runtime' and runtimes[0]['id']
        assert config.stat().st_mode & 0o777 == 0o600
        passed('native connection settings saved')
        wait(lambda: any(event.get('type') == 'connection' for event in proxy_events) or
             contains(tree(gui.pid), 'entry:xcast:docker-extensions'), 'settings closed')
        # Discovery runs asynchronously; search is retried after it appears in the catalog.
        wait(lambda: 'Hello from Docker' in subprocess.check_output(
            [str(BINARY), 'list'], env=ENV, text=True), 'native settings discovered command')
        passed('discovery')
        search_demo()
        passed('search and view')
        check_tree('view', 'Hello from Docker', 'Clipboard write: not requested', 'End Extension')
        passed('permission status and end control visible')
        wait(lambda: any(event['type'] == 'create' for event in proxy_events), 'remote session created')
        session_id = next(event['id'] for event in proxy_events if event['type'] == 'create')
        before = subprocess.check_output([str(ARTIFACTS / 'paste')], text=True).strip()
        key(36)
        wait(deny_dialog, 'permission dialog with Deny')
        check_tree('permission-denied', 'Clipboard write: denied for this session')
        time.sleep(1)
        after = subprocess.check_output([str(ARTIFACTS / 'paste')], text=True).strip()
        assert before == after, 'clipboard changed during denied request'
        passed('action denied and clipboard unchanged')
        run(ARTIFACTS / 'ax', gui.pid, 'press', 'End Extension', stdout=subprocess.DEVNULL)
        check_tree('closed', 'entry:xcast:docker-extensions')
        wait(lambda: any(event['type'] == 'delete' and event['id'] == session_id and
                         event['status'] == 200 for event in proxy_events), 'remote session deleted')
        passed('normal close deletes remote session')
        # Closing the GUI session must cancel a pending permission dialog.
        search_demo()
        wait(lambda: len([event for event in proxy_events if event['type'] == 'create']) >= 2,
             'permission cancellation session created')
        cancelled_id = [event['id'] for event in proxy_events if event['type'] == 'create'][1]
        key(36)
        wait(lambda: permission_dialog() is not None, 'permission dialog before session close')
        key(53)
        check_root_search('permission-cancelled')
        wait(lambda: permission_dialog() is None, 'permission dialog dismissed on session close')
        wait(lambda: any(event['type'] == 'delete' and event['id'] == cancelled_id and
                         event['status'] == 200 for event in proxy_events), 'cancelled session deleted')
        assert before == subprocess.check_output([str(ARTIFACTS / 'paste')], text=True).strip(), \
            'clipboard changed during cancelled permission'
        passed('pending permission cancelled and session deleted')
        # Break only the private proxy, then restore it and launch a fresh session.
        search_demo()
        wait(lambda: len([event for event in proxy_events if event['type'] == 'create']) >= 3,
             'interrupted remote session created')
        interrupted_id = [event['id'] for event in proxy_events if event['type'] == 'create'][2]
        connection(False)
        check_tree('disconnected', 'Extension failed')
        passed('disconnect error visible')
        connection(True)
        key(53)
        check_root_search('after-disconnect')
        search_demo()
        wait(lambda: len([event for event in proxy_events if event['type'] == 'create']) >= 4,
             'remote session recreated after reconnect')
        reopened_id = [event['id'] for event in proxy_events if event['type'] == 'create'][3]
        key(53)
        wait(lambda: any(event['type'] == 'delete' and event['id'] == reopened_id and
                         event['status'] == 200 for event in proxy_events), 'reopened session deleted')
        passed('reconnect and reopen, then delete session')
        # Probe and clean up the interrupted session; the DELETE can fail while offline.
        status = session_request(interrupted_id, 'DELETE')
        observations['interrupted_session_cleanup'] = {
            'delete_status': status,
            'meaning': ('still present after reconnect; deleted by test' if status == 200 else
                        'already absent' if status == 404 else 'unexpected response'),
            'idle_expiry_verified': False,
        }
        assert status in (200, 404), f'interrupted session cleanup returned {status}'
        passed('interrupted session cleanup observed')
        if marker:
            search_demo()
            key(36)
            wait(lambda: permission_dialog() is not None, 'permission dialog before approved action')
            allow_clipboard(marker)
    (ARTIFACTS / 'result.json').write_text(json.dumps({'result': 'passed', 'checks': checks, 'observations': observations}, indent=2) + '\n')
    print(f'PASS Docker native GUI; artifacts {ARTIFACTS}')
except Exception as error:
    if gui and gui.poll() is None:
        save_tree('failure-ax.json', tree(gui.pid))
    (ARTIFACTS / 'result.json').write_text(json.dumps({'result': 'failed', 'checks': checks, 'observations': observations, 'error': str(error)}, indent=2) + '\n')
    print(f'FAIL Docker native GUI; artifacts {ARTIFACTS}')
    raise
finally:
    if gui and gui.poll() is None:
        gui.send_signal(signal.SIGTERM)
        try:
            gui.wait(timeout=5)
        except subprocess.TimeoutExpired:
            gui.kill()
            gui.wait(timeout=5)
    if source:
        subprocess.run([str(ARTIFACTS / 'helper'), 'source', source], check=False)
    if upstream_url and token:
        for event in proxy_events:
            if event.get('type') == 'create':
                try:
                    session_request(event['id'], 'DELETE')
                except (OSError, urllib.error.URLError):
                    pass
    if proxy and proxy.poll() is None:
        proxy.terminate()
        proxy.wait(timeout=5)
    shutil.rmtree(DATA, ignore_errors=True)
