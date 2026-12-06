#!/usr/bin/env python3
"""Real Finder/Dock acceptance, isolated data, no synthetic keyboard events.

Only the temporary Finder folder/windows and fixture processes are modified.
The original app is gracefully stopped and its running/visibility state restored.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import signal
import subprocess
import tempfile
import time
import uuid

ROOT = Path(__file__).resolve().parents[2]


def run(*args):
    return subprocess.check_output([str(a) for a in args], text=True).strip()


def wait(check, label, seconds=20):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        value = check()
        if value:
            return value
        time.sleep(.15)
    raise AssertionError(label)


def osa(body):
    return run('osascript', '-e', body)


def alive(pid):
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False


def processes(binary):
    rows = run('/bin/ps', '-axww', '-o', 'pid=,command=').splitlines()
    return [int(row.strip().split(None, 1)[0]) for row in rows
            if row.strip().split(None, 1)[-1] == str(binary)]


def descendants(pid):
    children = subprocess.run(['pgrep', '-P', str(pid)], text=True, capture_output=True)
    result = [int(p) for p in children.stdout.split()]
    return result + [child for p in result for child in descendants(p)]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--app', type=Path, default=ROOT / 'target/release/bundle/XCast.app')
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    output = args.output.resolve(); output.mkdir(parents=True, exist_ok=True)
    (output / 'result.json').unlink(missing_ok=True)
    (output / 'failure.txt').unlink(missing_ok=True)
    (output / 'failure-state.json').unlink(missing_ok=True)
    original_app = args.app.resolve()
    original_binary = original_app / 'Contents/MacOS/xcast-desktop'
    original_pids = processes(original_binary)
    assert len(original_pids) <= 1, 'multiple original processes; refusing to change their state'
    frontmost_str = run(
        'osascript', '-l', 'JavaScript', '-e',
        'ObjC.import("AppKit"); const app = $.NSWorkspace.sharedWorkspace.frontmostApplication; app ? String(app.processIdentifier) : ""',
    )
    frontmost = int(frontmost_str) if frontmost_str.isdigit() else 0
    pins = hashlib.sha256(run('defaults', 'read', 'com.apple.dock', 'persistent-apps').encode()).hexdigest()
    checks = []
    with tempfile.TemporaryDirectory(prefix='xcast-system-') as directory:
        temp = Path(directory).resolve()
        helper, ax, capture = (temp / name for name in ('system', 'ax', 'capture'))
        for source, binary in [('system-window.swift', helper), ('native-ax.swift', ax),
                               ('text-expansion-fixture.swift', capture)]:
            subprocess.run(['swiftc', str(ROOT / 'scripts/acceptance' / source), '-o', str(binary)], check=True)
        run(ax, '--check')
        def native(pid, *arguments): return run(helper, pid, *arguments)
        def state(pid):
            result = subprocess.run([str(helper), str(pid), 'state'], text=True, capture_output=True)
            if result.returncode == 2 and result.stderr.strip() == 'PID unavailable':
                return {'windows': []}
            assert result.returncode == 0, result.stderr
            return json.loads(result.stdout)
        original_state = state(original_pids[0]) if original_pids else None
        finder_folder = temp / 'XCast Icons'; finder_folder.mkdir()
        app = finder_folder / 'XCast.app'
        subprocess.run(['ditto', str(original_app), str(app)], check=True)
        binary = app / 'Contents/MacOS/xcast-desktop'
        subprocess.run(['codesign', '--verify', '--deep', '--strict', str(app)], check=True)
        data = temp / 'data'; data.mkdir()
        (data / 'language.json').write_text('"en"')
        (data / 'launcher-settings.json').write_text(json.dumps({'hotkey': 'ctrl+alt+meta+F16'}))
        (data / 'window-settings.json').write_text(json.dumps({'showInDock': True}))
        env = {'XCAST_DATA_DIR': str(data), 'XCAST_AI_AVAILABLE': '0',
               'XCAST_SAAS_KEYCHAIN_SERVICE': 'dev.xcast.acceptance.' + uuid.uuid4().hex}
        pid = finder_window = None
        info_open = False
        finder_options_opened = False
        backdrop = None
        finder_pid = int(osa('tell application "System Events" to get unix id of first application process whose bundle identifier is "com.apple.finder"'))
        file_ref = f'((POSIX file {json.dumps(str(app))}) as alias)'
        def start():
            nonlocal pid
            cmd = ['/usr/bin/open', '-a', str(app), '--stderr', str(temp / 'app.log')]
            for key, value in env.items(): cmd += ['--env', key + '=' + value]
            subprocess.run(cmd, check=True)
            pid = wait(lambda: next(iter(processes(binary)), None), 'cold bundle launch')
            wait(lambda: len(state(pid)['windows']) == 1, 'main window')
            wait(lambda: find('input'), 'search input')
            assert state(pid)['bundle'] == str(app)
            return pid
        def tree(): return json.loads(run(ax, pid))
        def find(identifier): return next((r for r in tree() if r.get('id') == identifier), {})
        def press(identifier): run(ax, pid, 'press', identifier)
        def field(identifier, value):
            run(ax, pid, 'set', identifier, value)
            wait(lambda: find(identifier).get('value') == value, identifier)
        def menu(label): native(pid, 'menu', label)
        def shown():
            s = state(pid)
            return s['active'] and not s['hidden'] and len(s['windows']) == 1 and not s['windows'][0]['minimized']
        def restored(identifier, value):
            wait(shown, 'window not restored')
            wait(lambda: find(identifier).get('value') == value and find(identifier).get('focused'), 'draft or focus lost')
            assert processes(binary) == [pid], 'reopen duplicated the process'
        def reopen(kind):
            if kind == 'dock': native(pid, 'dock')
            else: osa(f'tell application "Finder" to open {file_ref}')
        def quit_app(kind):
            nonlocal pid
            owned = descendants(pid)
            old_pid = pid
            if kind == 'dock': native(pid, 'dock-quit')
            else: menu('Quit XCast')
            wait(lambda: not alive(old_pid), kind + ' Quit did not terminate')
            wait(lambda: all(not alive(p) for p in owned), 'owned helper survived Quit')
            pid = None
            checks.append({'quit': kind, 'ownedHelpersStopped': len(owned)})
        def screenshot(name):
            subprocess.run([str(capture), 'capture-owned', str(pid), str(backdrop.pid), str(output / (name + '.png'))], check=True)
        def finder_icon_size(size):
            # Finder can report a scripted size without applying it; use its actual UI.
            panel_candidates = [
                '(first window whose name is "XCast Icons" and subrole is "AXSystemFloatingWindow")',
                'window "XCast Icons"',
            ]

            def resolve_slider():
                for panel in panel_candidates:
                    for slider in (
                        f'slider "Icon size:" of group 1 of {panel}',
                        f'slider 1 of group 1 of {panel}',
                        f'first slider of {panel}',
                    ):
                        probe = subprocess.run(
                            ['osascript', '-e', f'tell application "System Events" to tell process "Finder" to get {{minimum value, maximum value}} of {slider}'],
                            capture_output=True, text=True,
                        )
                        if probe.returncode == 0 and ',' in probe.stdout:
                            bounds = [int(float(v)) for v in probe.stdout.strip().split(',')]
                            return panel, slider, bounds
                return None

            panel, slider, (low, high) = wait(resolve_slider, 'Finder View Options icon size slider')

            def read_icon_size(value):
                for query in (
                    f'get value of static text 2 of group 1 of {panel}',
                    f'get value of every static text of group 1 of {panel}',
                    f'get value of every static text of {panel}',
                ):
                    probe = subprocess.run(
                        ['osascript', '-e', f'''tell application "System Events" to tell process "Finder"
set value of {slider} to {value}
delay 0.1
{query}
end tell'''],
                        capture_output=True, text=True,
                    )
                    if probe.returncode != 0:
                        continue
                    output_text = probe.stdout.strip()
                    pair = re.search(r'(\d+)\s*[×x]\s*\d+', output_text)
                    if pair:
                        return int(pair.group(1))
                    if query.startswith('get value of static text 2 '):
                        single = re.search(r'\d+', output_text)
                        if single:
                            return int(single.group())
                raise AssertionError(f'Finder icon size label unavailable in {panel}')

            actual = None
            while low <= high:
                middle = (low + high) // 2
                actual = read_icon_size(middle)
                if actual == size:
                    return
                if actual < size: low = middle + 1
                else: high = middle - 1
            raise AssertionError(f'Finder visible icon size: expected {size}, got {actual}')
        try:
            if original_pids:
                native(original_pids[0], 'terminate')
                wait(lambda: not alive(original_pids[0]), 'original did not quit')
            backdrop = subprocess.Popen([str(capture), 'backdrop'], stdout=subprocess.PIPE, text=True)
            assert backdrop.stdout.readline().startswith('READY backdrop ')
            start()
            menus = {row['title']: row for row in state(pid)['menus'] if row['title']}
            for title, key in [('Close Window', 'w'), ('Minimize', 'm'), ('Hide XCast', 'h'), ('Quit XCast', 'q')]:
                assert title in menus and menus[title]['enabled'], title + ' menu missing/disabled'
                assert menus[title]['key'].lower() == key, title + ' shortcut missing'
            checks.append({'nativeMenus': menus})
            field('input', 'xcast-system-draft')
            menu('Minimize')
            wait(lambda: state(pid)['windows'][0]['minimized'], 'Minimize before Show Main Window')
            menu('Show Main Window'); restored('input', 'xcast-system-draft')
            checks.append({'showMainWindowMenu': True})
            for round_number in range(10):
                for action, opening in [('Close Window', 'dock'), ('Minimize', 'finder'), ('Hide XCast', 'finder')]:
                    menu(action)
                    wait(lambda: state(pid)['windows'][0]['minimized'] if action == 'Minimize' else state(pid)['hidden'], action)
                    reopen(opening); restored('input', 'xcast-system-draft')
                checks.append({'round': round_number + 1, 'searchDraftAndFocus': True})
                print('PASS search lifecycle round', round_number + 1, flush=True)
            native(pid, 'capture-dock', output / 'dock-running-icon.png')
            screenshot('search-restored')
            # Preserve a real editable settings form and focused field, without saving it.
            press('settings')
            cloud_setting = wait(lambda: next((r for r in tree() if r.get('label') == 'Cloud Services'), None), 'cloud settings item')
            press(cloud_setting['id']); wait(lambda: find('field:0'), 'cloud settings form')
            field('field:0', 'http://127.0.0.1:9876')
            run(ax, pid, 'focus', 'field:0')
            for round_number in range(10):
                for action, opening in [('Close Window', 'finder'), ('Minimize', 'dock'), ('Hide XCast', 'dock')]:
                    menu(action)
                    wait(lambda: state(pid)['windows'][0]['minimized'] if action == 'Minimize' else state(pid)['hidden'], action)
                    reopen(opening); restored('field:0', 'http://127.0.0.1:9876')
                checks.append({'formRound': round_number + 1, 'formDraftAndFocus': True})
                print('PASS form lifecycle round', round_number + 1, flush=True)
            assert not (data / 'cloud.json').exists(), 'unsaved form was persisted'
            screenshot('form-restored')
            # Saving language refreshes native menus in the same process.
            press('back'); wait(lambda: find('item:0'), 'settings after form')
            catalog = json.loads((ROOT / 'crates/xcast-desktop/locales/messages.json').read_text())
            for lang, option in [('zh-CN', 2), ('zh-TW', 3), ('ja', 4), ('en', 1)]:
                press('item:0'); wait(lambda: find('field:2'), 'general form')
                press('field:2'); wait(lambda: find('option:4'), 'language options')
                language_title = find('option:' + str(option))['label']
                press('option:' + str(option))
                wait(lambda: find('field:2').get('value') == language_title and not find('option:0'), 'language selection')
                press('submit')
                quit_title = 'Quit XCast' if lang == 'en' else catalog['Quit XCast'][['zh-CN', 'zh-TW', 'ja'].index(lang)]
                wait(lambda: quit_title in [x['title'] for x in state(pid)['menus']], 'translated native menus')
                checks.append({'menuLocale': lang, 'quitTitle': quit_title})
            # Dedicated Finder window contains only our test bundle; never capture the user's windows.
            finder_window = int(osa(f'''tell application "Finder"
set w to make new Finder window to (POSIX file {json.dumps(str(finder_folder))})
set bounds of w to {{400, 260, 1050, 760}}
set toolbar visible of w to false
set sidebar width of w to 0
set statusbar visible of w to false
set current view of w to icon view
activate
return id of w
end tell'''))
            finder_options_opened = osa('''tell application "System Events" to tell process "Finder"
if exists menu item "Show View Options" of menu "View" of menu bar 1 then
click menu item "Show View Options" of menu "View" of menu bar 1
return true
end if
return false
end tell''') == 'true'
            wait(lambda: osa('''tell application "System Events" to tell process "Finder"
if exists (first window whose name is "XCast Icons" and subrole is "AXSystemFloatingWindow") then return "true"
if (name of front window is "XCast Icons") then
try
if (count of sliders of group 1 of front window) > 0 then return "true"
end try
try
if (count of sliders of front window) > 0 then return "true"
end try
end if
return "false"
end tell''') == 'true', 'owned Finder view options')
            for icon_size in (32, 128, 256):
                finder_icon_size(icon_size)
                time.sleep(.6)
                native(finder_pid, 'capture-window', finder_window, output / f'finder-icon-{icon_size}.png')
                checks.append({'finderVisibleIconSize': icon_size})
            if finder_options_opened:
                osa('tell application "System Events" to tell process "Finder" to click menu item "Hide View Options" of menu "View" of menu bar 1')
                finder_options_opened = False
            osa(f'tell application "Finder" to set current view of window id {finder_window} to list view')
            time.sleep(.6)
            native(finder_pid, 'capture-window', finder_window, output / 'finder-list.png')
            info_title = osa(f'''tell application "Finder"
open information window of {file_ref}
return name of information window of {file_ref}
end tell''')
            info_open = True
            time.sleep(.8)
            native(finder_pid, 'capture-title', info_title, output / 'finder-get-info.png')
            checks.append({'finderViews': ['icons32', 'icons128', 'icons256', 'list', 'getInfo']})
            # Finder opening while already running must retain the same process/window.
            for _ in range(10):
                reopen('finder'); wait(shown, 'Finder reopen'); assert processes(binary) == [pid]
            checks.append({'finderRepeatedLaunches': 10, 'singleWindowAndProcess': True})
            quit_app('menu')
            start(); quit_app('dock')
            (output / 'result.json').write_text(json.dumps({'checks': checks, 'syntheticKeyboardEvents': 0}, ensure_ascii=False, indent=2) + '\n')
        except BaseException as error:
            (output / 'failure.txt').write_text(type(error).__name__ + ': ' + str(error) + '\n')
            if pid and alive(pid):
                (output / 'failure-state.json').write_text(json.dumps(state(pid), ensure_ascii=False, indent=2) + '\n')
            raise
        finally:
            if pid and alive(pid):
                os.kill(pid, signal.SIGTERM); wait(lambda: not alive(pid), 'test app cleanup')
            if info_open:
                osa(f'tell application "Finder" to close information window of {file_ref}')
            if finder_options_opened:
                osa('tell application "System Events" to tell process "Finder" to click menu item "Hide View Options" of menu "View" of menu bar 1')
            if finder_window:
                osa(f'tell application "Finder" to close window id {finder_window}')
            if backdrop:
                backdrop.terminate(); backdrop.wait(timeout=10)
            # Restore LaunchServices to the real bundle, without touching Dock pin settings.
            run('/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister', '-f', original_app)
            if original_state:
                run('/usr/bin/open', '-g', '-a', original_app)
                restored_pid = wait(lambda: next(iter(processes(original_binary)), None), 'original restart')
                wait(lambda: len(state(restored_pid)['windows']) == 1, 'original window')
                if original_state['hidden']: native(restored_pid, 'menu', 'Hide XCast')
                elif original_state['windows'][0]['minimized']: native(restored_pid, 'menu', 'Minimize')
                if original_state['active']: native(restored_pid, 'activate')
            if frontmost and alive(frontmost): native(frontmost, 'activate')
            assert pins == hashlib.sha256(run('defaults', 'read', 'com.apple.dock', 'persistent-apps').encode()).hexdigest(), 'Dock pins changed'
    print('PASS Finder/Dock/system lifecycle acceptance', flush=True)


if __name__ == '__main__':
    main()
