#!/usr/bin/env python3
"""Check account/billing presentation against the local Compose server, using owned fixtures."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import urllib.request
import uuid

ROOT = Path(__file__).resolve().parents[2]
OUT = Path(sys.argv[1]).resolve()
OUT.mkdir(parents=True, exist_ok=True)
(OUT / 'result.json').unlink(missing_ok=True)
BINARY = Path(os.environ.get('XCAST_ACCEPTANCE_BINARY', ROOT / 'target/debug/xcast-desktop'))


def run(*args, **kw):
    return subprocess.run([str(a) for a in args], check=True, capture_output=True, text=True, **kw).stdout.strip()


email = 'usability-' + uuid.uuid4().hex + '@example.invalid'
provision = run('docker', 'compose', 'exec', '-T', 'server', 'xcast-server', 'provision', email)
account = str(uuid.UUID(provision.split('Account: ')[1].splitlines()[0]))
token = provision.split('Token (shown once): ')[1].strip()
team = None
try:
    request = urllib.request.Request('http://127.0.0.1:8787/v1/teams',
        data=json.dumps({'name': 'Usability fixture'}).encode(),
        headers={'Authorization': 'Bearer ' + token, 'Content-Type': 'application/json'})
    with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(request, timeout=15) as response:
        team = str(uuid.UUID(json.load(response)['id']))
    with tempfile.TemporaryDirectory(prefix='xcast-account-ui-') as temp:
        base = Path(temp); data = base / 'data'; data.mkdir()
        (data / 'launcher-settings.json').write_text(json.dumps({'hotkey': 'ctrl+alt+meta+F16'}))
        (data / 'language.json').write_text('"en"')
        ax = base / 'ax'; capture = base / 'capture'
        run('swiftc', ROOT / 'scripts/acceptance/native-ax.swift', '-o', ax)
        run('swiftc', ROOT / 'scripts/acceptance/text-expansion-fixture.swift', '-o', capture)
        env = {**os.environ, 'XCAST_DATA_DIR': str(data), 'XCAST_SYNC_URL': 'http://127.0.0.1:8787',
            'XCAST_SYNC_TOKEN': token, 'XCAST_SAAS_KEYCHAIN_SERVICE': 'dev.xcast.acceptance.' + uuid.uuid4().hex}
        env.pop('XCAST_DEV_LAUNCH', None)
        with (OUT / 'launcher.log').open('w') as log:
            gui = subprocess.Popen([str(BINARY)], env=env, stdout=log, stderr=log)
            def tree():
                result = subprocess.run([str(ax), str(gui.pid)], capture_output=True, text=True)
                return json.loads(result.stdout) if result.returncode == 0 else []
            def find(label):
                return next((r for r in tree() if r.get('id') == label or r.get('label') == label), {})
            def wait(check):
                end = time.monotonic() + 30
                while time.monotonic() < end:
                    assert gui.poll() is None, 'GUI exited'
                    if check(): return
                    time.sleep(.15)
                raise AssertionError(json.dumps(tree()))
            def press(label): run(ax, gui.pid, 'press', label)
            def command(query, id):
                run(ax, gui.pid, 'set', 'input', query); wait(lambda: find(id)); press(id)
            def snapshot(name):
                rows = tree(); encoded = json.dumps(rows)
                assert account not in encoded and team not in encoded and token not in encoded, 'internal fields exposed'
                assert '```' not in encoded, 'raw JSON presentation'
                (OUT / (name + '.json')).write_text(json.dumps(rows, indent=2))
                run('osascript', '-e', f'tell application "System Events" to set frontmost of first application process whose unix id is {gui.pid} to true')
                run('screencapture', '-x', '-o', '-l', run(capture, 'window', gui.pid), OUT / (name + '.png'))
            try:
                wait(lambda: find('settings'))
                command('SaaS Account', 'entry:xcast:saas-account')
                wait(lambda: email in json.dumps(tree()) and 'Signed in' in json.dumps(tree()))
                snapshot('account')
                press('back'); wait(lambda: find('settings'))
                command('SaaS Teams', 'entry:xcast:saas-teams'); wait(lambda: find('Usability fixture'))
                assert team not in json.dumps(tree()), 'team UUID exposed'
                press('item:0')
                wait(lambda: 'Monthly AI requests' in json.dumps(tree()))
                visible = json.dumps(tree())
                assert 'Free' in visible and 'No subscription' in visible and '0 / 20' in visible, visible
                snapshot('billing')
                (OUT / 'result.json').write_text(json.dumps({'passed': True, 'real_local_server': True,
                    'account_summary': True, 'team_internal_ids_hidden': True, 'billing_entitlements_usage': True}, indent=2))
            finally:
                gui.terminate(); gui.wait(timeout=15)
finally:
    # Only UUIDs returned for this run's own account/team enter the cleanup SQL.
    sql = (f"DELETE FROM teams WHERE id='{team}';" if team else '') + f"DELETE FROM accounts WHERE id='{account}';"
    run('docker', 'compose', 'exec', '-T', 'postgres', 'psql', '-U', 'xcast', '-d', 'xcast', '-v', 'ON_ERROR_STOP=1', '-c', sql)
