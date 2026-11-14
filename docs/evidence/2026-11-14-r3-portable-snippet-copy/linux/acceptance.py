#!/usr/bin/env python3
"""Isolated X11 snippet-copy acceptance; all clipboard and profile data are synthetic."""
import os, re, sqlite3, subprocess, sys, tempfile, time
from pathlib import Path

def run(*args): return subprocess.check_output(args, text=True).strip()
def key(k):
    run('xdotool', 'key', '--clearmodifiers', '--delay', '80', k)
    time.sleep(.25)
def wait(f):
    for _ in range(100):
        if f(): return
        time.sleep(.1)
    raise AssertionError('timed out')
def clip(): return run('xclip','-selection','clipboard','-o')
def setclip(v): subprocess.run(['xclip','-selection','clipboard'],input=v,text=True,check=True)
def screenshot(name): run('import','-window',window,str(Path(os.environ['EVIDENCE']) / name))
with tempfile.TemporaryDirectory(prefix='xcast-snippet-test-') as d:
    root=Path(d); data=root/'data'; data.mkdir()
    env=dict(os.environ,XCAST_DATA_DIR=str(data),XCAST_LANGUAGE='en',XCAST_HOTKEY='ctrl+alt+k',XDG_DATA_HOME=str(root/'xdg'))
    def start():
        global window
        p=subprocess.Popen([sys.argv[1]],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        def found():
            global window
            r=subprocess.run(['xdotool','search','--onlyvisible','--pid',str(p.pid),'--name','XCast'],capture_output=True,text=True)
            assert p.poll() is None
            if r.stdout.strip(): window=r.stdout.splitlines()[0]; return True
            return False
        wait(found); run('xdotool','windowfocus','--sync',window); time.sleep(1); return p
    p=start(); p.terminate(); p.wait()
    db=data/'xcast.sqlite'
    def query(sql,args=()):
        with sqlite3.connect(db) as c: return c.execute(sql,args).fetchall()
    template='Hello {argument name="person" placeholder="Name"}, {argument name="person" placeholder="Name"}! {argument name="suffix" default="ok"} {date} {time}'
    with sqlite3.connect(db) as c:
        c.executemany('INSERT INTO entries(id,kind,title,target) VALUES(?,?,?,?)', [('test-good','snippet','Portable fixture',template),('test-clip','snippet','Clipboard fixture','{clipboard}'),('test-bad','snippet','Malformed fixture','{argument name=}'),('test-plain','snippet','Plain fixture','z' * 20000),('test-uuid','snippet','UUID fixture','{uuid}')])
    p=start()
    try:
        def search(s):
            key('ctrl+a'); run('xdotool','type','--clearmodifiers','--delay','10',s); time.sleep(.4)
        def usage(): return query('SELECT id,launches FROM launcher_usage ORDER BY id')
        sentinel='synthetic clipboard sentinel'; setclip(sentinel); before=usage()
        search('Portable fixture'); key('Return'); screenshot('prompt.png')
        key('Return'); assert clip()==sentinel and usage()==before
        screenshot('required.png')
        key('Escape'); assert clip()==sentinel and usage()==before
        key('Return'); second=subprocess.run([sys.argv[1]],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,timeout=10); assert second.returncode == 0
        run('xdotool','type','--clearmodifiers','Alice'); key('Tab'); key('shift+Tab'); key('ctrl+a'); run('xdotool','type','--clearmodifiers','{clipboard}')
        key('ctrl+Return'); wait(lambda: clip()!=sentinel)
        result=clip(); assert re.fullmatch(r'Hello \{clipboard\}, \{clipboard\}! ok .+ .+',result),repr(result)
        assert query('SELECT launches FROM launcher_usage WHERE id=?',('test-good',))==[(1,)]
        setclip(sentinel); before=usage(); search('Clipboard fixture'); key('Return'); time.sleep(.3)
        assert clip()==sentinel and usage()==before; screenshot('unsupported.png')
        search('Malformed fixture'); key('Return'); time.sleep(.3)
        assert clip()==sentinel and usage()==before; screenshot('malformed.png')
        search('Plain fixture'); key('Return'); wait(lambda: clip() == 'z' * 20000)
        search('UUID fixture'); key('Return'); wait(lambda: bool(re.fullmatch(r'[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}',clip())))
        print('PASS: isolated X11 argument prompt, required/default/repeated values, Escape, Tab traversal, literal insertion, unsupported clipboard, malformed input, activation, UUID, long plain copy and usage')
    finally:
        p.terminate(); p.wait(timeout=10)
