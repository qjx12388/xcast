#!/usr/bin/env python3
"""Exercise Quicklink snippet references in isolated X11 with a stub opener."""
import os
from datetime import datetime, timedelta, timezone
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import time
from urllib.parse import quote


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


def dates(before, after):
    day = before.date()
    while day <= after.date():
        yield day.isoformat()
        day += timedelta(days=1)


with tempfile.TemporaryDirectory(prefix='xcast-quicklink-references-') as directory:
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
        child = '雪 &/% {argument name="query"} {date format="yyyy-MM-dd"}'
        template = 'https://example.test/?root={argument name="query"}&child={snippet name="Reference Child" | uppercase}'
        fixtures = [
            ('child', 'Reference Child', 'snippet', child),
            ('rawchild', 'Raw Child', 'snippet', 'a&b=2'),
            ('clipchild', 'Clipboard Child', 'snippet', '{clipboard}'),
            ('nestedchild', 'Nested Child', 'snippet', '{snippet name="Raw Child"}'),
            ('fourchild', 'Four Child', 'snippet', '{argument name="b"}{argument name="c"}{argument name="d"}'),
            ('good', 'Fixture Good', 'quicklink', template),
            ('raw', 'Fixture Raw', 'quicklink', 'https://example.test/?q={snippet name="Raw Child" | raw}'),
            ('cancel', 'Fixture Cancel', 'quicklink', 'https://example.test/?q={snippet name="Reference Child"}'),
            ('missing', 'Fixture Missing', 'quicklink', 'https://example.test/?q={snippet name="Absent Child"}'),
            ('nested', 'Fixture Nested', 'quicklink', 'https://example.test/?q={snippet name="Nested Child"}'),
            ('clipboard', 'Fixture Clipboard', 'quicklink', 'https://example.test/?q={snippet name="Clipboard Child"}'),
            ('four', 'Fixture Four', 'quicklink', 'https://example.test/?q={argument name="a"}{snippet name="Four Child"}'),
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

            before = datetime.now(timezone.utc)
            search('Fixture Good')
            key('Return')
            screenshot('arguments.png')
            # Editing the referenced entry after preparation must not change this invocation.
            with sqlite3.connect(db) as connection:
                connection.execute('UPDATE entries SET target=? WHERE id=?', ('changed', 'child'))
            value = 'a &/%{uuid}'
            run('xdotool', 'type', '--clearmodifiers', '--delay', '10', value)
            key('Return')
            wait_for(lambda: len(opened()) == 1 and ('good', 1) in usage(), 'encoded reference open')
            after = datetime.now(timezone.utc)
            expected = {('https://example.test/?root=' + quote(value, safe='') + '&child=' +
                         quote(('雪 &/% ' + value + ' ' + day).upper(), safe='')).encode()
                        for day in dates(before, after)}
            assert opened()[0] in expected, (opened(), expected)
            with sqlite3.connect(db) as connection:
                assert connection.execute('SELECT target FROM entries WHERE id=?', ('good',)).fetchone()[0] == template
                assert connection.execute('SELECT target FROM entries WHERE id=?', ('child',)).fetchone()[0] == 'changed'
                connection.execute('UPDATE entries SET target=? WHERE id=?', (child, 'child'))
            print('PASS: shared argument, uppercase reference, single URL encoding, UTC date and prepared snapshot', flush=True)
            reactivate()
            search('Fixture Raw')
            key('Return')
            wait_for(lambda: len(opened()) == 2 and ('raw', 1) in usage(), 'raw reference open')
            assert opened()[1] == b'https://example.test/?q=a&b=2', opened()
            print('PASS: raw modifier bypasses reference URL encoding', flush=True)
            reactivate()
            baseline = usage()
            search('Fixture Cancel')
            key('Return')
            key('Escape')
            assert len(opened()) == 2 and usage() == baseline, 'cancel'
            for title in ('Fixture Missing', 'Fixture Nested', 'Fixture Clipboard', 'Fixture Four'):
                search(title)
                key('Return')
                time.sleep(.5)
                assert len(opened()) == 2 and usage() == baseline, title
                if title == 'Fixture Clipboard':
                    screenshot('clipboard-error.png')
                print('PASS: ' + title + ' does not open or record usage', flush=True)
            print('PASS: cancel preserves open calls and usage', flush=True)
            # Saving validates syntax/URL without resolving the absent reference or clock.
            created = 'https://example.test/?q={snippet name="Absent Child"}&d={date format="yyyy-MM-dd"}'
            key('ctrl+l')
            run('xdotool', 'type', '--clearmodifiers', '--delay', '10', 'Fixture Created')
            key('Tab')
            run('xdotool', 'type', '--clearmodifiers', '--delay', '10', created)
            screenshot('create-quicklink.png')
            key('ctrl+Return')
            def saved():
                with sqlite3.connect(db) as connection:
                    return connection.execute('SELECT target FROM entries WHERE title=?', ('Fixture Created',)).fetchone()
            wait_for(saved, 'created quicklink')
            assert saved()[0] == created, saved()
            search('Fixture Created')
            key('Return')
            assert len(opened()) == 2 and usage() == baseline, 'missing created reference'
            key('ctrl+l')
            run('xdotool', 'type', '--clearmodifiers', '--delay', '10', 'Fixture Bad Scheme')
            key('Tab')
            run('xdotool', 'type', '--clearmodifiers', '--delay', '10', 'file://example.test/tmp/{date format="yyyy-MM-dd"}')
            key('ctrl+Return')
            with sqlite3.connect(db) as connection:
                assert connection.execute('SELECT count(*) FROM entries WHERE title=?', ('Fixture Bad Scheme',)).fetchone()[0] == 0
            screenshot('invalid-scheme.png')
            key('Escape')
            print('PASS: save accepts spaced reference/date attributes without lookup; missing reference fails on open; non-HTTP scheme rejected', flush=True)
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
