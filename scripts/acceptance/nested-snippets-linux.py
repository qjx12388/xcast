#!/usr/bin/env python3
"""Check nested snippet copy in an isolated X11 display and disposable profile.

Run under Xvfb with a window manager, xdotool and xclip. The display and
clipboard must be disposable; this script intentionally writes to them.
"""
import os
from pathlib import Path
import re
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


def clipboard():
    return run('xclip', '-selection', 'clipboard', '-o')


def screenshot(name):
    if os.environ.get('EVIDENCE'):
        run('import', '-window', window, str(Path(os.environ['EVIDENCE']) / name))


def set_clipboard(value):
    subprocess.run(['xclip', '-selection', 'clipboard'], input=value, text=True, check=True)


with tempfile.TemporaryDirectory(prefix='xcast-nested-snippets-') as directory:
    root = Path(directory)
    data = root / 'data'
    data.mkdir()
    env = dict(os.environ, XCAST_DATA_DIR=str(data), XCAST_LANGUAGE='en',
               XCAST_HOTKEY='ctrl+alt+k', XDG_DATA_HOME=str(root / 'xdg'))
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
            ('leaf', 'Leaf', 'leaf={argument name="who"} default={argument name="suffix" default="{uuid}"} date={date} uuid={uuid}'),
            ('good', 'Fixture Good', 'before {snippet name="Leaf"} after'),
            ('missing', 'Fixture Missing', '{snippet name="Not Here"}'),
            ('duplicate1', 'Duplicate', 'one'), ('duplicate2', 'Duplicate', 'two'),
            ('ambiguous', 'Fixture Ambiguous', '{snippet name="Duplicate"}'),
            ('branch', 'Branch', '{snippet name="Leaf"}'),
            ('multi', 'Fixture Multi', '{snippet name="Branch"}'),
            ('self', 'Fixture Self', '{snippet name="Fixture Self"}'),
            ('clipchild', 'Clip Child', '{clipboard}'),
            ('cliproot', 'Fixture Child Clipboard', '{snippet name="Clip Child"}'),
            ('end', 'End', 'te}'), ('seam', 'Fixture Seam', '{da{snippet name="End"}'),
        ]
        with sqlite3.connect(db) as connection:
            connection.executemany('INSERT INTO entries(id,kind,title,target) VALUES(?,\'snippet\',?,?)', fixtures)
        process = start(log)
        try:
            def search(value):
                key('ctrl+a')
                run('xdotool', 'type', '--clearmodifiers', '--delay', '10', value)
                time.sleep(.5)

            def usage():
                with sqlite3.connect(db) as connection:
                    return connection.execute('SELECT id,launches FROM launcher_usage ORDER BY id').fetchall()

            sentinel = 'nested synthetic clipboard sentinel'
            set_clipboard(sentinel)
            before = usage()
            for title in ('Fixture Missing', 'Fixture Ambiguous', 'Fixture Multi', 'Fixture Self', 'Fixture Child Clipboard', 'Fixture Seam'):
                search(title)
                key('Return')
                assert clipboard() == sentinel and usage() == before, title
                if title == 'Fixture Missing':
                    screenshot('missing-reference.png')
                print('PASS: ' + title + ' leaves clipboard and usage unchanged', flush=True)

            search('Fixture Good')
            key('Return')
            screenshot('child-arguments.png')
            key('Return')
            assert clipboard() == sentinel and usage() == before, 'required child argument must block copy'
            with sqlite3.connect(db) as connection:
                connection.execute('UPDATE entries SET target=? WHERE id=?', ('edited child', 'leaf'))
            run('xdotool', 'type', '--clearmodifiers', '{clipboard}')
            key('ctrl+Return')
            wait_for(lambda: clipboard() != sentinel, 'nested snippet copy')
            result = clipboard()
            assert re.fullmatch(r'before leaf=\{clipboard\} default=\{uuid\} date=.+ uuid=[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12} after', result), repr(result)
            assert ('good', 1) in usage(), usage()
            screenshot('dynamic-copied.png')
            print('PASS: open form retains resolved child snapshot; child argument, literal input/default, date and UUID render', flush=True)
            set_clipboard(sentinel)
            search('Fixture Good')
            key('Return')
            wait_for(lambda: clipboard() != sentinel, 'updated child copy')
            assert clipboard() == 'before edited child after', repr(clipboard())
            with sqlite3.connect(db) as connection:
                rows = dict(connection.execute('SELECT id,target FROM entries'))
            assert rows['good'] == fixtures[1][2] and rows['leaf'] == 'edited child'
            print('PASS: next launch reads edited child; stored parent template remains unchanged', flush=True)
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
