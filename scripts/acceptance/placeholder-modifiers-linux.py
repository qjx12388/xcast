#!/usr/bin/env python3
"""Exercise Quicklink argument opening with a private X11 display and stub opener."""
import os
import re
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


def screenshot(name):
    if os.environ.get('EVIDENCE'):
        run('import', '-window', window, str(Path(os.environ['EVIDENCE']) / name))


with tempfile.TemporaryDirectory(prefix='xcast-placeholder-modifiers-') as directory:
    root = Path(directory)
    data = root / 'data'
    data.mkdir()
    bindir = root / 'bin'
    bindir.mkdir()
    calls = root / 'calls'
    status = root / 'status'
    status.write_text('1')
    opener = bindir / 'xdg-open'
    opener.write_text('#!/bin/sh\nprintf "%s\\0" "$@" >> "$XCAST_TEST_CALLS"\nexit "$(cat "$XCAST_TEST_STATUS")"\n')
    opener.chmod(0o755)
    env = dict(os.environ, XCAST_DATA_DIR=str(data), XCAST_LANGUAGE='en',
               XCAST_HOTKEY='ctrl+alt+k', XDG_DATA_HOME=str(root / 'xdg'),
               PATH=str(bindir) + ':' + os.environ['PATH'],
               XCAST_TEST_CALLS=str(calls), XCAST_TEST_STATUS=str(status))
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
        snippet_template = ('chain={argument name="value" | trim | uppercase}; literal={argument name="value" | lowercase}; '
                            'json={argument name="value" | trim | json-stringify}; '
                            'default={argument name="fallback" default=" {uuid} " | trim}; '
                            'choice={argument name="choice" options="one, two" | uppercase}; '
                            'date={date | trim}; uuid={uuid | lowercase}')
        quick_template = ('https://example.test/?encoded={argument name="value" | uppercase}'
                          '&raw={argument name="value" | uppercase | raw}'
                          '&twice={argument name="value" | percent-encode}')
        fixtures = [
            ('snippet', 'Fixture Snippet', 'snippet', snippet_template),
            ('quick', 'Fixture Quick', 'quicklink', quick_template),
            ('cancel', 'Fixture Cancel', 'snippet', '{argument name="value" | uppercase}'),
            ('bad', 'Fixture Bad', 'snippet', '{argument name="value" | bogus}'),
            ('malformed', 'Fixture Malformed', 'snippet', '{argument name="value" |}'),
            ('clip', 'Fixture Clipboard', 'snippet', '{clipboard | uppercase}'),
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

            def clipboard():
                return run('xclip', '-selection', 'clipboard', '-o')

            def set_clipboard(value):
                subprocess.run(['xclip', '-selection', 'clipboard'], input=value, text=True, check=True)

            sentinel = 'private synthetic clipboard'
            set_clipboard(sentinel)
            search('Fixture Snippet')
            key('Return')
            run('xdotool', 'type', '--clearmodifiers', '--delay', '10', '  Hi {uuid}  ')
            key('Tab')
            key('Tab')
            key('Down')
            screenshot('snippet-form.png')
            key('Return')
            wait_for(lambda: clipboard() != sentinel, 'modified snippet copy')
            result = clipboard()
            assert re.fullmatch(r'chain=HI \{UUID\}; literal=  hi \{uuid\}  ; json="Hi \{uuid\}"; default=\{uuid\}; choice=ONE; date=.+; uuid=[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}', result), repr(result)
            assert ('snippet', 1) in usage(), usage()
            print('PASS: snippet modifier chains, literal token, default, choice, date and UUID', flush=True)
            baseline = usage()
            search('Fixture Quick')
            key('Return')
            value = 'a&b%20'
            run('xdotool', 'type', '--clearmodifiers', '--delay', '10', value)
            key('Return')
            wait_for(lambda: len(opened()) == 1, 'failed opener')
            expected = ('https://example.test/?encoded=' + quote(value.upper(), safe='') + '&raw=' + value.upper() + '&twice=' + quote(quote(value, safe=''), safe='')).encode()
            assert opened() == [expected], opened()
            assert usage() == baseline, usage()
            screenshot('failed-open.png')
            status.write_text('0')
            key('Return')
            wait_for(lambda: len(opened()) == 2 and ('quick', 1) in usage(), 'successful retry')
            assert opened() == [expected, expected], opened()
            with sqlite3.connect(db) as connection:
                assert connection.execute('SELECT target FROM entries WHERE id=?', ('quick',)).fetchone()[0] == quick_template
                assert connection.execute('SELECT target FROM entries WHERE id=?', ('snippet',)).fetchone()[0] == snippet_template
            print('PASS: repeated Quicklink modifiers encode, raw, explicit encoding; failure retains value, retry records one use, templates unchanged', flush=True)
            subprocess.run([binary], env=env, check=True, timeout=10)
            time.sleep(1)
            run('xdotool', 'windowfocus', '--sync', window)
            baseline = usage()
            set_clipboard(sentinel)
            search('Fixture Cancel')
            key('Return')
            key('Escape')
            for title in ('Fixture Bad', 'Fixture Malformed', 'Fixture Clipboard'):
                search(title)
                key('Return')
                assert clipboard() == sentinel and len(opened()) == 2 and usage() == baseline, title
                if title == 'Fixture Clipboard':
                    screenshot('unsupported-clipboard.png')
            print('PASS: cancel, unknown/malformed modifier and unsupported clipboard leave clipboard/open/usage unchanged', flush=True)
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
