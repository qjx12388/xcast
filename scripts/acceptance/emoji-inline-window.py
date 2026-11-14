#!/usr/bin/env python3
"""Opt-in macOS inline emoji acceptance against an isolated XCast profile.

Requires an unlocked GUI session and Accessibility access. This test does not
intentionally write the clipboard. It terminates only processes it starts.
"""
import hashlib, json, os, pathlib, subprocess, tempfile, time

root = pathlib.Path(__file__).resolve().parents[2]
binary = pathlib.Path(os.environ.get('XCAST_ACCEPTANCE_BINARY', root/'target/release/xcast-desktop'))
out = pathlib.Path(tempfile.mkdtemp(prefix='xci-', dir='/tmp'))
print('evidence:', out, flush=True)
ax = out/'ax'
subprocess.run(['swiftc', str(root/'scripts/acceptance/native-ax.swift'), '-o', str(ax)], check=True)
mouse = out/'mouse'
subprocess.run(['swiftc', str(root/'scripts/acceptance/text-expansion-fixture.swift'), '-o', str(mouse)], check=True)
subprocess.run([str(ax), '--check-input'], check=True)
data = out/'data'; data.mkdir()
env = {**os.environ, 'XCAST_DATA_DIR':str(data), 'XCAST_AI_AVAILABLE':'0', 'XCAST_LANGUAGE':'en'}
extension = out/'extension'; (extension/'dist').mkdir(parents=True)
(extension/'package.json').write_text(json.dumps({'name':'inline-acceptance','type':'module','commands':[{'name':'inline','title':'Inline Acceptance','mode':'view'}]}))
(extension/'dist/inline.js').write_text('''
import React from "react";
import { Action, ActionPanel, Form, LocalStorage } from "@raycast/api";
export default function Command() {
  return React.createElement(Form, {actions: React.createElement(ActionPanel, null,
    React.createElement(Action.SubmitForm, {title: "Submit", onSubmit: async () => LocalStorage.setItem("submitted", "yes")}))},
    React.createElement(Form.TextField, {id:"text",title:"Text"}),
    React.createElement(Form.TextField, {id:"second",title:"Second Text"}),
    React.createElement(Form.PasswordField, {id:"password",title:"Password"}),
    React.createElement(Form.DatePicker, {id:"date",title:"Date"}));
}
''')
gui = None

def tree():
    p = subprocess.run([str(ax), str(gui.pid)], capture_output=True, text=True)
    return json.loads(p.stdout) if p.returncode == 0 else []
def wait(test, label):
    deadline = time.monotonic()+20
    while time.monotonic()<deadline:
        if test(): return
        time.sleep(.15)
    if label == 'identical token in second field shows suggestions': screenshot('field-switch-failure.png')
    raise AssertionError(label + ' ' + json.dumps(tree(), ensure_ascii=False))
def act(op, label, *args):
    subprocess.run([str(ax),str(gui.pid),op,label,*args],check=True,stdout=subprocess.DEVNULL)
def key(code, modifiers=''):
    subprocess.run(['osascript','-e',f'tell application "System Events" to tell first application process whose unix id is {gui.pid} to key code {code} {modifiers}'],check=True)
def type_text(text):
    # Inputs in this harness are ASCII; JSON quoting gives AppleScript safe literals.
    subprocess.run(['osascript','-e',f'tell application "System Events" to tell first application process whose unix id is {gui.pid} to keystroke {json.dumps(text)}'],check=True)
def row(id): return next((r for r in tree() if r.get('id')==id),None)
def value(id='input'): return (row(id) or {}).get('value')
def items(): return [r for r in tree() if str(r.get('id','')).startswith('inline-emoji:')]
def begin(text, cursor, query, id='input'):
    act('set',id,text); wait(lambda:value(id)==text,'set input')
    act('focus',id); act('selection',id,str(cursor),'0')
    wait(lambda:(row(id) or {}).get('selection')==[cursor,0],'cursor position')
    type_text(query); wait(lambda:bool(items()),'inline suggestions')
def screenshot(name):
    front = subprocess.check_output(['osascript','-e','tell application "System Events" to unix id of first application process whose frontmost is true'],text=True).strip()
    assert front == str(gui.pid), 'XCast must be frontmost for screenshot'
    window=next(r for r in tree() if r.get('role')=='AXWindow')
    x,y,w,h=(round(n) for n in window['frame'])
    subprocess.run(['screencapture','-x','-R',f'{x},{y},{w},{h}',str(out/name)],check=True)

try:
    with (out/'gui.log').open('w') as log:
        gui=subprocess.Popen([str(binary)],env=env,stdout=log,stderr=subprocess.STDOUT)
    wait(lambda:row('input') is not None,'launcher')
    begin('left  suffix 🐈',5,':rocket')
    screenshot('root-inline.png')
    key(36)
    wait(lambda:value()=='left 🚀 suffix 🐈' and not items(),'accept preserves unicode suffix')
    key(6,'using command down')
    wait(lambda:value()=='left :rocket suffix 🐈','one-step undo')
    key(6,'using {command down, shift down}')
    wait(lambda:value()=='left 🚀 suffix 🐈','redo')
    begin('',0,':rocket')
    key(53); wait(lambda:not items() and value()==':rocket','escape dismisses without closing')
    begin('',0,':rocket')
    act('press','inline-emoji:0')
    wait(lambda:value()=='🚀' and not items(),'accessibility acceptance')
    begin('',0,':smile')
    wait(lambda:len(items()) >= 2,'multiple suggestions')
    key(125)
    wait(lambda:(row('inline-emoji:1') or {}).get('selected') is True,'arrow selects second suggestion')
    chosen = row('inline-emoji:1')['value']
    key(36); wait(lambda:value()==chosen and not items(),'keyboard accepts selected suggestion')
    begin('',0,':rocket')
    popup = row('inline-emoji:0'); window = next(r for r in tree() if r.get('role')=='AXWindow')
    x,y,w,h = popup['frame']; wx,wy,_,_ = window['frame']
    subprocess.run([str(mouse),'click-window',str(gui.pid),str(x+w/2-wx),str(y+h/2-wy)],check=True)
    wait(lambda:value()=='🚀' and not items(),'mouse acceptance')
    # Enter must accept the suggestion, not create a note or advance the editor.
    act('set','input',''); act('focus','input')
    key(45,'using command down'); wait(lambda:row('note:title') is not None,'new note')
    begin('',0,':rocket','note:title'); key(36)
    wait(lambda:value('note:title')=='🚀','note title accepts without save')
    key(48); wait(lambda:row('note:body') is not None,'note body')
    begin('',0,':rocket','note:body'); key(48)
    wait(lambda:value('note:body')=='🚀','note body accepts tab')
    key(53); wait(lambda:row('input') is not None,'cancel note')
    for shortcut,label in [(1,'snippet'),(37,'quicklink')]:
        key(shortcut,'using command down')
        wait(lambda:row('input') is not None and label.lower() in str(row('input')).lower(),label+' title')
        begin('',0,':rocket'); key(36)
        wait(lambda:value()=='🚀' and label.lower() in str(row('input')).lower(),label+' title accepts without advancing')
        if label == 'snippet':
            key(36); wait(lambda:'snippet · text' in str(row('input')).lower(),'snippet body')
            begin('',0,':rocket'); key(36)
            wait(lambda:value()=='🚀' and 'snippet · text' in str(row('input')).lower(),'snippet body accepts without saving')
        key(53); wait(lambda:row('input') is not None and label.lower() not in str(row('input')).lower(),'cancel '+label)
    # Local AI form: do not submit or contact a provider.
    act('set','input','AI Commands')
    wait(lambda:row('entry:xcast:ai-commands') is not None,'AI command')
    act('focus','input'); key(36)
    wait(lambda:row('field:1') is not None,'AI form')
    begin('',0,':rocket','field:1'); key(36)
    wait(lambda:value('field:1')=='🚀' and row('field:2') is not None,'AI prompt accepts without send')
    key(53); wait(lambda:row('input') is not None,'return from AI')
    # A disposable extension verifies an eligible text field and masked/date exclusions.
    gui.terminate(); gui.wait(timeout=8)
    subprocess.run([str(binary),'extension-add',str(extension)],env=env,check=True,stdout=subprocess.DEVNULL)
    with (out/'gui.log').open('a') as log:
        gui=subprocess.Popen([str(binary)],env={**env,'XCAST_DEV_LAUNCH':'Inline Acceptance'},stdout=log,stderr=subprocess.STDOUT)
    wait(lambda:row('input') is not None,'extension launcher')
    act('set','input','Inline Acceptance')
    wait(lambda:any(r.get('label') == 'Inline Acceptance' for r in tree()),'extension command')
    command = next(r for r in tree() if r.get('label') == 'Inline Acceptance')
    act('press',command['id'])
    wait(lambda:row('field:0') is not None,'extension form')
    begin('',0,':rocket','field:0'); key(36)
    wait(lambda:value('field:0')=='🚀' and row('field:1') is not None,'extension accepts without submit')
    begin('',0,':rocket','field:0')
    begin('',0,':rocket','field:1')
    act('focus','field:0'); wait(lambda:(row('field:0') or {}).get('focused') and bool(items()),'first seeded field suggestions')
    key(53)
    wait(lambda:not items() and value('field:0')==':rocket','dismiss first field')
    act('focus','field:1')
    wait(lambda:(row('field:1') or {}).get('focused') and bool(items()),'identical token in second field shows suggestions')
    key(36); wait(lambda:value('field:1')=='🚀' and not items(),'second field accepts without submit')
    act('focus','field:2'); type_text(':rocket'); time.sleep(.5)
    assert not items(), 'masked password must not show completion'
    act('focus','field:3'); type_text(':rocket'); time.sleep(.5)
    assert not items(), 'date must not show completion'
    storage=data/'extensions'/hashlib.sha256(str(extension).encode()).hexdigest()/'storage.json'
    assert not storage.exists() or 'submitted' not in storage.read_text(), 'completion submitted form'
    result={'passed':True,'sha256':hashlib.sha256(binary.read_bytes()).hexdigest(),
            'unicode_suffix_keyboard_accept':True,'undo_redo':True,'escape':True,'ax_accept':True,'keyboard_navigation':True,'mouse_accept':True,'notes_title_body':True,'snippet_quicklink_titles':True,'snippet_body':True,'ai_prompt_no_send':True,'extension_text_no_submit':True,'identical_token_field_switch_after_dismissal':True,'password_date_excluded':True}
    (out/'result.json').write_text(json.dumps(result,indent=2)+'\n')
    print(json.dumps(result),flush=True)
finally:
    if gui and gui.poll() is None:
        gui.terminate()
        try: gui.wait(timeout=8)
        except subprocess.TimeoutExpired: gui.kill(); gui.wait()
