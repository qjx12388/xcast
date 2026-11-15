#!/usr/bin/env python3
"""Test snippet cursor copy in a disposable Xvfb display and profile only."""
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import time

binary = str(Path(sys.argv[1]).resolve(strict=True))
out = Path(os.environ['EVIDENCE'])
out.mkdir(parents=True, exist_ok=True)

def run(*args):
    return subprocess.check_output(args, text=True).strip()

def key(value):
    run('xdotool', 'key', '--clearmodifiers', '--delay', '80', value)
    time.sleep(.3)

def wait_for(predicate, label):
    for _ in range(120):
        if predicate(): return
        time.sleep(.1)
    raise AssertionError('Timed out: ' + label)

def clipboard():
    return subprocess.check_output(['xclip', '-selection', 'clipboard', '-o'])

def set_clipboard(value):
    subprocess.run(['xclip', '-selection', 'clipboard'], input=value, check=True)

with tempfile.TemporaryDirectory(prefix='xcast-cursor-linux-') as directory:
    root = Path(directory)
    data = root / 'data'
    data.mkdir()
    env = dict(os.environ, XCAST_DATA_DIR=str(data), XCAST_LANGUAGE='en',
               XCAST_HOTKEY='ctrl+alt+k', XDG_DATA_HOME=str(root / 'xdg'))
    def start(log):
        process = subprocess.Popen([binary], env=env, stdout=log, stderr=log)
        def found():
            global window
            result = subprocess.run(['xdotool', 'search', '--onlyvisible', '--pid', str(process.pid), '--name', 'XCast'], capture_output=True, text=True)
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
            ('child', 'Cursor Leaf', 'leaf{cursor}end'),
            ('root', 'Fixture Cursor Root', 'root{cursor}end input={argument name="value"} default={argument name="fallback" default="{cursor}"}'),
            ('reference', 'Fixture Cursor Reference', 'before {snippet name="Cursor Leaf"} after {argument name="value"}'),
            ('duplicate', 'Fixture Cursor Duplicate', 'a{cursor}b{cursor}c'),
            ('modified', 'Fixture Cursor Modified', '{snippet name="Cursor Leaf" | uppercase}'),
        ]
        with sqlite3.connect(db) as connection:
            connection.executemany("INSERT INTO entries(id,kind,title,target) VALUES(?,'snippet',?,?)", fixtures)
        process = start(log)
        try:
            def search(value):
                key('ctrl+a')
                run('xdotool', 'type', '--clearmodifiers', '--delay', '10', value)
                time.sleep(.5)
            def screenshot(name):
                run('import', '-window', window, str(out / (name + '.png')))
            def usage():
                with sqlite3.connect(db) as connection:
                    return connection.execute('SELECT id,launches FROM launcher_usage ORDER BY id').fetchall()
            sentinel = b'private cursor clipboard sentinel\n'
            set_clipboard(sentinel)
            before = usage()
            for title, name in [('Fixture Cursor Duplicate','duplicate-error'), ('Fixture Cursor Modified','modified-error')]:
                search(title)
                key('Return')
                screenshot(name)
                assert clipboard() == sentinel, (title, clipboard())
                assert usage() == before, (title, usage())
                print('PASS:', title, 'leaves exact clipboard bytes and usage unchanged', flush=True)
            search('Fixture Cursor Root')
            key('Return')
            run('xdotool', 'type', '--clearmodifiers', '--delay', '10', '{cursor}')
            screenshot('root-form')
            key('ctrl+Return')
            expected = b'rootend input={cursor} default={cursor}'
            wait_for(lambda: clipboard() == expected, 'root cursor copy')
            print('PASS: root cursor omitted; literal argument and default preserved exactly', flush=True)
            set_clipboard(sentinel)
            search('Fixture Cursor Reference')
            key('Return')
            screenshot('reference-form')
            with sqlite3.connect(db) as connection:
                connection.execute('UPDATE entries SET target=? WHERE id=?', ('edited{cursor}child', 'child'))
            run('xdotool', 'type', '--clearmodifiers', '--delay', '10', 'value')
            key('ctrl+Return')
            expected = b'before leafend after value'
            wait_for(lambda: clipboard() == expected, 'snapshotted leaf copy')
            print('PASS: referenced cursor omitted; prepared child snapshot survives database edit', flush=True)
            set_clipboard(sentinel)
            search('Fixture Cursor Reference')
            key('Return')
            run('xdotool', 'type', '--clearmodifiers', '--delay', '10', 'next')
            key('ctrl+Return')
            expected = b'before editedchild after next'
            wait_for(lambda: clipboard() == expected, 'updated leaf copy')
            print('PASS: next preparation reads edited child and removes its cursor', flush=True)
        except Exception:
            log.flush()
            print((root / 'launcher.log').read_text(), file=sys.stderr)
            raise
        finally:
            process.terminate()
            process.wait(timeout=10)
            log.flush()
            (out / 'launcher.log').write_text((root / 'launcher.log').read_text())
