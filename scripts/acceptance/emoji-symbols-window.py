#!/usr/bin/env python3
"""Opt-in macOS acceptance for the offline emoji picker and native paste.

Requires a logged-in desktop and Accessibility permission. The system clipboard
is temporarily changed. Its full multi-item representation is preserved and is
restored only when the last observed test payload still owns the pasteboard.
NSPasteboard has no atomic compare-and-write; an identical concurrent write is
indistinguishable from the test's own write.
"""
import hashlib, importlib.util, json, os, pathlib, shutil, sqlite3, subprocess, tempfile, time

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
def results():
    return [row for row in tree() if str(row.get('id','')).startswith('entry:emoji:')]
def selected_id():
    return next((row['id'] for row in results() if row.get('selected')), None)
def selected(expected, label):
    wait(lambda:selected_id()==expected, label)
def control_value(id):
    return next((row.get('value') for row in tree() if row.get('id')==id), None)
def keyword_editor(expected='', panel=False):
    if panel:
        key(40,'using command down')
        wait(lambda:has('Edit Custom Keywords'), 'keyword action visible')
        choose(4)  # The summation symbol has no tone actions.
    else:
        key(14,'using command down')
    wait(lambda:any(row.get('id')=='field:0' for row in tree()), 'keyword form')
    wait(lambda:control_value('field:0')==expected, 'keyword value')
    assert any(row.get('id')=='field:0' and row.get('focused') for row in tree()), 'keyword field focused'
def save_keywords(value):
    act('set','field:0',value)
    key(36)
    wait(lambda:any(row.get('id')=='input' for row in tree()), 'return from keyword form')

def usage():
    with sqlite3.connect(data/'xcast.sqlite') as db:
        return dict(db.execute("SELECT id, launches FROM launcher_usage WHERE id LIKE 'emoji:%'"))
def unicode_copy(query, name, character, encoded, panel=False):
    global wrote
    search(query, name)
    assert selected_id() == 'entry:emoji:' + character, 'expected Unicode source'
    before = usage(); check_owned(); wrote = True
    if panel:
        key(40, 'using command down')
        wait(lambda:has('Copy Unicode'), 'Copy Unicode action')
        for _ in range(9): key(125)  # No skin-tone actions for the chosen symbol.
        window_screenshot('unicode-action.png')
        key(36)
    else:
        key(8, 'using {command down, option down, shift down}')
    wait_write(encoded)
    expected = dict(before)
    source = 'emoji:' + character
    expected[source] = expected.get(source, 0) + 1
    wait(lambda: usage() == expected, 'Unicode action records original character exactly once')

def window_screenshot(name):
    assert f.front_pid() == gui.pid, 'XCast must be frontmost for screenshot'
    window = next(row for row in tree() if row.get('role')=='AXWindow')
    x,y,w,h = (round(n) for n in window['frame'])
    assert w > 0 and h > 0, 'window rectangle'
    subprocess.run(['screencapture','-x','-R',f'{x},{y},{w},{h}',str(out/name)],check=True)
def grid_geometry(columns):
    wait(lambda:len(results()) > columns and results()[0]['frame'][2] > 0, 'visible grid geometry')
    rows = results()
    assert control_value('emoji-columns') == str(columns), 'accessible column value'
    assert len(rows) > columns, 'grid needs at least two rows'
    first = rows[:columns+1]
    frames = [row['frame'] for row in first]
    assert all(frame[2] > 0 and frame[3] > 0 for frame in frames), 'grid cells must have size: ' + repr(frames)
    assert all(abs(frame[1]-frames[0][1]) < 1 for frame in frames[:columns]), 'first grid row'
    assert all(frames[i][0] < frames[i+1][0] for i in range(columns-1)), 'grid columns ordered'
    assert frames[columns][1] > frames[0][1] and abs(frames[columns][0]-frames[0][0]) < 1, 'next grid row'
    return frames
def grid_screenshot(columns):
    assert f.front_pid() == gui.pid, 'XCast must be frontmost for screenshot'
    window = next(row for row in tree() if row.get('role')=='AXWindow')
    x,y,w,h = (round(n) for n in window['frame'])
    assert w > 0 and h > 0, 'window rectangle'
    subprocess.run(['screencapture','-x','-R',f'{x},{y},{w},{h}',str(out/f'grid-{columns}.png')],check=True)
def copy(query, name, value):
    global wrote
    search(query,name); check_owned(); wrote=True; key(36,'using command down')
    wait_write(value)

def added_symbol(query, name, value, codepoint):
    before = usage()
    copy(query, name, value)
    assert selected_id() == 'entry:emoji:' + value, 'expected copied source'
    expected = dict(before); source = 'emoji:' + value
    expected[source] = expected.get(source, 0) + 1
    wait(lambda:usage() == expected, 'copy records original symbol exactly once')
    unicode_copy(query, name, value, codepoint)

try:
    with (out/'gui.log').open('w') as log:
        gui=subprocess.Popen([str(binary)],env=env,stdout=log,stderr=subprocess.STDOUT)
    wait(lambda:any(row.get('id')=='input' for row in tree()),'launcher input')
    act('set','input','Search Emoji & Symbols')
    wait(lambda:any(row.get('id')=='entry:xcast:emoji-symbols' for row in tree()),'discover command')
    key(36)
    wait(lambda:any(str(row.get('id','')).startswith('entry:emoji:') for row in tree()),'browse results')
    for query, name, value, codepoint in [
        ('greek small letter alpha', 'greek small letter alpha', 'α', 'U+3B1'),
        ('greek capital letter alpha', 'greek capital letter alpha', 'Α', 'U+391'),
        ('greek capital letter omega', 'greek capital letter omega', 'Ω', 'U+3A9'),
        ('greek small letter pi', 'greek small letter pi', 'π', 'U+3C0'),
        ('exclamation mark', 'exclamation mark', '!', 'U+21'),
        ('question mark', 'question mark', '?', 'U+3F'),
        ('semicolon', 'semicolon', ';', 'U+3B'),
        ('full stop', 'period', '.', 'U+2E'),
        ('comma', 'comma', ',', 'U+2C'),
        ('greek capital letter alpha with tonos', 'greek capital letter alpha with tonos', 'Ά', 'U+386'),
        ('greek small letter final sigma', 'greek small letter final sigma', 'ς', 'U+3C2'),
        ('quotation mark', 'quotation mark', '"', 'U+22'),
        ('inverted question mark', 'inverted question mark', '¿', 'U+BF'),
        ('solidus', 'slash', '/', 'U+2F'),
        ('commercial at', 'at-sign', '@', 'U+40'),
        ('reverse solidus', 'backslash', '\\', 'U+5C'),
    ]:
        added_symbol(query, name, value, codepoint)
    search('period', 'period')
    assert selected_id() == 'entry:emoji:.', 'period alias selects full stop'
    # Generated Unicode names fall back to English in locales without CLDR names.
    env['XCAST_LANGUAGE'] = 'ja'; restart_picker()
    search('greek small letter alpha', 'greek small letter alpha')
    assert selected_id() == 'entry:emoji:α', 'Japanese fallback preserves symbol identity'
    env['XCAST_LANGUAGE'] = 'en'; restart_picker()
    # Grid geometry, keyboard resizing and clamping; capture only our window.
    grid_geometry(8); grid_screenshot(8)
    key(27,'using command down'); key(27,'using command down')
    wait(lambda: len(results()) > 6 and results()[6]['frame'][1] > results()[0]['frame'][1], 'six columns')
    grid_geometry(6); grid_screenshot(6)
    key(27,'using command down'); grid_geometry(6)  # lower clamp
    for _ in range(4): key(24,'using {command down, shift down}')
    wait(lambda: len(results()) > 10 and results()[10]['frame'][1] > results()[0]['frame'][1], 'ten columns')
    grid_geometry(10); grid_screenshot(10)
    key(24,'using {command down, shift down}'); grid_geometry(10)  # upper clamp
    restart_picker(); grid_geometry(10)  # persisted across process restart
    key(29,'using command down')
    wait(lambda:len(results()) > 8 and results()[8]['frame'][1] > results()[0]['frame'][1], 'reset to eight columns')
    grid_geometry(8)
    # Navigate rows and stop at boundaries, including a partially filled final row.
    search('technologist','technologist')
    cells=results(); assert len(cells)>8 and len(cells)%8, 'need incomplete final row'
    ids=[row['id'] for row in cells]
    key(123); selected(ids[0], 'left edge')
    for _ in range(7): key(124)
    selected(ids[7], 'right across first row')
    key(126); selected(ids[7], 'up stops in top row')
    key(124); selected(ids[7], 'right edge')
    key(125); selected(ids[15], 'down one row')
    key(125); selected(ids[-1], 'down clamps to final cell')
    key(125); selected(ids[-1], 'bottom edge')
    key(123); selected(ids[-2], 'left in incomplete row')
    key(126); selected(ids[-10], 'up one row')
    key(27,'using command down')
    wait(lambda:selected_id()==ids[-10], 'resize preserves selected cell')
    selected=next(row for row in results() if row.get('selected'))
    window=next(row for row in tree() if row.get('role')=='AXWindow')
    assert selected['frame'][2] > 0 and window['frame'][1] <= selected['frame'][1] < window['frame'][1]+window['frame'][3], 'selected cell remains visible after resize'
    key(29,'using command down')
    # Check the newly covered categories using their actual catalog ordering.
    with (root/'crates/xcast-core/data/emoji-symbols-17.0.tsv').open() as catalog:
        categories = list(dict.fromkeys(line.rstrip('\n').split('\t')[3] for line in catalog))
    for category, query, name, character in [
        ('Letters', 'greek capital letter alpha with tonos', 'greek capital letter alpha with tonos', 'Ά'),
        ('Punctuation', 'inverted question mark', 'inverted question mark', '¿'),
    ]:
        act('press','emoji-category'); wait(lambda:has(category) and has('All Categories'), 'category options '+category)
        choose(categories.index(category) + 1)
        wait(lambda:control_value('emoji-category') == category, 'accessible category value '+category)
        search(query, name)
        assert selected_id() == 'entry:emoji:' + character, 'category selects expected symbol'
        assert all(row.get('value') == category for row in results()), 'category constrains symbols'
        act('press','emoji-category'); wait(lambda:has('All Categories'), 'category reset options'); choose(0)
        wait(lambda:control_value('emoji-category') == 'All Categories', 'accessible category reset value')
    # The category menu works together with search and returns to all categories.
    act('set','input',''); wait(lambda:len(results())>10,'browse before category')
    act('press','emoji-category'); wait(lambda:has('Flags') and has('All Categories'),'category options')
    choose(9)  # Flags: All Categories followed by eight catalog groups.
    wait(lambda:control_value('emoji-category')=='Flags','accessible category value')
    search('united states','flag: United States')
    assert all(row.get('value')=='Flags' for row in results()), 'category constrains search'
    act('set','input','n-ary summation')
    wait(lambda:not results(),'nonmatching category filters result')
    assert any(row.get('id')=='emoji-category' and row['frame'][2]>0 for row in tree()), 'category control remains visible when empty'
    act('press','emoji-category'); wait(lambda:has('All Categories'),'category reset options'); choose(0)
    wait(lambda:control_value('emoji-category')=='All Categories','accessible category reset value')
    search('n-ary summation','n-ary summation')
    act('set','input',''); wait(lambda:len(results())>10,'browse after category')
    key(40,'using command down')
    wait(lambda:has('Copy to Clipboard') and has('Paste into Previous Application'),'action panel')
    key(53)
    copy('woman technologist','woman technologist','👩‍💻')
    copy('united states flag','flag: United States','🇺🇸')
    copy('thumbs up: medium skin tone','thumbs up: medium skin tone','👍🏽')
    copy('Ⓐ','circled latin capital letter a','Ⓐ')
    # Match observed Raycast scalar formatting and record usage against the source.
    unicode_copy('copyright sign', 'copyright sign', '©', 'U+A9', panel=True)
    unicode_copy('∑', 'n-ary summation', '∑', 'U+2211')
    unicode_copy('rocket', 'rocket', '🚀', 'U+1F680')
    unicode_copy('red heart', 'red heart', '❤️', 'U+2764 U+FE0F')
    unicode_copy('woman technologist', 'woman technologist', '👩‍💻', 'U+1F469 U+200D U+1F4BB')
    unicode_copy('thumbs up: medium skin tone', 'thumbs up: medium skin tone', '👍🏽', 'U+1F44D U+1F3FD')
    # Custom keywords apply to the selected Unicode sequence and survive restart.
    search('n-ary summation','n-ary summation')
    original=selected_id(); keyword_editor()
    act('set','field:0','customquasar first')
    act('selection','field:0','6','0')
    key(123)
    wait(lambda:any(row.get('id')=='field:0' and row.get('selection')==[5,0] for row in tree()), 'left arrow edits keyword cursor')
    key(124)
    wait(lambda:any(row.get('id')=='field:0' and row.get('selection')==[6,0] for row in tree()), 'right arrow edits keyword cursor')
    window_screenshot('keyword-editor.png')
    key(36)
    wait(lambda:selected_id()==original, 'save restores selection')
    assert control_value('input')=='n-ary summation', 'save restores query'
    search('summation customquasar','n-ary summation')
    restart_picker(); search('customquasar','n-ary summation')
    act('press','emoji-category'); wait(lambda:has('Flags'),'keyword category options'); choose(9)
    wait(lambda:control_value('emoji-category')=='Flags' and not results(),'category filters custom keyword')
    act('press','emoji-category'); wait(lambda:has('All Categories'),'keyword category reset'); choose(0)
    search('customquasar','n-ary summation')
    keyword_editor('customquasar first', panel=True); save_keywords('customquasar revised')
    search('summation revised','n-ary summation')
    keyword_editor('customquasar revised'); act('set','field:0','discardedkeyword'); key(53)
    wait(lambda:selected_id()==original, 'cancel restores selection')
    search('revised','n-ary summation')
    act('set','input','discardedkeyword'); wait(lambda:not results(),'cancel discards edit')
    search('customquasar','n-ary summation')
    keyword_editor('customquasar revised'); save_keywords('')
    act('set','input','customquasar'); wait(lambda:not results(),'clearing removes keyword')
    restart_picker(); act('set','input','customquasar'); wait(lambda:not results(),'removal persists')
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
    open_setting('Default Skin Tone',7)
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
    open_setting('Primary Action',8)
    wait(lambda:has('Paste') and has('Copy to Clipboard'),'primary action choices')
    choose(1)
    search('thumbs up','thumbs up: medium skin tone'); check_owned(); wrote=True; key(36)
    wait_write('👍🏽')
    open_setting('Primary Action',8)
    wait(lambda:has('Paste') and has('Copy to Clipboard'),'primary action choices for reset')
    choose(0)
    open_setting('Default Skin Tone',7)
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
    result={'added_symbols_copy_unicode_usage_and_localized_fallback':True,'letters_and_punctuation_categories':True,'passed':True,'sha256':hashlib.sha256(binary.read_bytes()).hexdigest(), 'command_discovery':True,'browse':True,'multiword_search':True,'action_panel':True,'copy_unicode_menu_shortcut':True,'copy_unicode_scalar_symbol_astral_vs16_zwj_tone':True,'copy_unicode_records_original_usage':True,'copy_zwj_flag_skin_tone_uppercase_symbol':True,'paste_to_disposable_target':True,'paste_keep_open':True,'unavailable_target_error':True,'query_preserved':True,'pin_and_unpin_persist':True,'default_tone_persists':True,'per_use_tone_preserves_default':True,'primary_action_preference':True,'grid_geometry_6_8_10':True,'grid_resize_clamp_reset_persistence':True,'grid_navigation_incomplete_row':True,'category_filter':True,'custom_keywords_add_edit_cancel_clear_restart':True,'custom_keywords_mixed_search':True,'custom_keywords_category_filter':True,'keyword_form_cursor_navigation':True,'keyword_action_panel':True}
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
