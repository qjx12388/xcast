import json, subprocess, time
from pathlib import Path
root=Path(__file__).resolve().parent
helper=Path('/tmp/xcast-menu-bar-window-m6tjvfjm/window-helper')
ocr=helper.with_name('ocr-helper')
def osa(body):
    return subprocess.check_output(['osascript','-e','tell application "System Events"\nset targetProcess to application process "Raycast"\n'+body+'\nend tell'], text=True).strip()
find='''repeat with barRef in menu bars of targetProcess
repeat with itemRef in menu bar items of barRef
if help of itemRef is "Menu tooltip loading" or help of itemRef is "Menu tooltip ready" then
'''
end='''end if
end repeat
end repeat
error "owned synthetic menu not found"'''
def press(title, option=False):
    osa('key code 53\n'+('key down option\n' if option else '')+find+'''perform action "AXPress" of itemRef
delay 0.5
click menu item "'''+title+'''" of menu 1 of itemRef
'''+('key up option\n' if option else '')+'return\n'+end)
    time.sleep(.5)
backdrop=None
try:
    backdrop=subprocess.Popen([str(helper),'backdrop'],stdout=subprocess.PIPE,text=True)
    assert backdrop.stdout.readline().startswith('READY backdrop ')
    pid=osa('return unix id of targetProcess')
    results={}
    for label,nested in [('combination-menu',False),('combination-submenu',True)]:
        rect=osa('key code 53\n'+find+'''perform action "AXPress" of itemRef
delay 0.4
set menuRef to menu 1 of itemRef
'''+('''perform action "AXPress" of menu item "Nested Menu" of menuRef
delay 0.4
set menuRef to menu 1 of menu item "Nested Menu" of menuRef
''' if nested else '')+'''set p to position of menuRef
set s to size of menuRef
return (item 1 of p as text) & "," & (item 2 of p as text) & "," & (item 1 of s as text) & "," & (item 2 of s as text)
'''+end)
        values=[int(v) for v in rect.split(',')]
        assert len(values)==4 and all(v>0 for v in values[2:]),rect
        subprocess.run([str(helper), 'move-point', str(values[0]+values[2]/2), str(values[1]+17)], check=True)
        time.sleep(.2)
        image=root/(label+'.png')
        subprocess.run([str(helper),'capture-owned',pid,str(backdrop.pid),str(image),rect],check=True)
        text=subprocess.check_output([str(ocr),'--read',str(image)],text=True)
        expected=['Nested Action','Nested Disabled'] if nested else ['Status 0','Combination Section','Section Action','Disabled Action','Nested Menu']
        assert all(v.lower() in text.lower() for v in expected),text
        (root/(label+'.ocr.txt')).write_text(text)
        results[label]={'rect':values,'image':image.name,'ocr':text}
    (root/'capture-result.json').write_text(json.dumps(results,indent=2))
finally:
    osa('key code 53\nkey up option\nkey up command\nkey up shift\nkey up control')
    if backdrop:
        backdrop.terminate(); backdrop.wait(timeout=5)
