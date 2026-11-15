#!/usr/bin/env python3
"""Exercise Quicklink selection in isolated X11 with a stub opener."""
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import time


def run(*args):
    return subprocess.check_output(args, text=True).strip()


def key(value):
    run('xdotool', 'key', '--clearmodifiers', '--delay', '80', value)
    time.sleep(.3)


def wait_for(predicate, label):
    for _ in range(120):
        if predicate():
            return
        time.sleep(.1)
    raise AssertionError('Timed out: ' + label)



with tempfile.TemporaryDirectory(prefix='xcast-quicklink-selection-') as directory:
    root = Path(directory)
    data = root / 'data'
    data.mkdir()
    bindir = root / 'bin'
    bindir.mkdir()
    calls = root / 'calls'
    opener = bindir / 'xdg-open'
    opener.write_text('#!/bin/sh\nprintf "%s\\0" "$@" >> "$XCAST_TEST_CALLS"\n')
    opener.chmod(0o755)
    env = dict(os.environ, XCAST_DATA_DIR=str(data), XCAST_LANGUAGE='en',
               XCAST_HOTKEY='ctrl+alt+k', XDG_DATA_HOME=str(root / 'xdg'),
               PATH=str(bindir) + ':' + os.environ['PATH'], XCAST_TEST_CALLS=str(calls),
               TZ='UTC', LC_ALL='C.UTF-8', LANG='C.UTF-8', LANGUAGE='C')
    binary = str(Path(sys.argv[1]).resolve(strict=True))

    def start(log):
        process = subprocess.Popen([binary], env=env, stdout=log, stderr=log)
        def found():
            global window
            result = subprocess.run(['xdotool', 'search', '--onlyvisible', '--pid', str(process.pid),
                                     '--name', 'XCast'], capture_output=True, text=True)
            assert process.poll() is None, 'launcher exited'
            if result.stdout.strip():
                window = result.stdout.splitlines()[0]
                return True
            return False
        wait_for(found, 'launcher window')
        run('xdotool', 'windowfocus', '--sync', window)
        time.sleep(1)
        return process

    with (root / 'launcher.log').open('w+') as log:
        process = start(log)
        process.terminate()
        process.wait(timeout=10)
        db = data / 'xcast.sqlite'
        fixtures = [
            ('child', 'Selection Child', 'snippet', 'child {selection}'),
            ('plain', 'Fixture Selection Only', 'quicklink', 'https://example.test/?q={selection}'),
            ('mixed', 'Fixture Selection Mixed', 'quicklink', 'https://example.test/?root={selection}&arg={argument name="query"}&child={snippet name="Selection Child"}'),
            ('clipboard', 'Fixture Selection Clipboard', 'quicklink', 'https://example.test/?q={selection}&clip={clipboard}'),
        ]
        with sqlite3.connect(db) as connection:
            connection.executemany('INSERT INTO entries(id,title,kind,target) VALUES(?,?,?,?)', fixtures)
        process = start(log)
        try:
            def search(value):
                key('ctrl+a')
                run('xdotool', 'type', '--clearmodifiers', '--delay', '10', value)
                time.sleep(.5)

            def usage():
                with sqlite3.connect(db) as connection:
                    return connection.execute('SELECT id,launches FROM launcher_usage ORDER BY id').fetchall()

            def opened():
                return calls.read_bytes().split(b'\0')[:-1] if calls.exists() else []

            def screenshot(name):
                if os.environ.get('EVIDENCE'):
                    run('import', '-window', window, str(Path(os.environ['EVIDENCE']) / name))

            def reactivate():
                subprocess.run([binary], env=env, check=True, timeout=10)
                time.sleep(1)
                run('xdotool', 'windowfocus', '--sync', window)

            search('Fixture Selection Only')
            key('Return')
            screenshot('selection-only.png')
            key('ctrl+Return')
            assert not opened() and not usage(), (opened(), usage())
            screenshot('empty-error.png')
            run('xdotool', 'type', '--clearmodifiers', '--delay', '10', 'a&b')
            key('Return')
            run('xdotool', 'type', '--clearmodifiers', '--delay', '10', '{date}')
            screenshot('multiline.png')
            key('ctrl+Return')
            wait_for(lambda: len(opened()) == 1, 'selection-only open')
            assert opened()[0] == b'https://example.test/?q=a%26b%0A%7Bdate%7D', opened()
            print('PASS: selection-only form rejects empty; multiline literal selection URL encoded exactly', flush=True)
            reactivate()
            search('Fixture Selection Mixed')
            key('Return')
            run('xdotool', 'type', '--clearmodifiers', '--delay', '10', 'x&y')
            key('Tab')
            run('xdotool', 'type', '--clearmodifiers', '--delay', '10', 'selected {uuid}')
            screenshot('mixed-form.png')
            with sqlite3.connect(db) as connection:
                connection.execute('UPDATE entries SET target=? WHERE id=?', ('changed', 'child'))
            key('ctrl+Return')
            wait_for(lambda: len(opened()) == 2, 'mixed selection open')
            assert opened()[1] == b'https://example.test/?root=selected%20%7Buuid%7D&arg=x%26y&child=child%20selected%20%7Buuid%7D', opened()
            print('PASS: tab reaches selection; root and referenced selection encoded; prepared snapshot retained', flush=True)
            reactivate()
            baseline = usage()
            search('Fixture Selection Clipboard')
            key('Return')
            run('xdotool', 'type', '--clearmodifiers', '--delay', '10', 'selection')
            key('ctrl+Return')
            screenshot('clipboard-error.png')
            assert len(opened()) == 2 and usage() == baseline
            key('Escape')
            search('Fixture Selection Only')
            key('Return')
            key('Escape')
            assert len(opened()) == 2 and usage() == baseline
            print('PASS: clipboard unsupported and cancel produce no open or usage', flush=True)
        except Exception:
            log.flush()
            print((root / 'launcher.log').read_text(), file=sys.stderr)
            raise
        finally:
            process.terminate()
            process.wait(timeout=10)
            log.flush()
            if os.environ.get('EVIDENCE'):
                Path(os.environ['EVIDENCE'], 'launcher.log').write_text((root / 'launcher.log').read_text())
