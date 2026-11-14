#!/usr/bin/env python3
"""Native deletion and shortcut lifetime check with disposable local data.

Uses Carbon to probe whether the shortcut can be registered; it does not
reassign the shortcut through XCast's preferences UI. Set
XCAST_ACCEPTANCE_BINARY to select the desktop executable.
"""
import os,subprocess,tempfile,time,json,sqlite3,pathlib,hashlib
root=pathlib.Path(__file__).resolve().parents[2]; out=pathlib.Path(tempfile.mkdtemp(prefix='xcast-delete-shortcut-')); app=pathlib.Path(os.environ.get('XCAST_ACCEPTANCE_BINARY',root/'target/release/xcast-desktop')); ax=out/'ax'; probe=out/'probe'
print('evidence:',out,flush=True)
subprocess.run(['swiftc',str(root/'scripts/acceptance/native-ax.swift'),'-o',str(ax)],check=True)
subprocess.run([str(ax),'--check'],check=True)
(out/'probe.swift').write_text('''import Carbon\nlet code: UInt32 = CommandLine.arguments[1] == "k" ? 40 : 38\nvar ref: EventHotKeyRef?\nlet id = EventHotKeyID(signature: 0x58434153, id: 1)\nlet status = RegisterEventHotKey(code, UInt32(cmdKey | shiftKey), id, GetApplicationEventTarget(), OptionBits(kEventHotKeyExclusive), &ref)\nprint(status)\nif status == noErr { UnregisterEventHotKey(ref!) }\n''')
subprocess.run(['swiftc',str(out/'probe.swift'),'-o',str(probe)],check=True)
data=out/'data';env={**os.environ,'XCAST_DATA_DIR':str(data),'XCAST_AI_AVAILABLE':'0','XCAST_LANGUAGE':'en'}
def cli(*args): return subprocess.check_output([str(app),*args],env=env,text=True)
cli('add-link','Shortcut Acceptance Link','https://example.com')
entry=next(x for x in json.loads(cli('list')) if x['title']=='Shortcut Acceptance Link'); db=sqlite3.connect(data/'xcast.sqlite')
db.execute('insert into launcher_preferences(id,alias,hotkey) values(?,?,?)',(entry['id'],'acceptance','Command+Shift+K'))
db.execute('insert into launcher_preferences(id,alias,hotkey) values(?,?,?)',('app:temporarily-unavailable','keep','Command+Shift+J')); db.commit()
(data/'launcher-settings.json').write_text('{"hotkey":"ctrl+alt+meta+F16"}')
def occupied(key):return subprocess.check_output([str(probe),key],text=True).strip()!='0'
def tree():
 r=subprocess.run([str(ax),str(gui.pid)],capture_output=True,text=True);return json.loads(r.stdout) if r.returncode==0 else []
def wait(f,label):
 end=time.monotonic()+20
 while time.monotonic()<end:
  if f(): return
  time.sleep(.15)
 raise AssertionError(label+' '+json.dumps(tree()))
def action(op,label,*args):subprocess.run([str(ax),str(gui.pid),op,label,*args],check=True,stdout=subprocess.DEVNULL)
def start():
 global gui
 with (out/'gui.log').open('a') as log: gui=subprocess.Popen([str(app)],env=env,stdout=log,stderr=subprocess.STDOUT)
 wait(lambda:any(r.get('id')=='input' for r in tree()),'launcher input')
 subprocess.run(['osascript','-e',f'tell application "System Events" to set frontmost of first application process whose unix id is {gui.pid} to true'],check=True)
def stop():
 gui.terminate()
 try:gui.wait(timeout=8)
 except subprocess.TimeoutExpired:gui.kill();gui.wait()
gui=None
try:
 assert not occupied('k') and not occupied('j'), 'fixture shortcuts are already in use'
 start();wait(lambda:occupied('k') and occupied('j'),'registered saved shortcuts')
 subprocess.run(['osascript','-e',f'tell application "System Events" to tell first application process whose unix id is {gui.pid} to key code 45 using command down'],check=True)
 wait(lambda:any('New Note' in str(r) for r in tree()),'new note editor')
 wait(lambda:any(r.get('id')=='note:title' for r in tree()),'note title input')
 action('set','note:title','Shortcut draft title')
 subprocess.run(['osascript','-e',f'tell application "System Events" to tell first application process whose unix id is {gui.pid} to key code 48'],check=True)
 wait(lambda:any('New Note · body' in str(r) for r in tree()),'note body editor')
 wait(lambda:any(r.get('id')=='note:body' for r in tree()),'note body input')
 action('set','note:body','Unsaved shortcut draft body')
 subprocess.run(['osascript','-e','tell application "System Events" to key code 40 using {command down, shift down}'],check=True)
 time.sleep(1)
 rows=tree()
 assert any('New Note · body' in str(r) for r in rows), 'command shortcut discarded note editor'
 assert any(r.get('id')=='note:body' and r.get('value')=='Unsaved shortcut draft body' for r in rows), 'command shortcut changed note body'
 subprocess.run(['osascript','-e',f'tell application "System Events" to tell first application process whose unix id is {gui.pid} to key code 48'],check=True)
 wait(lambda:any(r.get('id')=='note:title' and r.get('value')=='Shortcut draft title' for r in tree()),'note title preserved')
 subprocess.run(['osascript','-e',f'tell application "System Events" to tell first application process whose unix id is {gui.pid} to key code 53'],check=True)
 wait(lambda:not any('New Note' in str(r) for r in tree()),'dismiss note editor')
 action('set','input','Shortcut Acceptance Link');wait(lambda:any(r.get('title')=='Shortcut Acceptance Link' or r.get('label')=='Shortcut Acceptance Link' for r in tree()),'search result')
 subprocess.run(['osascript','-e',f'tell application "System Events" to tell first application process whose unix id is {gui.pid} to key code 2 using command down'],check=True)
 wait(lambda:any('Delete Shortcut Acceptance Link?' in str(r) for r in tree()),'delete confirmation')
 subprocess.run(['osascript','-e',f'tell application "System Events" to tell first application process whose unix id is {gui.pid} to key code 36'],check=True)
 wait(lambda:not occupied('k'),'shortcut released after delete')
 assert db.execute('select count(*) from entries where id=?',(entry['id'],)).fetchone()[0]==0
 assert db.execute('select count(*) from launcher_preferences where id=?',(entry['id'],)).fetchone()[0]==0
 assert occupied('j') and db.execute('select alias,hotkey from launcher_preferences where id=?',('app:temporarily-unavailable',)).fetchone()==('keep','Command+Shift+J')
 stop(); start();wait(lambda:occupied('j'),'missing application shortcut restored');assert not occupied('k')
 result={'passed':True,'executable_sha256':hashlib.sha256(app.read_bytes()).hexdigest(),'unsaved_note_preserved':True,'delete_releases_shortcut':True,'shortcut_free_after_restart':True,'missing_application_shortcut_retained':True}
 (out/'result.json').write_text(json.dumps(result,indent=2)+'\n');print(json.dumps(result),flush=True)
finally:
 if gui and gui.poll() is None:stop()
 db.close()
