#!/usr/bin/env python3
"""Private-sync acceptance against the running local Compose service; owned fixtures only."""
import argparse
import fcntl
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import secrets
import sqlite3
import subprocess
import tempfile
import uuid

ROOT = Path(__file__).resolve().parents[2]
BINARY = Path(os.environ.get('XCAST_ACCEPTANCE_BINARY', ROOT / 'target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop'))
spec = importlib.util.spec_from_file_location('registry', Path(__file__).with_name('store-registry.py'))
registry = importlib.util.module_from_spec(spec)
spec.loader.exec_module(registry)


def run(*args, env=None, data=None, success=True):
    result = subprocess.run([str(a) for a in args], env=env, input=data, capture_output=True, text=True,
                            timeout=120)
    assert (result.returncode == 0) == success, f'{Path(str(args[0])).name} {args[1:2]} returned {result.returncode}'
    return result.stdout if success else result.stderr


def sql(statement):
    return run('docker', 'compose', 'exec', '-T', 'postgres', 'psql', '-v', 'ON_ERROR_STOP=1',
               '-U', 'xcast', '-d', 'xcast', '-Atc', statement).strip()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, required=True)
    native_mode = parser.add_mutually_exclusive_group()
    native_mode.add_argument('--native', action='store_true')
    native_mode.add_argument('--scheduler-only', action='store_true',
                             help='verify the running native scheduler via CLI settings, without window interaction')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    (output / 'result.json').unlink(missing_ok=True)
    base = 'http://127.0.0.1:8787'
    unique = uuid.uuid4().hex
    service = 'dev.xcast.acceptance.private-sync.' + unique
    accounts = []
    results = {}
    try:
        for label in ('first', 'other'):
            email = f'private-sync-{unique}-{label}@example.invalid'
            provision = run('docker', 'compose', 'exec', '-T', 'server', 'xcast-server', 'provision', email)
            account = str(uuid.UUID(provision.split('Account: ')[1].splitlines()[0]))
            accounts.append(account)
            password = secrets.token_urlsafe(24)
            run('docker', 'compose', 'exec', '-T', 'server', 'xcast-server', 'set-password', email,
                '--password-stdin', data=password + '\n' + password + '\n')
            if label == 'first':
                first_email, first_password = email, password
            else:
                other_email, other_password = email, password
        with tempfile.TemporaryDirectory(prefix='xcast-private-sync-') as temp:
            temp = Path(temp)
            env = {**os.environ, 'XCAST_SYNC_URL': base, 'XCAST_DATA_DIR': str(temp / 'first'),
                   'XCAST_SAAS_KEYCHAIN_SERVICE': service}
            env.pop('XCAST_SYNC_TOKEN', None)
            cli = lambda *a, **kw: run(BINARY, *a, env=kw.pop('env', env), **kw)
            assert 'disabled' in cli('sync', 'status')
            cli('add-snippet', 'Keychain sync fixture', 'Owned content')
            assert cli('login', first_email, data=first_password + '\n').strip() == 'Logged in successfully'
            cli('sync')  # No environment token exists.
            status, listing = registry.json_request(base, '/v1/login', method='POST',
                data={'email': first_email, 'password': first_password})
            assert status == 200
            token = listing['token']
            items = registry.json_request(base, '/v1/sync/snippets?after=0', token)[1]['items']
            assert any(i['payload']['title'] == 'Keychain sync fixture' for i in items)
            results['keychainOnlyPrivateSync'] = True
            # A fresh login rotates the token without rebinding the library.
            cli('login', first_email, data=first_password + '\n')
            cli('sync')
            results['sameAccountNewLogin'] = True
            # A second desktop has no Keychain item and uses provisioned-token fallback.
            second = {**env, 'XCAST_DATA_DIR': str(temp / 'second'),
                      'XCAST_SAAS_KEYCHAIN_SERVICE': service + '.absent', 'XCAST_SYNC_TOKEN': token}
            cli('sync', env=second)
            assert any(i['title'] == 'Keychain sync fixture' for i in json.loads(cli('list', env=second)))
            cli('add-link', 'Second desktop Quicklink', 'https://example.invalid/private-sync', env=second)
            cli('add-note', 'Second desktop Note', 'Roundtrip body', env=second)
            cli('sync', env=second)
            cli('sync')
            entries = json.loads(cli('list'))
            assert any(i['title'] == 'Second desktop Quicklink' for i in entries)
            note = next(i for i in entries if i['title'] == 'Second desktop Note')
            assert note['target'] == 'Roundtrip body'
            cli('delete', note['id'], env=second)
            cli('sync', env=second)
            cli('sync')
            assert not any(i['id'] == note['id'] for i in json.loads(cli('list')))
            results['twoDesktopRoundtripAndEnvironmentFallback'] = True
            # A present Keychain item takes priority over a deliberately invalid fallback.
            cli('sync', env={**env, 'XCAST_SYNC_TOKEN': 'invalid-fallback'})
            results['keychainPrecedesEnvironment'] = True
            # Malformed Keychain records are covered by session's isolated host-process test.
            db = temp / 'first/xcast.sqlite'
            def state():
                with sqlite3.connect(db) as connection:
                    return [connection.execute('SELECT * FROM ' + table + ' ORDER BY 1').fetchall()
                            for table in ('entries', 'sync_items', 'sync_cursors', 'sync_binding')]
            before = state()
            cli('login', other_email, data=other_password + '\n')
            assert 'another sync account or server' in cli('sync', success=False)
            assert state() == before
            results['differentAccountRetainsLibraryAndCursors'] = True
            cli('login', first_email, data=first_password + '\n')
            cli('sync')
            cli('add-snippet', 'Offline retained fixture', 'Still local')
            before = state()
            # Keep the credential's origin; an unreachable proxy simulates network failure.
            offline = {**env, 'HTTP_PROXY': 'http://127.0.0.1:1', 'http_proxy': 'http://127.0.0.1:1',
                       'ALL_PROXY': 'http://127.0.0.1:1', 'all_proxy': 'http://127.0.0.1:1',
                       'NO_PROXY': '', 'no_proxy': ''}
            assert 'error sending request' in cli('sync', env=offline, success=False)
            assert state() == before
            cli('sync')
            results['offlineRetainsChangesAndRetrySucceeds'] = True
            with db.with_suffix('.sync-lock').open('r+') as lock:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                assert 'already running' in cli('sync', success=False)
            results['crossProcessSyncExclusion'] = True
            legacy = {**second, 'XCAST_DATA_DIR': str(temp / 'legacy')}
            cli('add-snippet', 'Legacy binding fixture', 'Retained migration', env=legacy)
            with sqlite3.connect(temp / 'legacy/xcast.sqlite') as connection:
                fingerprint = hashlib.sha256((base + '/\n' + token).encode()).hexdigest()
                connection.execute('INSERT INTO sync_binding VALUES (1, ?)', (fingerprint,))
            cli('sync', env=legacy)
            results['matchingLegacyTokenUpgrade'] = True
            denied = {**second, 'XCAST_DATA_DIR': str(temp / 'denied'), 'XCAST_SYNC_TOKEN': 'invalid'}
            cli('add-note', 'Unauthorized retained fixture', 'Still pending', env=denied)
            cli('sync', env=denied, success=False)
            with sqlite3.connect(temp / 'denied/xcast.sqlite') as connection:
                assert connection.execute('SELECT count(*) FROM sync_binding').fetchone()[0] == 0
                assert connection.execute('SELECT pending FROM sync_items').fetchone()[0] == 1
            cli('sync', env={**denied, 'XCAST_SYNC_TOKEN': token})
            results['unauthorizedDoesNotBindOrClearPending'] = True
            cli('sync', 'enable')
            assert 'enabled' in cli('sync', 'status')
            cli('logout')
            assert 'disabled' in cli('sync', 'status')
            results['logoutDisablesBackgroundSync'] = True
            cli('login', first_email, data=first_password + '\n')
            cli('sync', 'disable')
            assert 'disabled' in cli('sync', 'status')
            results['backgroundOptInPersists'] = True
            if args.native or args.scheduler_only:
                native_env = {**env, 'XCAST_DATA_DIR': str(temp / 'native')}
                label = 'scheduler' if args.scheduler_only else 'native'
                command = ['python3', str(ROOT / 'scripts/acceptance/private-sync-window.py'),
                           '--output', str(output / label)]
                if args.scheduler_only:
                    command.append('--scheduler-only')
                with (output / (label + '-acceptance.log')).open('w') as log:
                    subprocess.run(command, env=native_env,
                                   stdout=log, stderr=subprocess.STDOUT, check=True)
                results[label] = json.loads((output / label / 'result.json').read_text())
    finally:
        # Never inspect or remove the user's normal Keychain session or unrelated accounts.
        try:
            subprocess.run(['security', 'delete-generic-password', '-s', service, '-a', 'session'],
                           capture_output=True, timeout=30)
        finally:
            for account in reversed(accounts):
                sql(f"DELETE FROM accounts WHERE id='{uuid.UUID(account)}'")
            for account in accounts:
                assert sql(f"SELECT count(*) FROM accounts WHERE id='{uuid.UUID(account)}'") == '0'
    results['ownedFixturesRemoved'] = True
    (output / 'result.json').write_text(json.dumps(results, indent=2) + '\n')
    print(json.dumps(results, indent=2))


if __name__ == '__main__':
    main()
