#!/usr/bin/env python3
"""Exercise referenced snippet modifiers using a private X11 display and clipboard."""

import os
import re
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


def screenshot(name):
    if os.environ.get('EVIDENCE'):
        run('import', '-window', window, str(Path(os.environ['EVIDENCE']) / name))


with tempfile.TemporaryDirectory(prefix='xcast-reference-modifiers-') as directory:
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
        child = '  {argument name="value"} / {argument name="fallback" default="{clipboard}"} / {date} / {uuid}  '
        template = 'first=[{snippet name="Child" | trim | uppercase}] second=[{snippet name="Child" | trim | lowercase}]'
        fixtures = [
            ('child', 'Child', 'snippet', child),
            ('root', 'Fixture Root', 'snippet', template),
            ('plainchild', 'Plain Child', 'snippet', '  mixed Value  '),
            ('plain', 'Fixture Plain', 'snippet', '[{snippet name="Plain Child" | trim | uppercase}]'),
            ('missing', 'Fixture Missing', 'snippet', '{snippet name="Absent" | uppercase}'),
            ('duplicate1', 'Duplicate', 'snippet', 'one'), ('duplicate2', 'Duplicate', 'snippet', 'two'),
            ('ambiguous', 'Fixture Ambiguous', 'snippet', '{snippet name="Duplicate" | uppercase}'),
            ('branch', 'Branch', 'snippet', '{snippet name="Child"}'),
            ('nested', 'Fixture Nested', 'snippet', '{snippet name="Branch" | uppercase}'),
            ('bad', 'Fixture Bad', 'snippet', '{snippet name="Child" | bogus}'),
            ('malformed', 'Fixture Malformed', 'snippet', '{snippet name="Child" |}'),
            ('clipchild', 'Clipboard Child', 'snippet', '{clipboard}'),
            ('clip', 'Fixture Clipboard', 'snippet', '{snippet name="Clipboard Child" | uppercase}'),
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

            def clipboard():
                return run('xclip', '-selection', 'clipboard', '-o')

            def set_clipboard(value):
                subprocess.run(['xclip', '-selection', 'clipboard'], input=value, text=True, check=True)

            sentinel = 'private synthetic clipboard'
            set_clipboard(sentinel)
            search('Fixture Root')
            key('Return')
            screenshot('argument-form.png')
            key('Escape')
            assert clipboard() == sentinel and usage() == [], 'cancel'
            search('Fixture Root')
            key('Return')
            with sqlite3.connect(db) as connection:
                connection.execute('UPDATE entries SET target=? WHERE id=?', ('  new child  ', 'child'))
            run('xdotool', 'type', '--clearmodifiers', '--delay', '10', '{uuid}')
            key('Return')
            wait_for(lambda: clipboard() != sentinel, 'modified referenced snippet copy')
            result = clipboard()
            uuid = r'[0-9A-Fa-f]{8}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{12}'
            assert re.fullmatch(r'first=\[\{UUID\} / \{CLIPBOARD\} / .+ / ' + uuid + r'\] second=\[\{uuid\} / \{clipboard\} / .+ / ' + uuid + r'\]', result), repr(result)
            assert usage() == [('root', 1)], usage()
            with sqlite3.connect(db) as connection:
                assert connection.execute('SELECT target FROM entries WHERE id=?', ('root',)).fetchone()[0] == template
            print('PASS: child arguments/date/UUID render before per-reference transforms; token-like input/default stay literal; open form retains snapshot', flush=True)
            set_clipboard(sentinel)
            search('Fixture Root')
            key('Return')
            wait_for(lambda: clipboard() != sentinel, 'updated child copy')
            assert clipboard() == 'first=[NEW CHILD] second=[new child]', repr(clipboard())
            print('PASS: next invocation resolves edited child; parent template unchanged', flush=True)
            set_clipboard(sentinel)
            search('Fixture Plain')
            key('Return')
            wait_for(lambda: clipboard() != sentinel, 'no-argument reference copy')
            assert clipboard() == '[MIXED VALUE]', repr(clipboard())
            print('PASS: no-argument reference copy', flush=True)
            baseline = usage()
            set_clipboard(sentinel)
            for title in ('Fixture Missing', 'Fixture Ambiguous', 'Fixture Nested', 'Fixture Bad', 'Fixture Malformed', 'Fixture Clipboard'):
                search(title)
                key('Return')
                assert clipboard() == sentinel and usage() == baseline, title
                if title == 'Fixture Clipboard':
                    screenshot('unsupported-clipboard.png')
                print('PASS: ' + title + ' leaves clipboard and usage unchanged', flush=True)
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
