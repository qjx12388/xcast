#!/usr/bin/env python3
"""Exercise date offsets using a private X11 display and clipboard."""

import os
import calendar
from datetime import datetime, timedelta, timezone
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


with tempfile.TemporaryDirectory(prefix='xcast-date-offsets-') as directory:
    root = Path(directory)
    data = root / 'data'
    data.mkdir()
    env = dict(os.environ, XCAST_DATA_DIR=str(data), XCAST_LANGUAGE='en',
               XCAST_HOTKEY='ctrl+alt+k', XDG_DATA_HOME=str(root / 'xdg'), TZ='UTC')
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
        child = '{date offset="+1M -1y"}'
        template = 'input={argument name="value" default="{date offset=+1d}"}; child={snippet name="Offset Child" | uppercase}'
        noarg = 'date={date offset="+1M -1y"}; time={time offset="+2h -15m"}; tomorrow={date offset=+1d | uppercase}'
        fixtures = [
            ('child', 'Offset Child', 'snippet', child),
            ('root', 'Fixture Root', 'snippet', template),
            ('noarg', 'Fixture Dates', 'snippet', noarg),
            ('unknown', 'Fixture Unknown', 'snippet', 'literal={date format="yyyy"}'),
            ('cancel', 'Fixture Cancel', 'snippet', '{argument name="value"} {date offset=+1d}'),
            ('malformed', 'Fixture Malformed', 'snippet', '{date offset="+1q"}'),
            ('duplicate', 'Fixture Duplicate', 'snippet', '{date offset=+1d offset=+2d}'),
            ('overflow', 'Fixture Overflow', 'snippet', '{date offset=+1000001d}'),
            ('clip', 'Fixture Clipboard', 'snippet', '{date offset=+1d} {clipboard}'),
            ('cross', 'Fixture Cross', 'snippet', '{date offset="+1d} {uuid}'),
            ('hidden', 'Fixture Hidden', 'snippet', '{date offset=+1d format="{clipboard}"}'),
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

            def candidates(before, after):
                current = before.replace(microsecond=0)
                end = after.replace(microsecond=0)
                while current <= end:
                    yield current
                    current += timedelta(seconds=1)

            def month(value, offset):
                index = value.year * 12 + value.month - 1 + offset
                year, zero_month = divmod(index, 12)
                month_number = zero_month + 1
                return value.replace(year=year, month=month_number,
                                     day=min(value.day, calendar.monthrange(year, month_number)[1]))

            def adjusted(value):
                return month(month(value, 1), -12).strftime('%Y-%m-%d')

            sentinel = 'private synthetic clipboard'
            set_clipboard(sentinel)
            search('Fixture Root')
            key('Return')
            screenshot('argument-form.png')
            before = datetime.now(timezone.utc)
            key('Return')
            wait_for(lambda: clipboard() != sentinel, 'reference offset copy')
            after = datetime.now(timezone.utc)
            expected = {'input={date offset=+1d}; child=' + adjusted(t) for t in candidates(before, after)}
            assert clipboard() in expected, (clipboard(), expected)
            assert usage() == [('root', 1)], usage()
            with sqlite3.connect(db) as connection:
                assert connection.execute('SELECT target FROM entries WHERE id=?', ('root',)).fetchone()[0] == template
            print('PASS: child offset and reference modifier with literal argument default; template unchanged', flush=True)
            set_clipboard(sentinel)
            search('Fixture Dates')
            before = datetime.now(timezone.utc)
            key('Return')
            wait_for(lambda: clipboard() != sentinel, 'date/time copy')
            after = datetime.now(timezone.utc)
            expected = {'date=' + adjusted(t) + '; time=' + (t + timedelta(hours=2, minutes=-15)).strftime('%H:%M:%S') + '; tomorrow=' + (t + timedelta(days=1)).strftime('%Y-%m-%d') for t in candidates(before, after)}
            assert clipboard() in expected, (clipboard(), expected)
            print('PASS: sequential month/year offsets, multi-term time and unquoted day offset against UTC clock', flush=True)
            set_clipboard(sentinel)
            search('Fixture Unknown')
            key('Return')
            wait_for(lambda: clipboard() != sentinel, 'unknown attribute copy')
            assert clipboard() == 'literal={date format="yyyy"}', repr(clipboard())
            print('PASS: unsupported date attribute remains literal', flush=True)
            baseline = usage()
            set_clipboard(sentinel)
            search('Fixture Cancel')
            key('Return')
            key('Escape')
            assert clipboard() == sentinel and usage() == baseline, 'cancel'
            for title in ('Fixture Malformed', 'Fixture Duplicate', 'Fixture Overflow', 'Fixture Cross', 'Fixture Hidden', 'Fixture Clipboard'):
                search(title)
                key('Return')
                assert clipboard() == sentinel and usage() == baseline, title
                if title == 'Fixture Clipboard':
                    screenshot('unsupported-clipboard.png')
                if title == 'Fixture Cross':
                    screenshot('malformed-quote.png')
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
