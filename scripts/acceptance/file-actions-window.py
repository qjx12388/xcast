#!/usr/bin/env python3
"""Opt-in macOS File Search actions acceptance with isolated Spotlight fixtures.

Requires an unlocked desktop, Accessibility grants and Spotlight indexing of the
fixture directory. XCAST_FILE_FIXTURES must designate a disposable directory;
existing files are accepted only if their contents match the fixture sentinels.
Creates no product hooks. Evidence is retained in /tmp.
"""
import hashlib, json, os, pathlib, shutil, subprocess, tempfile, time
root = pathlib.Path(__file__).resolve().parents[2]
out = pathlib.Path(tempfile.mkdtemp(prefix='xcf-', dir='/tmp'))
print('evidence:', out, flush=True)
binary = pathlib.Path(os.environ.get('XCAST_ACCEPTANCE_BINARY', root/'target/release/xcast-desktop')).resolve()
ax=out/'ax'; window_helper=out/'window-helper'
subprocess.run(['swiftc',str(root/'scripts/acceptance/native-ax.swift'),'-o',str(ax)],check=True)
subprocess.run(['swiftc',str(root/'scripts/acceptance/text-expansion-fixture.swift'),'-o',str(window_helper)],check=True)
subprocess.run([str(ax),'--check-input'],check=True)
fixtures=pathlib.Path(os.environ['XCAST_FILE_FIXTURES']).resolve() if os.environ.get('XCAST_FILE_FIXTURES') else pathlib.Path(tempfile.mkdtemp(prefix='XCastFileAcceptance-',dir=pathlib.Path.home()/'Documents')).resolve()
a=fixtures/'XCastFileAcceptanceA.txt'; b=fixtures/'XCastFileAcceptanceB.txt'; unrelated_file=fixtures/'UnrelatedPreview.txt'

for file, content in ((a, 'XCAST FILE ACTION ACCEPTANCE A\n'), (b, 'XCAST FILE ACTION ACCEPTANCE B\n'), (unrelated_file, 'UNRELATED PREVIEW\n')):
 if file.exists():
  if not file.is_file() or file.is_symlink() or file.read_text()!=content: raise RuntimeError(f'Non-fixture file exists: {file}')
 else: file.write_text(content)
for file in (a,b,unrelated_file): subprocess.run(['/usr/bin/mdimport',str(file)],check=False)
env={**os.environ,'XCAST_DATA_DIR':str(out/'data'),'XCAST_FILE_SEARCH_ROOTS':str(fixtures),'XCAST_LANGUAGE':'en','XCAST_AI_AVAILABLE':'0'}
(out/'data').mkdir(); (out/'data/launcher-settings.json').write_text('{"hotkey":"ctrl+alt+meta+F16"}')
gui=None; unrelated=None; open_verified=False
log=(out/'launcher.log').open('w')
def wait(f,label,seconds=25):
 deadline=time.monotonic()+seconds
 while time.monotonic()<deadline:
  if f(): return
  time.sleep(.15)
 raise AssertionError(label+'; evidence '+str(out)+'; AX '+json.dumps(tree()))
def tree():
 if gui is None or gui.poll() is not None: return []
 r=subprocess.run([str(ax),str(gui.pid)],capture_output=True,text=True)
 return json.loads(r.stdout) if r.returncode==0 else []
def find(id): return next((r for r in tree() if r.get('id')==id),None)
def action(op,label,*args): subprocess.run([str(ax),str(gui.pid),op,label,*args],check=True,stdout=subprocess.DEVNULL)
def frontmost_pid():
 r=subprocess.run(['osascript','-l','JavaScript','-e','ObjC.import("AppKit"); const app = $.NSWorkspace.sharedWorkspace.frontmostApplication; app ? String(app.processIdentifier) : ""'],capture_output=True,text=True)
 return r.stdout.strip() if r.returncode==0 else ''
def foreground():
 subprocess.run([str(window_helper),'activate',str(gui.pid)],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
 wait(lambda:bool(window(gui.pid)),'launcher window',seconds=5)
 subprocess.run(['osascript','-e',f'tell application "System Events"\nset p to first application process whose unix id is {gui.pid}\nset frontmost of p to true\nperform action "AXRaise" of window 1 of p\nend tell'],check=True,stdout=subprocess.DEVNULL)
 wait(lambda:frontmost_pid()==str(gui.pid),'foreground launcher',seconds=5)
def key(code,mod=''):
 foreground(); subprocess.run(['osascript','-e',f'tell application "System Events" to tell first application process whose unix id is {gui.pid} to key code {code} {mod}'],check=True)
def ql_pids():
 r=subprocess.run(['pgrep','-x','qlmanage'],capture_output=True,text=True)
 return {int(x) for x in r.stdout.split() if x.isdigit()}
def window(pid):
 r=subprocess.run([str(window_helper),'window',str(pid)],capture_output=True,text=True)
 return r.stdout.strip() if r.returncode==0 else ''
def index_ready():
 r=subprocess.run(['/usr/bin/mdfind','-onlyin',str(fixtures),'-name','XCastFileAcceptance'],capture_output=True,text=True)
 return str(a) in r.stdout and str(b) in r.stdout
def enter_files(require_b=True):
 wait(lambda:find('input'),'launcher input'); action('set','input','Search Files')
 wait(lambda:find('entry:xcast:search-files'),'Search Files command'); action('press','entry:xcast:search-files')
 wait(lambda:find('back') and 'Search Files' in (find('heading') or {}).get('label',''),'File Search mode'); action('set','input','XCastFileAcceptance')
 def spotlight_ready():
  by_id={}
  for r in tree():
   rid=r.get('id')
   if rid and rid not in by_id: by_id[rid]=r
  status=(by_id.get('status') or {}).get('label','').lower()
  return (by_id.get('input') or {}).get('value')=='XCastFileAcceptance' and 'results' in status and 'recent files' not in status and ('entry:file:'+str(a)) in by_id and (not require_b or ('entry:file:'+str(b)) in by_id)
 wait(spotlight_ready,'Spotlight results')
def select(file):
 action('focus','entry:file:'+str(file)); wait(lambda:(find('entry:file:'+str(file)) or {}).get('selected'),'selected '+file.name)
def fixture_windows():
 # Return only processes with a window whose title names our disposable file.
 script = r'''tell application "System Events"
 set matches to {}
 repeat with p in (application processes whose background only is false)
  try
   repeat with w in (windows of p whose name contains "XCastFileAcceptanceA")
    set end of matches to (unix id of p) as text
   end repeat
  end try
 end repeat
 return matches as text
end tell'''
 result=subprocess.run(['osascript','-e',script],capture_output=True,text=True)
 return result.stdout.strip() if result.returncode==0 else ''
def panel():
 key(40,'using command down'); wait(lambda:any(r.get('title')=='Quick Look' or r.get('label')=='Quick Look' for r in tree()),'action panel')
def choose(name): action('press',name)
def preview(file,baseline):
 select(file);panel();choose('Quick Look'); wait(lambda:bool(ql_pids()-baseline),'preview '+file.name)
 return next(iter(ql_pids()-baseline))
try:
 wait(index_ready,'Spotlight fixture indexing',seconds=45)
 baseline=ql_pids()
 gui=subprocess.Popen([str(binary)],env=env,stdout=log,stderr=log)
 enter_files();select(a);panel()
 (out/'panel.json').write_text(json.dumps(tree(),indent=2))
 assert all(any(name in (r.get('title'),r.get('label')) for r in tree()) for name in ('Open File','Show in Finder','Quick Look'))
 choose('Quick Look');wait(lambda:bool(ql_pids()-baseline),'preview A'); p=next(iter(ql_pids()-baseline));wait(lambda:bool(window(p)),'preview window A')
 # Terminate only the preview spawned by this host and observe its failure status.
 os.kill(p,9);wait(lambda:p not in ql_pids(),'terminated owned preview')
 wait(lambda:any('Quick Look failed' in str(r) for r in tree()),'preview monitor error')
 p=preview(a,baseline);wait(lambda:bool(window(p)),'preview after monitor failure')
 select(a);panel();choose('Quick Look');wait(lambda:p not in ql_pids(),'toggle preview closed')
 p=preview(a,baseline);wait(lambda:bool(window(p)),'preview reopened')
 select(b);panel();choose('Quick Look');wait(lambda:p not in ql_pids() and bool(ql_pids()-baseline),'preview replacement');p=next(iter(ql_pids()-baseline));wait(lambda:bool(window(p)),'replacement window')
 key(53);wait(lambda:p not in ql_pids() and (find('heading') or {}).get('label')=='Search','mode exit preview cleanup')
 assert gui.poll() is None
 # Confirm the default handler creates a window naming the unique fixture.
 # Never close windows: existing user documents remain untouched.
 assert not fixture_windows(), 'a matching fixture window already exists'
 enter_files();select(a);panel();choose('Open File')
 wait(lambda:bool(fixture_windows()),'default handler fixture window');open_verified=True
 wait(lambda:not window(gui.pid),'launcher hidden after Open File')
 # Reveal is observed through Finder's selected POSIX path.
 foreground();enter_files();select(a);panel();choose('Show in Finder')
 def finder_selected():
  result=subprocess.run(['osascript','-e','tell application "Finder" to get POSIX path of (item 1 of (get selection) as alias)'],capture_output=True,text=True)
  return result.returncode==0 and pathlib.Path(result.stdout.strip()).resolve()==a
 wait(finder_selected,'Finder selection')
 wait(lambda:not window(gui.pid),'launcher hidden after Show in Finder')
 # Delete after the result has been selected and panel opened, so dispatch sees a stale path.
 foreground();enter_files();select(b);panel();b.unlink();choose('Quick Look')
 wait(lambda:any('not exist' in str(r).lower() or 'unavailable' in str(r).lower() or 'no such file' in str(r).lower() or 'existing files only' in str(r).lower() for r in tree()),'stale path error')
 key(53);wait(lambda:(find('heading') or {}).get('label')=='Search','stale error mode exit')
 # An unrelated Quick Look process must survive host death and cleanup.
 unrelated=subprocess.Popen(['/usr/bin/qlmanage','-p','--',str(unrelated_file)],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
 wait(lambda:bool(window(unrelated.pid)),'unrelated preview');baseline=ql_pids()
 foreground();enter_files(require_b=False);p=preview(a,baseline);wait(lambda:bool(window(p)),'preview before host death')
 gui.kill();gui.wait(timeout=10);wait(lambda:p not in ql_pids(),'host-death preview cleanup')
 assert unrelated.poll() is None and window(unrelated.pid),'unrelated preview closed'
 result={'passed':True,'sha256':hashlib.sha256(binary.read_bytes()).hexdigest(),'panel_ax':True,'monitor_error':True,'preview_toggle':True,'preview_replacement':True,'mode_exit':True,'host_death':True,'unrelated_survived':True,'finder_reveal':True,'stale_error':True,'open_window':True}
 (out/'result.json').write_text(json.dumps(result,indent=2)+'\n');print(json.dumps(result),flush=True)
finally:
 if gui and gui.poll() is None: gui.terminate();gui.wait(timeout=10)
 if unrelated and unrelated.poll() is None: unrelated.terminate();unrelated.wait(timeout=10)
 log.close()
 if not os.environ.get('XCAST_FILE_FIXTURES') and not open_verified: shutil.rmtree(fixtures,ignore_errors=True)
 elif open_verified: print('Open fixture retained at:',fixtures,flush=True)
