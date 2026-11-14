#!/usr/bin/env python3
"""Opt-in macOS launcher UI acceptance; uses a disposable app and data directory."""
import hashlib, json, os, pathlib, subprocess, tempfile, time
root = pathlib.Path(__file__).resolve().parents[2]
out = pathlib.Path(tempfile.mkdtemp(prefix='xcast-app-actions-window-'))
print('evidence:', out, flush=True)
binary = pathlib.Path(os.environ.get('XCAST_ACCEPTANCE_BINARY', root/'target/release/xcast-desktop'))
ax = out/'ax'; home = out/'home'; bundle = home/'Applications/XCast Action Fixture.app'; contents = bundle/'Contents'
(contents/'MacOS').mkdir(parents=True)
(contents/'Info.plist').write_text('''<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>cc.corrin.xcast.action-fixture</string><key>CFBundleName</key><string>XCast Action Fixture</string><key>CFBundleExecutable</key><string>fixture</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>''')
subprocess.run(['swiftc',str(root/'scripts/acceptance/app-actions-fixture.swift'),'-o',str(contents/'MacOS/fixture')],check=True)
subprocess.run(['swiftc',str(root/'scripts/acceptance/native-ax.swift'),'-o',str(ax)],check=True)
subprocess.run([str(ax),'--check'],check=True)
env={**os.environ,'XCAST_DATA_DIR':str(out/'data'),'XCAST_AI_AVAILABLE':'0','XCAST_LANGUAGE':'en'}
(out/'data').mkdir(); (out/'data/launcher-settings.json').write_text('{"hotkey":"ctrl+alt+meta+F16"}')
link = pathlib.Path.home()/'Applications/XCast Action Fixture.app'
link.parent.mkdir(exist_ok=True)
if link.exists() or link.is_symlink(): raise RuntimeError('fixture link already exists')
link.symlink_to(bundle)
gui=None; fixture=None
def tree():
 r=subprocess.run([str(ax),str(gui.pid)],capture_output=True,text=True)
 return json.loads(r.stdout) if r.returncode==0 else []
def wait(f,label):
 end=time.monotonic()+20
 while time.monotonic()<end:
  if f(): return
  time.sleep(.15)
 raise AssertionError(label+' '+json.dumps(tree()))
def action(op,label,*args): subprocess.run([str(ax),str(gui.pid),op,label,*args],check=True)
def key(code,mod=''):
 subprocess.run(['osascript','-e',f'tell application "System Events" to tell first application process whose unix id is {gui.pid} to key code {code} {mod}'],check=True)
def start_fixture():
 global fixture
 fixture=subprocess.Popen(['/usr/bin/open','-n','-W',str(bundle)])
 time.sleep(2)
def panel():
 subprocess.run(['osascript','-e',f'tell application "System Events" to set frontmost of first application process whose unix id is {gui.pid} to true'],check=True)
 action('set','input','XCast Action Fixture')
 wait(lambda:any('XCast Action Fixture' in str(r) for r in tree()),'fixture search')
 key(40,'using command down')
 wait(lambda:any('Hide Application' in str(r) for r in tree()),'application actions')
def choose(title):
 try: action('press',title)
 except subprocess.CalledProcessError:
  # Search selects the desired action even when rows do not expose AXPress.
  action('set','action-input',title); key(36)
try:
 with (out/'gui.log').open('w') as log: gui=subprocess.Popen([str(binary)],env=env,stdout=log,stderr=subprocess.STDOUT)
 wait(lambda:any(r.get('id')=='input' for r in tree()),'launcher input')
 start_fixture()
 panel(); (out/'panel.json').write_text(json.dumps(tree(),indent=2)); choose('Hide Application')
 time.sleep(1)
 # System Events reports the visible state of the fixture process.
 visible=subprocess.check_output(['osascript','-e','tell application "System Events" to get visible of first application process whose bundle identifier is "cc.corrin.xcast.action-fixture"'],text=True).strip()
 assert visible=='false', 'fixture was not hidden: '+visible
 panel(); choose('Quit Application'); wait(lambda:fixture.poll() is not None,'normal quit')
 panel(); choose('Quit Application'); wait(lambda:any('no longer available' in str(r) for r in tree()),'stale application error')
 (contents/'refuse').touch(); start_fixture(); panel(); choose('Quit Application');time.sleep(1)
 assert fixture.poll() is None, 'termination refusal was bypassed'
 result={'passed':True,'sha256':hashlib.sha256(binary.read_bytes()).hexdigest(),'hide':True,'quit':True,'stale_error':True,'refusal':True}
 (out/'result.json').write_text(json.dumps(result,indent=2));print(json.dumps(result),flush=True)
finally:
 link.unlink(missing_ok=True)
 subprocess.run(['pkill','-f',str(contents/'MacOS/fixture')],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
 if fixture and fixture.poll() is None: fixture.terminate()
 if gui and gui.poll() is None: gui.terminate();gui.wait(timeout=8)
