#!/usr/bin/env python3
"""E2EE and named-session acceptance against local Compose, using disposable accounts."""
import argparse
import base64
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

HERE = Path(__file__).parent
spec = importlib.util.spec_from_file_location('private_sync', HERE / 'private-sync.py')
fixture = importlib.util.module_from_spec(spec)
spec.loader.exec_module(fixture)
run, sql = fixture.run, fixture.sql
request = fixture.registry.json_request
BINARY = fixture.BINARY


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--native', action='store_true')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    (output / 'result.json').unlink(missing_ok=True)
    base = 'http://127.0.0.1:8787'
    unique = uuid.uuid4().hex
    service = 'dev.xcast.acceptance.sync-security.' + unique
    accounts, services, results = [], [], {}
    recovery = None
    try:
        for label in ('first', 'other'):
            email = f'security-{unique}-{label}@example.invalid'
            provision = run('docker', 'compose', 'exec', '-T', 'server', 'xcast-server', 'provision', email)
            account = str(uuid.UUID(provision.split('Account: ')[1].splitlines()[0]))
            accounts.append(account)
            token = provision.split('Token (shown once): ')[1].splitlines()[0]
            if label == 'first':
                first, first_token, first_email = account, token, email
                password = secrets.token_urlsafe(24)
                run('docker', 'compose', 'exec', '-T', 'server', 'xcast-server', 'set-password', email,
                    '--password-stdin', data=password + '\n' + password + '\n')
                status, login = request(base, '/v1/login', method='POST',
                    data={'email': email, 'password': password})
                assert status == 200
                first_token = login['token']
            else:
                other, other_token = account, token
        with tempfile.TemporaryDirectory(prefix='xcast-sync-security-', dir='/tmp') as temp:
            temp = Path(temp)
            def device(label, token=first_token):
                name = service + '.' + label
                services.append(name)
                return {**{k: v for k, v in os.environ.items() if k != 'XCAST_SYNC_TOKEN'},
                        'XCAST_SYNC_URL': base, 'XCAST_DATA_DIR': str(temp / label),
                        'XCAST_SAAS_KEYCHAIN_SERVICE': name, 'XCAST_SYNC_TOKEN': token}
            a, b = device('a'), device('b')
            def cli(env, *args, data=None, success=True):
                return run(BINARY, *args, env=env, data=data, success=success)
            def items(env):
                return json.loads(cli(env, 'list'))
            def state(env):
                with sqlite3.connect(Path(env['XCAST_DATA_DIR']) / 'xcast.sqlite') as db:
                    return [db.execute('SELECT * FROM ' + table + ' ORDER BY 1').fetchall()
                            for table in ('entries', 'sync_items', 'sync_cursors', 'sync_encryption', 'launcher_preferences', 'launcher_usage', 'launcher_sync')]
            def api(path, token=first_token, method='GET', data=None, expected=200):
                status, body = request(base, path, token, method, data)
                assert status == expected, f'{method} {path}: {status}, expected {expected}'
                return body
            cli(a, 'add-snippet', 'E2EE secret snippet', 'E2EE secret body')
            cli(a, 'add-link', 'E2EE secret link', 'https://example.invalid/private')
            cli(a, 'add-note', 'E2EE secret note', 'E2EE private note body')
            cli(a, 'sync')
            cli(b, 'sync')
            # Seed owned SQLite fixtures through the same dirty-field contract as native setters.
            def setting(env, alias=None, favorite=None):
                with sqlite3.connect(Path(env['XCAST_DATA_DIR']) / 'xcast.sqlite') as db:
                    if alias is not None:
                        db.execute("INSERT INTO launcher_preferences(id,alias,hotkey) VALUES('xcast:calculator',?,'alt+KeyL') ON CONFLICT(id) DO UPDATE SET alias=excluded.alias", (alias,))
                    if favorite is not None:
                        db.execute("INSERT INTO launcher_usage(id,favorite,launches) VALUES('xcast:calculator',?,7) ON CONFLICT(id) DO UPDATE SET favorite=excluded.favorite", (favorite,))
                    db.execute("INSERT INTO launcher_sync(id,dirty_alias,dirty_favorite) VALUES('xcast:calculator',?,?) ON CONFLICT(id) DO UPDATE SET dirty_alias=MAX(dirty_alias,excluded.dirty_alias),dirty_favorite=MAX(dirty_favorite,excluded.dirty_favorite),local_version=local_version+1", (alias is not None,favorite is not None))
            def saved(env):
                with sqlite3.connect(Path(env['XCAST_DATA_DIR']) / 'xcast.sqlite') as db:
                    return db.execute("SELECT p.alias,u.favorite,p.hotkey,u.launches FROM launcher_preferences p JOIN launcher_usage u ON p.id=u.id WHERE p.id='xcast:calculator'").fetchone()
            setting(a, alias='private-math',favorite=True)
            cli(a,'sync'); cli(b,'sync')
            assert saved(b)==('private-math',1,'',0),'device shortcuts/usage leaked'
            setting(a,alias='offline-math')
            before=state(a)
            offline={**a, 'HTTP_PROXY':'http://127.0.0.1:1','http_proxy':'http://127.0.0.1:1','ALL_PROXY':'http://127.0.0.1:1','all_proxy':'http://127.0.0.1:1','NO_PROXY':'','no_proxy':''}
            cli(offline,'sync',success=False); assert state(a)==before
            setting(b,favorite=False); cli(b,'sync'); cli(a,'sync'); cli(b,'sync')
            assert saved(a)==('offline-math',0,'alt+KeyL',7)
            assert saved(b)[:2]==('offline-math',0)
            settings=api('/v1/sync/settings?after=0')['items']
            assert settings[0]['payload']=={'alias':'offline-math','favorite':False}
            results['launcherSettingsRoundtripOfflineFieldMergeAndLocalShortcuts']=True
            before_rows = sql(f"SELECT json_agg(t)::text FROM (SELECT collection,item_id,revision,deleted,payload FROM sync_items WHERE account_id='{first}' ORDER BY collection,item_id) t")
            rows = json.loads(before_rows)
            assert 'E2EE secret' in before_rows
            # A stale migration must leave every plaintext row and configuration unchanged.
            dummy_key = 'a' * 64
            dummy_envelope = {'v': 1, 'key_id': dummy_key, 'nonce': base64.b64encode(bytes(12)).decode(),
                              'ciphertext': base64.b64encode(bytes(16)).decode()}
            snapshot = [{'collection': r['collection'], 'item_id': r['item_id'],
                         'expected_revision': r['revision'] + 1,
                         'encrypted_id': 'enc:' + hashlib.sha256(r['item_id'].encode()).hexdigest(),
                         'payload': dummy_envelope, 'deleted': r['deleted']} for r in rows]
            api('/v1/sync-encryption', method='PUT', data={'key_id': dummy_key, 'verifier': dummy_envelope,
                                                         'items': snapshot}, expected=409)
            assert sql(f"SELECT json_agg(t)::text FROM (SELECT collection,item_id,revision,deleted,payload FROM sync_items WHERE account_id='{first}' ORDER BY collection,item_id) t") == before_rows
            assert api('/v1/sync-encryption')['key_id'] is None
            results['staleUpgradeIsAtomic'] = True
            cli(b, 'add-snippet', 'E2EE secret snippet', 'Local edit during migration')
            cli(a, 'encryption', 'enable')
            assert 'enabled' in cli(a, 'encryption', 'status')
            recovery = cli(a, 'encryption', 'export').strip()  # Keep recovery keys in memory only.
            assert len(base64.b64decode(recovery)) == 32
            stored = json.loads(sql(f"SELECT json_agg(t)::text FROM (SELECT item_id,payload FROM sync_items WHERE account_id='{first}' ORDER BY collection,item_id) t"))
            assert len(stored) == 4
            for row in stored:
                assert row['item_id'].startswith('enc:') and len(row['item_id']) == 68
                assert set(row['payload']) == {'v', 'key_id', 'nonce', 'ciphertext'}
                assert 'E2EE secret' not in json.dumps(row)
                assert recovery not in json.dumps(row)
            results['encryptedContentsAndOpaqueIdentifiers'] = True
            config = api('/v1/sync-encryption')
            for deleted in (False, True):
                api('/v1/sync/snippets/plaintext-id', method='PUT',
                    data={'deleted': deleted, 'payload': None if deleted else {'text': 'plaintext'},
                          'expected_revision': None}, expected=400)
            results['plaintextWritesAndDeletesRejected'] = True
            before = state(b)
            assert 'recovery key required' in cli(b, 'sync', success=False)
            assert state(b) == before
            cli(b, 'encryption', 'import', data=base64.b64encode(os.urandom(32)).decode(), success=False)
            assert state(b) == before
            cli(b, 'encryption', 'import', data=recovery + '\n')
            cli(b, 'sync')
            assert saved(b)[:2]==('offline-math',0)
            setting(b,alias='encrypted-math',favorite=True); cli(b,'sync'); cli(a,'sync')
            assert saved(a)==('encrypted-math',1,'alt+KeyL',7)
            encrypted_settings=api('/v1/sync/settings?after=0')['items']
            assert all(i['item_id'].startswith('enc:') and 'ciphertext' in i['payload'] for i in encrypted_settings)
            assert 'encrypted-math' not in json.dumps(encrypted_settings)
            results['encryptedLauncherSettingsRoundtrip']=True
            values = items(b)
            assert len(values) == 4
            assert sum(v['title'].endswith('(conflict copy)') for v in values) == 1
            assert any(v['target'] == 'Local edit during migration' for v in values)
            results['missingWrongAndRecoveredKeyRetainLocalEdits'] = True
            cli(a, 'sync')
            assert len(items(a)) == 4
            snippet = next(i for i in values if i['title'] == 'E2EE secret snippet')
            cli(b, 'delete', snippet['id'])
            cli(b, 'sync')
            cli(a, 'sync')
            assert not any(i['id'] == snippet['id'] for i in items(a))
            tombstones = json.loads(sql(f"SELECT json_agg(payload)::text FROM sync_items WHERE account_id='{first}' AND deleted"))
            assert tombstones and all(isinstance(i, dict) and 'ciphertext' in i for i in tombstones)
            cli(a, 'add-snippet', 'Encrypted new record', 'New body')
            cli(a, 'sync')
            cli(b, 'sync')
            cli(a, 'add-snippet', 'Encrypted new record', 'Edited body')
            cli(a, 'sync')
            cli(b, 'sync')
            assert any(i['title'] == 'Encrypted new record' and i['target'] == 'Edited body' for i in items(b))
            results['encryptedCreateEditDeleteAndConflictRoundtrip'] = True
            # Simulate an interrupted enable: encrypted server, old local revisions, retained Keychain key.
            with sqlite3.connect(Path(a['XCAST_DATA_DIR']) / 'xcast.sqlite') as db:
                db.execute('DELETE FROM sync_encryption')
            cli(a, 'sync')
            assert len(items(a)) == len(items(b))
            before = state(a)
            sql(f"DELETE FROM sync_encryption WHERE account_id='{first}'")
            try:
                assert 'downgrade' in cli(a, 'sync', success=False)
                assert state(a) == before
            finally:
                verifier = json.dumps(config['verifier']).replace("'", "''")
                sql(f"INSERT INTO sync_encryption(account_id,key_id,verifier) VALUES('{first}','{config['key_id']}','{verifier}'::jsonb)")
            results['crashRebaseAndDowngradeProtection'] = True
            # Login creates a separately named, expiring session without returning token hashes.
            status, login = request(base, '/v1/login', method='POST',
                data={'email': first_email, 'password': password, 'device_name': 'Second Mac'})
            assert status == 200
            second_token = login['token']
            sessions = api('/v1/sessions', token=second_token)
            current = next(s for s in sessions if s['current'])
            assert current['device_name'] == 'Second Mac'
            assert current['last_used_at'] and current['expires_at']
            assert all(set(s) == {'id', 'device_name', 'created_at', 'last_used_at', 'expires_at', 'revoked_at', 'current'} for s in sessions)
            cli(a, 'sessions', 'rename', 'First Mac')
            assert 'First Mac' in cli(a, 'sessions', 'list')
            for name in ('', 'bad\nname', 'a' * 101):
                api('/v1/sessions/current', method='PATCH', data={'device_name': name}, expected=400)
            other_session = next(s for s in api('/v1/sessions', token=other_token) if s['current'])
            api('/v1/sessions/' + other_session['id'], method='DELETE', expected=404)
            api('/v1/account', token=other_token)
            api('/v1/sessions/' + current['id'], method='DELETE', expected=204)
            api('/v1/account', token=second_token, expected=401)
            expired = api('/v1/tokens', method='POST')['token']
            token_hash = hashlib.sha256(expired.encode()).hexdigest()
            sql(f"UPDATE api_tokens SET expires_at=now()-interval '1 second' WHERE token_hash='{token_hash}'")
            api('/v1/account', token=expired, expected=401)
            another = api('/v1/tokens', method='POST')['token']
            cli(a, 'sessions', 'revoke-others')
            api('/v1/account', token=another, expected=401)
            api('/v1/account')
            results['sessionNamesCurrentExpiryIsolationAndRevocation'] = True
            cli(a, 'sync', 'enable')
            cli(a, 'logout')
            assert 'disabled' in cli(a, 'sync', 'status')
            api('/v1/account', expected=401)
            results['logoutDisablesSyncAndRevokesRemoteSession'] = True
            if args.native:
                def window(env, label, recovery=None, enable=False):
                    command = ['python3', str(HERE / 'sync-security-window.py'), '--output', str(output / label)]
                    if enable:
                        command.append('--enable-only')
                    with (output / (label + '-acceptance.log')).open('w') as log:
                        result = subprocess.run(command, env=env, input=(recovery or '') + '\n', text=True,
                                                stdout=log, stderr=subprocess.STDOUT)
                    assert result.returncode == 0, f'{label} acceptance failed; inspect its log'
                    return json.loads((output / label / 'result.json').read_text())
                results['nativeEnable'] = window(device('native-enable', other_token), 'native-enable', enable=True)
                assert api('/v1/sync-encryption', token=other_token)['key_id']
                native = device('native')
                native.pop('XCAST_SYNC_TOKEN')
                cli(native, 'login', first_email, data=password + '\n')
                status, victim = request(base, '/v1/login', method='POST',
                    data={'email': first_email, 'password': password, 'device_name': 'Revocation fixture'})
                assert status == 200
                status, keeper = request(base, '/v1/login', method='POST',
                    data={'email': first_email, 'password': password, 'device_name': 'Other session fixture'})
                assert status == 200
                # Revoke the most recent row using the native single-session action.
                results['native'] = window(native, 'native', recovery=recovery)
                api('/v1/account', token=victim['token'], expected=401)
                api('/v1/account', token=keeper['token'], expected=401)
                assert all(s['revoked_at'] for s in json.loads(sql(
                    f"SELECT json_agg(t)::text FROM (SELECT revoked_at FROM api_tokens WHERE account_id='{first}') t")))
    finally:
        for name in services:
            for keychain_account in ['session'] + ['private-sync-key:' + hashlib.sha256((base + '/\n' + account).encode()).hexdigest() for account in accounts]:
                subprocess.run(['security', 'delete-generic-password', '-s', name, '-a', keychain_account], capture_output=True)
        for account in reversed(accounts):
            sql(f"DELETE FROM accounts WHERE id='{uuid.UUID(account)}'")
        recovery = None
    results['ownedFixturesRemoved'] = True
    (output / 'result.json').write_text(json.dumps(results, indent=2) + '\n')
    print(json.dumps(results, indent=2))


if __name__ == '__main__':
    main()
