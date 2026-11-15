#!/usr/bin/env python3
"""Exercise custom date formats using a private X11 display and clipboard."""

import os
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


with tempfile.TemporaryDirectory(prefix='xcast-date-formats-') as directory:
    root = Path(directory)
    data = root / 'data'
    data.mkdir()
    env = dict(os.environ, XCAST_DATA_DIR=str(data), XCAST_LANGUAGE='en',
               XCAST_HOTKEY='ctrl+alt+k', XDG_DATA_HOME=str(root / 'xdg'), TZ=os.environ.get('ACCEPTANCE_TZ', 'UTC'), LC_ALL='C.UTF-8', LANG='C.UTF-8')
    assert env['TZ'] in ('UTC', 'UTC0'), 'UTC clock oracle requires UTC or UTC0'
    print('environment: TZ=' + env['TZ'] + ', LC_ALL=' + env['LC_ALL'], flush=True)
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
        child = '{date format="yyyy-MM-dd" offset="+1d"}'
        template = 'input={argument name="value" default="{date format=yyyy}"}; child={snippet name="Format Child" | uppercase}'
        fixtures = [
            ('plain', 'Fixture Plain', 'snippet', '{date} {time} {date offset=+1d}'),
            ('child', 'Format Child', 'snippet', child),
            ('root', 'Fixture Root', 'snippet', template),
            ('date', 'Fixture Date', 'snippet', "date={date format=\"yyyy-MM-dd'T'HH:mm:ss\"}; quote={date format=\"'it''s' yyyy\"}"),
            ('offset', 'Fixture Offset', 'snippet', '{date offset=+1d format="yyyy-MM-dd"}; {date format="yyyy-MM-dd" offset=+1d | uppercase}'),
            ('inert', 'Fixture Inert', 'snippet', "{date format=\"'{clipboard} {argument}' yyyy\"}"),
            ('escaped', 'Fixture Escaped', 'snippet', r'''{date format="'say \"hi\"' yyyy"}'''),
            ('unknown', 'Fixture Unknown', 'snippet', 'literal={date format="yyyy" locale="en-US"}'),
            ('cancel', 'Fixture Cancel', 'snippet', '{argument name="value"} {date format="yyyy"}'),
            ('duplicate', 'Fixture Duplicate', 'snippet', '{date format="yyyy" format="MM"}'),
            ('unclosed', 'Fixture Unclosed', 'snippet', '{date format="yyyy}'),
            ('pattern', 'Fixture Pattern', 'snippet', '{date format="yyyy-j"}'),
            ('quarter', 'Fixture Quarter', 'snippet', '{date format="QQQ"}'),
            ('nested', 'Fixture Nested', 'snippet', '{date locale="{clipboard}"}'),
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

            sentinel = 'private synthetic clipboard'
            if env['TZ'] == 'UTC0':
                set_clipboard(sentinel)
                search('Fixture Plain')
                before = datetime.now(timezone.utc)
                key('Return')
                wait_for(lambda: clipboard() != sentinel, 'plain UTC0 copy')
                after = datetime.now(timezone.utc)
                expected = {t.strftime('%Y-%m-%d %H:%M:%S ') + (t + timedelta(days=1)).strftime('%Y-%m-%d') for t in candidates(before, after)}
                assert clipboard() in expected, (clipboard(), expected)
                baseline = usage()
                set_clipboard(sentinel)
                search('Fixture Date')
                key('Return')
                assert clipboard() == sentinel and usage() == baseline
                screenshot('unsupported-posix-format.png')
                print('PASS: POSIX UTC0 supports plain date/time and offsets; custom format fails without copying', flush=True)
            else:
                set_clipboard(sentinel)
                search('Fixture Root')
                key('Return')
                screenshot('argument-form.png')
                before = datetime.now(timezone.utc)
                key('Return')
                wait_for(lambda: clipboard() != sentinel, 'reference format copy')
                after = datetime.now(timezone.utc)
                expected = {'input={date format=yyyy}; child=' + (t + timedelta(days=1)).strftime('%Y-%m-%d') for t in candidates(before, after)}
                assert clipboard() in expected, (clipboard(), expected)
                assert usage() == [('root', 1)], usage()
                with sqlite3.connect(db) as connection:
                    assert connection.execute('SELECT target FROM entries WHERE id=?', ('root',)).fetchone()[0] == template
                print('PASS: formatted reference and modifier; argument default literal and saved template unchanged', flush=True)

                set_clipboard(sentinel)
                search('Fixture Date')
                before = datetime.now(timezone.utc)
                key('Return')
                wait_for(lambda: clipboard() != sentinel, 'formatted date copy')
                after = datetime.now(timezone.utc)
                expected = {'date=' + t.strftime('%Y-%m-%dT%H:%M:%S') + "; quote=it's " + t.strftime('%Y') for t in candidates(before, after)}
                assert clipboard() in expected, (clipboard(), expected)
                print('PASS: numeric Unicode fields and quoted literals including doubled apostrophe', flush=True)

                set_clipboard(sentinel)
                search('Fixture Offset')
                before = datetime.now(timezone.utc)
                key('Return')
                wait_for(lambda: clipboard() != sentinel, 'format offset copy')
                after = datetime.now(timezone.utc)
                expected = {(t + timedelta(days=1)).strftime('%Y-%m-%d') + '; ' + (t + timedelta(days=1)).strftime('%Y-%m-%d') for t in candidates(before, after)}
                assert clipboard() in expected, (clipboard(), expected)
                print('PASS: format and offset in both orders and modifier', flush=True)

                set_clipboard(sentinel)
                search('Fixture Inert')
                before = datetime.now(timezone.utc)
                key('Return')
                wait_for(lambda: clipboard() != sentinel, 'inert quoted braces copy')
                after = datetime.now(timezone.utc)
                expected = {'{clipboard} {argument} ' + t.strftime('%Y') for t in candidates(before, after)}
                assert clipboard() in expected, (clipboard(), expected)
                print('PASS: quoted format braces remain inert', flush=True)

                set_clipboard(sentinel)
                search('Fixture Escaped')
                before = datetime.now(timezone.utc)
                key('Return')
                wait_for(lambda: clipboard() != sentinel, 'escaped quote copy')
                after = datetime.now(timezone.utc)
                expected = {'say "hi" ' + t.strftime('%Y') for t in candidates(before, after)}
                assert clipboard() in expected, (clipboard(), expected)
                print('PASS: escaped double quotes in format attribute', flush=True)

                set_clipboard(sentinel)
                search('Fixture Unknown')
                key('Return')
                wait_for(lambda: clipboard() != sentinel, 'unknown attribute copy')
                assert clipboard() == 'literal={date format="yyyy" locale="en-US"}', repr(clipboard())
                print('PASS: unknown locale attribute remains literal', flush=True)

                baseline = usage()
                set_clipboard(sentinel)
                search('Fixture Cancel')
                key('Return')
                key('Escape')
                assert clipboard() == sentinel and usage() == baseline, 'cancel'
                for title in ('Fixture Duplicate', 'Fixture Unclosed', 'Fixture Pattern', 'Fixture Quarter', 'Fixture Nested'):
                    search(title)
                    key('Return')
                    assert clipboard() == sentinel and usage() == baseline, title
                    screenshot(title.lower().replace(' ', '-') + '.png')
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
