#!/usr/bin/env python3
"""Exercise Quicklink argument opening with a private X11 display and stub opener."""
import os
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


with tempfile.TemporaryDirectory(prefix='xcast-quicklink-arguments-') as directory:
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
        template = 'https://example.test/?q={argument name="query"}&again={argument name="query"}&d={argument name="default" default="雪 &%{uuid}"}'
        fixtures = [
            ('good', 'Fixture Good', template),
            ('cancel', 'Fixture Cancel', 'https://example.test/?q={argument name="query"}'),
            ('four', 'Fixture Four', 'https://example.test/{argument name="a"}/{argument name="b"}/{argument name="c"}/{argument name="d"}'),
            ('malformed', 'Fixture Malformed', 'https://example.test/{argument name="broken"'),
            ('badurl', 'Fixture Bad URL', 'javascript:alert(1)'),
            ('application', 'Fixture Application', 'https://example.test/'),
        ]
        with sqlite3.connect(db) as connection:
            connection.executemany("INSERT INTO entries(id,kind,title,target) VALUES(?,'quicklink',?,?)", fixtures)
            connection.execute("INSERT INTO quicklink_metadata(id,application) VALUES('application','Safari')")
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
                if not calls.exists():
                    return []
                return calls.read_bytes().split(b'\0')[:-1]

            before = usage()
            search('Fixture Good')
            key('Return')
            screenshot('arguments.png')
            key('Return')
            assert opened() == [] and usage() == before, 'required empty field'
            screenshot('required.png')
            value = 'a &/%{uuid}'
            run('xdotool', 'type', '--clearmodifiers', '--delay', '10', value)
            key('Return')
            wait_for(lambda: len(opened()) == 1, 'failed opener invocation')
            time.sleep(1)
            expected = ('https://example.test/?q=' + quote(value, safe='') + '&again=' + quote(value, safe='') + '&d=' + quote('雪 &%{uuid}', safe='')).encode()
            assert opened() == [expected], opened()
            assert usage() == before, usage()
            screenshot('open-failed.png')
            status.write_text('0')
            key('Return')
            wait_for(lambda: len(opened()) == 2 and ('good', 1) in usage(), 'successful retry')
            assert opened() == [expected, expected], opened()
            with sqlite3.connect(db) as connection:
                assert connection.execute('SELECT target FROM entries WHERE id=?', ('good',)).fetchone()[0] == template
            print('PASS: required validation; encoded repeated input and Unicode default; failed opener retains fields; retry records one use and template unchanged', flush=True)
            # A successful open minimizes the launcher; reactivate the existing instance.
            subprocess.run([binary], env=env, check=True, timeout=10)
            time.sleep(1)
            run('xdotool', 'windowfocus', '--sync', window)
            search('Fixture Cancel')
            key('Return')
            key('Escape')
            assert len(opened()) == 2 and usage() == [('good', 1)], 'cancel'
            print('PASS: cancel does not open or record usage', flush=True)
            for title in ('Fixture Four', 'Fixture Malformed', 'Fixture Bad URL', 'Fixture Application'):
                search(title)
                key('Return')
                time.sleep(.5)
                assert len(opened()) == 2 and usage() == [('good', 1)], title
                if title == 'Fixture Application':
                    screenshot('unsupported-application.png')
                print('PASS: ' + title + ' does not open or record usage', flush=True)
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
