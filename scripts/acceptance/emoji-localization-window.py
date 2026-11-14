#!/usr/bin/env python3
"""Opt-in native macOS localized emoji search acceptance; never writes clipboard.

Uses isolated profiles and AX value injection, not physical input methods. Requires
an unlocked GUI session and Accessibility access; terminates only started apps.
"""
import hashlib, json, os, pathlib, sqlite3, subprocess, tempfile, time

root = pathlib.Path(__file__).resolve().parents[2]
binary = pathlib.Path(os.environ.get('XCAST_ACCEPTANCE_BINARY', root/'target/release/xcast-desktop'))
out = pathlib.Path(tempfile.mkdtemp(prefix='xcl-', dir='/tmp'))
print('evidence:', out, flush=True)
ax = out/'ax'
subprocess.run(['swiftc',str(root/'scripts/acceptance/native-ax.swift'),'-o',str(ax)],check=True)
subprocess.run([str(ax),'--check-input'],check=True)
gui = None

def tree():
    p=subprocess.run([str(ax),str(gui.pid)],capture_output=True,text=True)
    return json.loads(p.stdout) if p.returncode==0 else []
def row(id): return next((r for r in tree() if r.get('id')==id),None)
def wait(fn,label):
    deadline=time.monotonic()+20
    while time.monotonic()<deadline:
        if fn(): return
        time.sleep(.15)
    raise AssertionError(label+' '+json.dumps(tree(),ensure_ascii=False))
def act(op,id,*args): subprocess.run([str(ax),str(gui.pid),op,id,*args],check=True,stdout=subprocess.DEVNULL)
def key(code,mods=''): subprocess.run(['osascript','-e',f'tell application "System Events" to tell first application process whose unix id is {gui.pid} to key code {code} {mods}'],check=True)
def results(): return [r for r in tree() if str(r.get('id','')).startswith('entry:emoji:')]
def screenshot(name):
    front=subprocess.check_output(['osascript','-e','tell application "System Events" to unix id of first application process whose frontmost is true'],text=True).strip()
    assert front==str(gui.pid), 'XCast must be frontmost'
    x,y,w,h=(round(n) for n in next(r for r in tree() if r.get('role')=='AXWindow')['frame'])
    subprocess.run(['screencapture','-x','-R',f'{x},{y},{w},{h}',str(out/name)],check=True)
def search(query,character,name):
    act('set','input',query)
    wait(lambda: (row('input') or {}).get('value')==query and any(r.get('id')=='entry:emoji:'+character and r.get('label')==name for r in results()), 'search '+repr(query))
def usage(data):
    with sqlite3.connect(data/'xcast.sqlite') as db: return dict(db.execute("SELECT id, launches FROM launcher_usage WHERE id LIKE 'emoji:%'"))

cases=[('en','snail','snail'),('zh-CN','蜗牛','蜗牛'),('zh-TW','蝸牛','蝸牛'),('ja','エスカルコ\u3099','かたつむり')]
result={'sha256':hashlib.sha256(binary.read_bytes()).hexdigest(),'cases':{},'input_method':'AX value injection; physical IME not tested'}
try:
    for language,query,name in cases:
        data=out/language; data.mkdir()
        env={**os.environ,'XCAST_DATA_DIR':str(data),'XCAST_AI_AVAILABLE':'0','XCAST_LANGUAGE':language}
        with (out/(language+'.log')).open('w') as log: gui=subprocess.Popen([str(binary)],env=env,stdout=log,stderr=subprocess.STDOUT)
        wait(lambda:row('input') is not None,'launcher '+language)
        act('set','input','Search Emoji & Symbols')
        wait(lambda:row('entry:xcast:emoji-symbols') is not None,'discover picker '+language)
        act('focus','input'); wait(lambda:(row('input') or {}).get('focused'),'launcher focus'); key(36)
        wait(lambda:bool(results()),'picker '+language)
        search(query,'🐌',name)
        screenshot(language+'-picker.png')
        search('snail','🐌',name)
        if language=='ja': search('broken bar','¦','broken bar')
        key(53); wait(lambda:row('input') is not None and not results(),'return launcher')
        # Set an entire Unicode query and a UTF-16 selection; acceptance replaces only it.
        prefix='left :'; suffix=' suffix 🐈'; full=prefix+query+suffix
        act('set','input',full); wait(lambda:(row('input') or {}).get('value')==full,'inline text')
        act('focus','input'); wait(lambda:(row('input') or {}).get('focused'),'inline focus')
        cursor=len((prefix+query).encode('utf-16-le'))//2
        act('selection','input',str(cursor),'0')
        wait(lambda:(row('input') or {}).get('selection')==[cursor,0] and any(r.get('id','').startswith('inline-emoji:') and r.get('value')=='🐌' for r in tree()),'localized inline suggestion')
        # Select the actual snail row by accessibility, without using clipboard.
        target=next(r for r in tree() if r.get('id','').startswith('inline-emoji:') and r.get('value')=='🐌')
        before=usage(data); act('press',target['id'])
        wait(lambda:(row('input') or {}).get('value')=='left 🐌'+suffix,'inline replacement and suffix')
        expected=dict(before); expected['emoji:🐌']=expected.get('emoji:🐌',0)+1
        wait(lambda:usage(data)==expected,'exact sequence usage')
        result['cases'][language]={'localized_query':query,'name':name,'english_query':True,'inline_suffix':True,'exact_usage':True,'japanese_fallback':language=='ja'}
        gui.terminate(); gui.wait(timeout=8); gui=None
    result['passed']=True
    (out/'result.json').write_text(json.dumps(result,ensure_ascii=False,indent=2)+'\n')
    print(json.dumps(result,ensure_ascii=False),flush=True)
finally:
    if gui and gui.poll() is None:
        gui.terminate()
        try: gui.wait(timeout=8)
        except subprocess.TimeoutExpired: gui.kill(); gui.wait()
