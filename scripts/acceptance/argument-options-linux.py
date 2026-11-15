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


with tempfile.TemporaryDirectory(prefix='xcast-argument-options-') as directory:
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
        snippet_template = 'text={argument name="text"}; choice={argument name="tone" options="happy, sad, professional"}'
        quick_template = 'https://example.test/?q={argument name="choice" options="plain, 雪 &%{uuid}"}&again={argument name="choice" options="plain, 雪 &%{uuid}"}'
        fixtures = [
            ('snippet', 'Fixture Snippet', 'snippet', snippet_template),
            ('quick', 'Fixture Quick', 'quicklink', quick_template),
            ('fallback', 'Fixture Fallback', 'snippet', 'fallback={argument name="choice" options="one, two" default="outside"}'),
            ('cancel', 'Fixture Cancel', 'quicklink', 'https://example.test/{argument name="choice" options="one, two"}'),
            ('invalid', 'Fixture Invalid', 'quicklink', 'https://example.test/{argument name="choice" options="one,,two"}'),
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
            run('xdotool', 'type', '--clearmodifiers', 'hellox')
            key('BackSpace')
            key('Tab')
            key('Return')
            assert clipboard() == sentinel and usage() == [], 'choice required'
            screenshot('choice-required.png')
            key('Down')
            key('Delete')
            screenshot('after-delete.png')
            key('Return')
            assert clipboard() == sentinel and usage() == [], 'Delete clears required selection'
            key('Down')
            key('Down')
            run('xdotool', 'type', '--clearmodifiers', 'arbitrary')
            key('Return')
            wait_for(lambda: clipboard() != sentinel, 'snippet copy')
            assert clipboard() == 'text=hello; choice=sad', repr(clipboard())
            assert ('snippet', 1) in usage(), usage()
            print('PASS: mixed-field Tab, required selection, keyboard selection and read-only choice; exact snippet copy', flush=True)

            set_clipboard(sentinel)
            search('Fixture Fallback')
            key('Return')
            key('Down')
            key('BackSpace')
            key('Return')
            wait_for(lambda: clipboard() != sentinel, 'default fallback copy')
            assert clipboard() == 'fallback=outside', repr(clipboard())
            print('PASS: Backspace clears selection and restores outside-list default', flush=True)
            baseline = usage()
            search('Fixture Quick')
            key('Return')
            screenshot('quick-options.png')
            # Click the second visible option; coordinates refer to this fixed Xvfb layout.
            run('xdotool', 'mousemove', '--window', window, '140', '243', 'click', '1')
            time.sleep(.3)
            key('Return')
            wait_for(lambda: len(opened()) == 1, 'failed opener')
            expected = ('https://example.test/?q=' + quote('雪 &%{uuid}', safe='') + '&again=' + quote('雪 &%{uuid}', safe='')).encode()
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
            print('PASS: mouse choice, encoded repeated Unicode/reserved value, failure retention and retry, one usage, unchanged templates', flush=True)
            subprocess.run([binary], env=env, check=True, timeout=10)
            time.sleep(1)
            run('xdotool', 'windowfocus', '--sync', window)
            baseline = usage()
            search('Fixture Cancel')
            key('Return')
            key('Down')
            key('Escape')
            assert len(opened()) == 2 and usage() == baseline
            search('Fixture Invalid')
            key('Return')
            assert len(opened()) == 2 and usage() == baseline
            screenshot('invalid-options.png')
            print('PASS: cancel and malformed options do not open or record usage', flush=True)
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
