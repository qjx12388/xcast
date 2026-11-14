#!/usr/bin/env python3
"""Opt-in macOS acceptance for the offline emoji picker and native paste.

Requires a logged-in desktop and Accessibility permission. The system clipboard
is temporarily changed. Its full multi-item representation is preserved and is
restored only when the last observed test payload still owns the pasteboard.
NSPasteboard has no atomic compare-and-write; an identical concurrent write is
indistinguishable from the test's own write.
"""
import hashlib, importlib.util, json, os, pathlib, shutil, subprocess, tempfile, time

root = pathlib.Path(__file__).resolve().parents[2]
binary = pathlib.Path(os.environ.get('XCAST_ACCEPTANCE_BINARY', root/'target/release/xcast-desktop'))
out = pathlib.Path(tempfile.mkdtemp(prefix='xce-', dir='/tmp'))
print('evidence:', out, flush=True)
spec = importlib.util.spec_from_file_location('clipboard_formats', root/'scripts/acceptance/clipboard-formats.py')
f = importlib.util.module_from_spec(spec); spec.loader.exec_module(f)
ax = out/'ax'
contents = out/'XCast Emoji Acceptance.app/Contents'
(contents/'MacOS').mkdir(parents=True)
(contents/'Info.plist').write_text('''<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>dev.xcast.emoji-acceptance</string><key>CFBundleName</key><string>XCast Emoji Acceptance</string><key>CFBundleExecutable</key><string>fixture</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>''')
fixture_bin = contents/'MacOS/fixture'
subprocess.run(['swiftc', str(root/'scripts/acceptance/native-ax.swift'), '-o', str(ax)], check=True)
subprocess.run(['swiftc', str(root/'scripts/acceptance/text-expansion-fixture.swift'), '-o', str(fixture_bin)], check=True)
subprocess.run([str(ax), '--check-input'], check=True)
f.check_unlocked_session()
data = out/'data'; data.mkdir()
# Use the standard launcher shortcut to capture the disposable app as target.
(data/'launcher-settings.json').write_text('{"hotkey":"alt+space"}')
env = {**os.environ, 'XCAST_DATA_DIR':str(data), 'XCAST_AI_AVAILABLE':'0', 'XCAST_LANGUAGE':'en'}
gui = fixture = None
backup = f.board({'op':'read'}); backup_dir = f.durable_backup(backup)
owned = backup['count']; owned_items = backup['items']; wrote = False; complete = False

def tree():
    result = subprocess.run([str(ax), str(gui.pid)], capture_output=True, text=True)
    return json.loads(result.stdout) if result.returncode == 0 else []
def wait(predicate, label):
    deadline = time.monotonic()+20
    while time.monotonic()<deadline:
        if predicate(): return
        time.sleep(.15)
    raise AssertionError(label + ' ' + json.dumps(tree(), ensure_ascii=False))
def act(op, label, *args):
    subprocess.run([str(ax), str(gui.pid), op, label, *args], check=True, stdout=subprocess.DEVNULL)
def key(code, modifiers=''):
    subprocess.run(['osascript','-e',f'tell application "System Events" to tell first application process whose unix id is {gui.pid} to key code {code} {modifiers}'],check=True)
def has(text): return any(text in str(row) for row in tree())
def check_owned():
    current = f.board({'op':'read'})
    if current['count'] != owned or current['items'] != owned_items:
        raise RuntimeError('Clipboard changed outside acceptance; current clipboard retained')
def adopt(value):
    global owned, owned_items
    expected = [[['public.utf8-plain-text', f.encoded(value)]]]
    first = f.board({'op':'read'}); second = f.board({'op':'read'})
    if first != second or first['count'] != owned+1 or first['items'] != expected:
        raise RuntimeError('Clipboard write was not uniquely attributable to acceptance; current clipboard retained')
    owned, owned_items = first['count'], first['items']
def wait_write(value):
    expected = [[['public.utf8-plain-text', f.encoded(value)]]]
    def ready():
        try:
            current = f.board({'op':'read'})
            return current['count'] == owned+1 and current['items'] == expected
        except subprocess.CalledProcessError:
            # The writer can change the board between the read's two count checks.
            return False
    wait(ready, 'expected clipboard write')
    adopt(value)
def search(query, name):
    act('set','input',query)
    wait(lambda:has(name), 'search result '+name)
    rows=tree()
    assert any(str(row.get('id','')).startswith('entry:emoji:') and row.get('selected') and name.lower() in str(row).lower() for row in rows), 'expected first result '+name

def picker():
    act('set','input','Search Emoji & Symbols')
    wait(lambda:any(row.get('id')=='entry:xcast:emoji-symbols' for row in tree()),'discover command')
    act('focus','input'); key(36)
    wait(lambda:any(str(row.get('id','')).startswith('entry:emoji:') for row in tree()),'picker results')
def restart_picker():
    global gui
    gui.terminate(); gui.wait(timeout=8)
    with (out/'gui.log').open('a') as log:
        gui=subprocess.Popen([str(binary)],env=env,stdout=log,stderr=subprocess.STDOUT)
    wait(lambda:any(row.get('id')=='input' for row in tree()),'restarted launcher')
    picker()
def choose(index):
    for _ in range(index): key(125)
    key(36)
def open_setting(label, index):
    key(40,'using command down')
    wait(lambda:has(label),'setting '+label)
    choose(index)
def first_result():
    return next((row.get('id') for row in tree() if str(row.get('id','')).startswith('entry:emoji:')), None)
def copy(query, name, value):
    global wrote
    search(query,name); check_owned(); wrote=True; key(36,'using command down')
    wait_write(value)

try:
    with (out/'gui.log').open('w') as log:
        gui=subprocess.Popen([str(binary)],env=env,stdout=log,stderr=subprocess.STDOUT)
    wait(lambda:any(row.get('id')=='input' for row in tree()),'launcher input')
    act('set','input','Search Emoji & Symbols')
    wait(lambda:any(row.get('id')=='entry:xcast:emoji-symbols' for row in tree()),'discover command')
    key(36)
    wait(lambda:any(str(row.get('id','')).startswith('entry:emoji:') for row in tree()),'browse results')
    key(40,'using command down')
    wait(lambda:has('Copy to Clipboard') and has('Paste into Previous Application'),'action panel')
    key(53)
    copy('woman technologist','woman technologist','👩‍💻')
    copy('united states flag','flag: United States','🇺🇸')
    copy('thumbs up: medium skin tone','thumbs up: medium skin tone','👍🏽')
    copy('Ⓐ','circled latin capital letter a','Ⓐ')
    # Pin an item beyond the initial browse limit and prove persistence and removal.
    search('∑','n-ary summation'); key(47,'using command down')
    act('set','input','')
    wait(lambda:first_result()=='entry:emoji:∑','pinned item leads browse')
    restart_picker()
    wait(lambda:first_result()=='entry:emoji:∑','pin survives restart')
    search('∑','n-ary summation'); open_setting('Unpin',3)
    act('set','input','')
    wait(lambda:first_result() != 'entry:emoji:∑','unpin updates browse')
    restart_picker()
    wait(lambda:first_result() != 'entry:emoji:∑','unpin survives restart')
    # Set medium as the default, then use a light variant once without changing it.
    search('👍','thumbs up')
    open_setting('Default Skin Tone',6)
    wait(lambda:has('Medium-Light') and has('Medium-Dark'),'default tone choices')
    choose(3)
    search('thumbs up','thumbs up: medium skin tone')
    restart_picker()
    search('thumbs up','thumbs up: medium skin tone')
    check_owned(); key(8,'using {command down, option down}')
    wait(lambda:has('thumbs up: light skin tone'),'copy tone choices')
    wrote=True; choose(1)
    wait_write('👍🏻')
    search('thumbs up','thumbs up: medium skin tone')
    # Change the primary action to copy, exercise Enter, and restore paste.
    open_setting('Primary Action',7)
    wait(lambda:has('Paste') and has('Copy to Clipboard'),'primary action choices')
    choose(1)
    search('thumbs up','thumbs up: medium skin tone'); check_owned(); wrote=True; key(36)
    wait_write('👍🏽')
    open_setting('Primary Action',7)
    wait(lambda:has('Paste') and has('Copy to Clipboard'),'primary action choices for reset')
    choose(0)
    open_setting('Default Skin Tone',6)
    wait(lambda:has('Medium-Light') and has('Medium-Dark'),'default tone choices for reset')
    choose(0)
    # Return to the launcher and ensure the original command query survives.
    key(53)
    wait(lambda:any(row.get('id')=='input' and 'Search Emoji & Symbols' in str(row.get('value','')) for row in tree()),'launcher query preserved')
    # Start a fresh launcher while the disposable editor is frontmost.
    gui.terminate(); gui.wait(timeout=8)
    result_path=out/'paste.json'
    fixture=subprocess.Popen([str(fixture_bin),'editor',str(result_path)],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    wait(result_path.exists,'editor started')
    subprocess.run(['osascript','-e',f'tell application "System Events"\nset p to first application process whose unix id is {fixture.pid}\nset frontmost of p to true\ndelay 0.3\nperform action "AXRaise" of window 1 of p\nend tell'],check=True)
    subprocess.run([str(fixture_bin),'click-window',str(fixture.pid),'330','130'],check=True)
    focused=subprocess.check_output(['osascript','-e',f'tell application "System Events"\nset p to first application process whose unix id is {fixture.pid}\nset element to value of attribute "AXFocusedUIElement" of p\nreturn role of element\nend tell'],text=True).strip()
    assert focused == 'AXTextArea', 'disposable editor is not focused'
    assert f.front_pid() == fixture.pid, f'disposable editor is not frontmost: observed {f.front_pid()}, expected {fixture.pid}, launcher {gui.pid}'
    with (out/'gui.log').open('a') as log:
        gui=subprocess.Popen([str(binary)],env=env,stdout=log,stderr=subprocess.STDOUT)
    wait(lambda:f.front_pid()==gui.pid and any(row.get('id')=='input' for row in tree()),'launcher activation')
    act('set','input','Search Emoji & Symbols')
    wait(lambda:any(row.get('id')=='entry:xcast:emoji-symbols' for row in tree()),'discover command after activation')
    act('focus','input'); key(36); wait(lambda:any(str(row.get('id','')).startswith('entry:emoji:') for row in tree()),'picker after activation')
    search('woman technologist','woman technologist'); check_owned(); wrote=True
    key(36)
    wait(lambda:result_path.read_text()=='👩‍💻','paste inserted in editor')
    adopt('👩‍💻')
    # Restart with the owned editor frontmost, then use the keep-open action.
    wait(lambda:f.front_pid()==fixture.pid,'editor frontmost after paste')
    gui.terminate(); gui.wait(timeout=8)
    wait(lambda:f.front_pid()==fixture.pid,'editor frontmost for keep-open')
    with (out/'gui.log').open('a') as log:
        gui=subprocess.Popen([str(binary)],env=env,stdout=log,stderr=subprocess.STDOUT)
    wait(lambda:f.front_pid()==gui.pid and any(row.get('id')=='input' for row in tree()),'launcher for keep-open')
    act('set','input','Search Emoji & Symbols')
    wait(lambda:any(row.get('id')=='entry:xcast:emoji-symbols' for row in tree()),'command for keep-open')
    act('focus','input'); key(36)
    wait(lambda:any(str(row.get('id','')).startswith('entry:emoji:') for row in tree()),'picker for keep-open')
    search('woman technologist','woman technologist'); check_owned()
    key(36,'using {command down, shift down}')
    wait(lambda:result_path.read_text()=='👩‍💻👩‍💻','keep-open paste inserted')
    adopt('👩‍💻')
    wait(lambda:f.front_pid()==gui.pid and any(str(row.get('id','')).startswith('entry:emoji:') for row in tree()),'picker remains open')
    # Capture the owned editor, then remove it before requesting paste.
    gui.terminate(); gui.wait(timeout=8)
    subprocess.run(['osascript','-e',f'tell application "System Events"\nset frontmost of first application process whose unix id is {fixture.pid} to true\nend tell'],check=True)
    wait(lambda:f.front_pid()==fixture.pid,'editor frontmost for stale target')
    with (out/'gui.log').open('a') as log:
        gui=subprocess.Popen([str(binary)],env=env,stdout=log,stderr=subprocess.STDOUT)
    wait(lambda:f.front_pid()==gui.pid and any(row.get('id')=='input' for row in tree()),'launcher reactivated for stale target')
    act('set','input','Search Emoji & Symbols')
    wait(lambda:any(row.get('id')=='entry:xcast:emoji-symbols' for row in tree()),'command for stale target')
    act('focus','input'); key(36)
    wait(lambda:any(str(row.get('id','')).startswith('entry:emoji:') for row in tree()),'picker for stale target')
    search('woman technologist','woman technologist')
    fixture.terminate(); fixture.wait(timeout=8)
    check_owned(); key(36)
    wait(lambda:has('Paste failed'), 'visible unavailable target error')
    adopt('👩‍💻')
    result={'passed':True,'sha256':hashlib.sha256(binary.read_bytes()).hexdigest(), 'command_discovery':True,'browse':True,'multiword_search':True,'action_panel':True,'copy_zwj_flag_skin_tone_uppercase_symbol':True,'paste_to_disposable_target':True,'paste_keep_open':True,'unavailable_target_error':True,'query_preserved':True,'pin_and_unpin_persist':True,'default_tone_persists':True,'per_use_tone_preserves_default':True,'primary_action_preference':True}
    (out/'result.json').write_text(json.dumps(result,indent=2)+'\n'); print(json.dumps(result),flush=True); complete=True
finally:
    for process in (gui,fixture):
        if process and process.poll() is None:
            process.terminate()
            try: process.wait(timeout=8)
            except subprocess.TimeoutExpired: process.kill(); process.wait()
    if wrote:
        try:
            check_owned()
            restored=f.board({'op':'write','expected':owned,'items':backup['items']})
            check=f.board({'op':'read'})
            if check['count'] != restored['count'] or check['items'] != backup['items']:
                raise RuntimeError('Restored clipboard does not match original')
            print('Original clipboard restored and verified',flush=True)
        except Exception:
            print('Current clipboard retained where possible; private backup:',backup_dir,flush=True)
            raise
    shutil.rmtree(backup_dir)
