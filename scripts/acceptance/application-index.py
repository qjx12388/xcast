#!/usr/bin/env python3
"""Verify the full native application list and background indexing with isolated data."""
import argparse
from contextlib import closing
import hashlib
import json
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import tempfile
import time
import uuid

ROOT = Path(__file__).resolve().parents[2]
APP = Path(os.environ.get('XCAST_ACCEPTANCE_BINARY', ROOT / 'target/release/bundle/XCast.app/Contents/MacOS/xcast-desktop'))


def osa(body):
    return subprocess.check_output(['osascript', '-e', 'tell application "System Events"\n' + body + '\nend tell'], text=True).strip()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, default=ROOT / 'output/application-index')
    output = parser.parse_args().output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    (output / 'result.json').unlink(missing_ok=True)
    applications = Path.home() / 'Applications'
    applications.mkdir(exist_ok=True)
    original_pid = int(osa('unix id of first application process whose frontmost is true'))
    with tempfile.TemporaryDirectory(prefix='xcast-index-data-') as data, \
         tempfile.TemporaryDirectory(prefix='xcast-index-fixture-', dir=applications) as fixture:
        root = Path(fixture)
        initial = root / 'XCast Index Initial.app'
        added = root / 'XCast Index Added.app'
        initial.mkdir()
        nested = root / 'a/b/c/d'
        nested.mkdir(parents=True)
        fixtures = [nested / f'XCast Index Tool {index:03}.app' for index in range(80)]
        for app in fixtures:
            app.mkdir()
        (Path(data) / 'language.json').write_text('"en"')
        (Path(data) / 'launcher-settings.json').write_text('{"hotkey":"ctrl+alt+meta+F16"}')
        ax, capture = (Path(data) / name for name in ('ax', 'capture'))
        for source, target in [('native-ax.swift', ax), ('system-window.swift', capture)]:
            subprocess.run(['swiftc', str(ROOT / 'scripts/acceptance' / source), '-o', str(target)], check=True)
        subprocess.run([str(ax), '--check'], check=True)
        env = dict(os.environ, XCAST_DATA_DIR=data, XCAST_AI_AVAILABLE='0',
                   XCAST_SAAS_KEYCHAIN_SERVICE='dev.xcast.acceptance.index.' + uuid.uuid4().hex)
        for key in ('XCAST_DEV_LAUNCH', 'XCAST_LANGUAGE'):
            env.pop(key, None)
        log = (output / 'launcher.log').open('w')
        process = subprocess.Popen([str(APP)], env=env, stdout=log, stderr=log)
        db = Path(data) / 'xcast.sqlite'

        def rows():
            result = subprocess.run([str(ax), str(process.pid)], capture_output=True, text=True)
            return json.loads(result.stdout) if result.returncode == 0 else []

        def action(operation, label, *values):
            subprocess.run([str(ax), str(process.pid), operation, label, *values], check=True, stdout=subprocess.DEVNULL)

        def listed():
            return {r['id'].removeprefix('entry:app:') for r in rows() if r.get('id', '').startswith('entry:app:')}

        def expected_apps():
            found = set()
            for directory in (Path('/Applications'), Path('/System/Applications'),
                              Path('/System/Library/CoreServices/Applications'), applications):
                for current, directories, _ in os.walk(directory, followlinks=False):
                    for name in directories[:]:
                        if name.endswith('.app'):
                            found.add(str(Path(current) / name))
                            directories.remove(name)
            return found

        def exists(path):
            try:
                with closing(sqlite3.connect(f'file:{db}?mode=ro', uri=True, timeout=2)) as conn:
                    return conn.execute('SELECT 1 FROM entries WHERE id = ? AND kind = ?',
                                        ('app:' + str(path), 'application')).fetchone() is not None
            except sqlite3.Error:
                return None

        def wait(predicate, label, timeout):
            end = time.monotonic() + timeout
            while time.monotonic() < end:
                if process.poll() is not None:
                    raise AssertionError('GUI process exited')
                if predicate():
                    return
                time.sleep(.5)
            raise AssertionError(label)

        try:
            wait(lambda: exists(initial), 'initial application scan', 30)
            expected = expected_apps()
            wait(lambda: expected <= listed(), 'empty search omitted installed applications', 30)
            assert len(expected) > 64, len(expected)
            (output / 'empty-search.json').write_text(json.dumps(rows(), indent=2))
            osa(f'set frontmost of first application process whose unix id is {process.pid} to true')
            time.sleep(.5)
            subprocess.run([str(capture), str(process.pid), 'capture-title', 'XCast', str(output / 'empty-search.png')], check=True)
            action('set', 'input', 'XCast Index Tool')
            fixture_paths = {str(app) for app in fixtures}
            wait(lambda: fixture_paths <= listed(), 'name search truncated more than 64 matches', 30)
            last_id = 'entry:app:' + str(fixtures[-1])
            action('focus', last_id)
            wait(lambda: any(r.get('id') == last_id and r.get('selected') and r.get('frame', [0, 0, 0, 0])[3] > 0 for r in rows()),
                 'last application could not be reached', 30)
            time.sleep(.5)
            (output / 'last-result.json').write_text(json.dumps(rows(), indent=2))
            subprocess.run([str(capture), str(process.pid), 'capture-title', 'XCast', str(output / 'last-result.png')], check=True)
            for name, query in [('Sublime Text.app', 'Sublime Text'), ('IntelliJ IDEA.app', 'IntelliJ IDEA')]:
                target = str(Path('/Applications') / name)
                if target in expected:
                    action('set', 'input', query)
                    wait(lambda: target in listed(), 'name search omitted ' + name, 30)
            action('set', 'input', '')
            wait(lambda: expected <= listed(), 'clearing search did not restore every application', 30)
            added.mkdir()
            wait(lambda: exists(added) and str(added) in listed(), 'periodic scan did not add fixture to list', 85)
            shutil.rmtree(added)
            wait(lambda: exists(added) is False and str(added) not in listed(), 'periodic scan did not remove fixture from list', 85)
            (output / 'result.json').write_text(json.dumps({
                'passed': True, 'installed_apps': len(expected) - len(fixtures) - 1,
                'fixture_apps': len(fixtures) + 1, 'all_empty_search_apps': len(expected),
                'name_search_matches': len(fixtures), 'deep_folder': True,
                'last_result_reachable': True, 'periodic_add_remove': True,
                'executable_sha256': hashlib.sha256(APP.read_bytes()).hexdigest(),
                'synthetic_keyboard_events': 0,
            }, indent=2) + '\n')
            print('PASS full application list, >64 name matches, last result, periodic addition/removal', flush=True)
        finally:
            process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
            log.close()
            try:
                osa(f'set frontmost of first application process whose unix id is {original_pid} to true')
            except subprocess.CalledProcessError:
                pass


if __name__ == '__main__':
    main()
