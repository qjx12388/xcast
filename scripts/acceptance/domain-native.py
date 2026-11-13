#!/usr/bin/env python3
"""Serial native acceptance for local calculations, Docker recovery, size and locales."""
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import time
import uuid

ROOT=Path(__file__).resolve().parents[2]
OUT=Path(sys.argv[1]).resolve(); OUT.mkdir(parents=True,exist_ok=True)
(OUT/'result.json').unlink(missing_ok=True)
BINARY=Path(os.environ.get('XCAST_ACCEPTANCE_BINARY',ROOT/'target/debug/xcast-desktop'))
CATALOG=json.loads((ROOT/'crates/xcast-desktop/locales/messages.json').read_text())
locale='en'; gui=None

def run(*args): return subprocess.run(list(map(str,args)),capture_output=True,text=True,check=True).stdout.strip()
with tempfile.TemporaryDirectory(prefix='xcast-domain-native-') as tmp:
    base=Path(tmp); data=base/'data'; data.mkdir()
    (data/'language.json').write_text('"en"'); (data/'launcher-settings.json').write_text('{"hotkey":"ctrl+alt+meta+F16"}')
    ax=base/'ax'; capture_tool=base/'capture'
    run('swiftc',ROOT/'scripts/acceptance/native-ax.swift','-o',ax); run(ax,'--check')
    run('swiftc',ROOT/'scripts/acceptance/text-expansion-fixture.swift','-o',capture_tool)
    # Preserve every pasteboard flavor privately, including non-text content.
    (base/'pasteboard.swift').write_text('''import AppKit
let path=CommandLine.arguments[2]
let board=NSPasteboard.general
if CommandLine.arguments[1]=="save" {
 let items=(board.pasteboardItems ?? []).map { item in Dictionary(uniqueKeysWithValues:item.types.compactMap { type in item.data(forType:type).map { (type.rawValue,$0.base64EncodedString()) } }) }
 try JSONSerialization.data(withJSONObject:items).write(to:URL(fileURLWithPath:path),options:.atomic)
} else {
 let values=try JSONSerialization.jsonObject(with:Data(contentsOf:URL(fileURLWithPath:path))) as! [[String:String]]
 let items=values.map { value in let item=NSPasteboardItem(); for (type,data) in value { item.setData(Data(base64Encoded:data)!,forType:NSPasteboard.PasteboardType(type)) }; return item }
 board.clearContents(); board.writeObjects(items)
}
''')
    pasteboard=base/'pasteboard'; run('swiftc',base/'pasteboard.swift','-o',pasteboard); run(pasteboard,'save',base/'clipboard.json'); (base/'clipboard.json').chmod(0o600)
    env={**os.environ,'XCAST_DATA_DIR':str(data),'XCAST_SAAS_KEYCHAIN_SERVICE':'dev.xcast.acceptance.domain.'+uuid.uuid4().hex}
    for key in ('XCAST_DEV_LAUNCH','XCAST_LANGUAGE'): env.pop(key,None)
    log=(OUT/'launcher.log').open('w')
    def text(value): return value if locale=='en' else CATALOG[value][['zh-CN','zh-TW','ja'].index(locale)]
    def rows():
        result=subprocess.run([str(ax),str(gui.pid)],capture_output=True,text=True)
        return json.loads(result.stdout) if result.returncode==0 else []
    def find(key): return next((r for r in rows() if key in (r.get('id'),r.get('label'))),{})
    def wait(check,label):
        end=time.monotonic()+30
        while time.monotonic()<end:
            assert gui.poll() is None,'GUI exited'
            if check(): return
            time.sleep(.12)
        (OUT/'failure.json').write_text(json.dumps(rows(),ensure_ascii=False,indent=2))
        raise AssertionError(label+': '+json.dumps(rows(),ensure_ascii=False))
    def press(key): run(ax,gui.pid,'press',key)
    def set_(key,value):
        run(ax,gui.pid,'set',key,value); wait(lambda:find(key).get('value')==value,'set '+key)
    def start():
        global gui
        gui=subprocess.Popen([str(BINARY)],env=env,stdout=log,stderr=log)
        wait(lambda:find('settings'),'startup')
    def stop(): gui.terminate(); gui.wait(timeout=15)
    def root():
        for _ in range(8):
            if find('settings'): return
            press('back'); time.sleep(.2)
        wait(lambda:find('settings'),'return to root')
    def command(query,key):
        root(); set_('input',query)
        wait(lambda:find('entry:'+key).get('selected'),'selected '+key); press('entry:'+key)
    def action(title):
        press('actions'); wait(lambda:find(text(title)),'action '+title); press(text(title))
    def capture(name):
        # Only the fixture process is foregrounded and captured.
        run('osascript','-e',f'tell application "System Events" to set frontmost of first application process whose unix id is {gui.pid} to true')
        time.sleep(.3); state=rows(); (OUT/(name+'.json')).write_text(json.dumps(state,ensure_ascii=False,indent=2))
        window=run(capture_tool,'window',gui.pid); run('screencapture','-x','-o','-l',window,OUT/(name+'.png'))
    def history_count():
        with sqlite3.connect(data/'xcast.sqlite') as db: return db.execute('SELECT COUNT(*) FROM calculator_history').fetchone()[0]
    try:
        start()
        for query,result in [('2+3*4','14'),('11*11','121')]:
            command(query,'calculator:'+query)
            wait(lambda:run('pbpaste')==result and history_count()>0,'calculation copied and recorded')
        command('Calculator History','xcast:calculator-history'); wait(lambda:find('item:1'),'two calculations'); capture('calculator-history')
        press('item:1'); wait(lambda:run('pbpaste')=='14' and find('item:0').get('label')=='14','recopy reorders')
        action('Delete Calculation'); wait(lambda:history_count()==1 and not find('item:1'),'delete calculation')
        action('Clear Calculation History'); wait(lambda:history_count()==0 and not find('item:0'),'clear history'); capture('calculator-cleared')
        command('Docker Diagnostics','xcast:docker-diagnostics')
        ready='Docker is ready. You can install containers or manage existing connections.'
        wait(lambda:ready in json.dumps(rows()),'Docker ready'); capture('docker-ready')
        action('Run Diagnostics Again'); wait(lambda:ready in json.dumps(rows()),'Docker retry')
        action('Docker Extensions'); wait(lambda:find(text('Docker Diagnostics')),'Docker connections'); capture('docker-connections')
        for next_locale,option,size_option,dimensions in [('en',1,0,(680,440)),('zh-CN',2,1,(750,475)),('zh-TW',3,2,(900,600)),('ja',4,0,(680,440))]:
            root(); press('settings'); wait(lambda:find('item:0'),'settings'); press('item:0'); wait(lambda:find('field:3'),'preferences')
            press('field:2'); wait(lambda:find('option:4'),'language options'); press('option:'+str(option)); wait(lambda:not find('option:0'),'language selected')
            press('field:3'); wait(lambda:find('option:2'),'size options'); press('option:'+str(size_option)); wait(lambda:not find('option:0'),'size selected'); press('submit')
            locale=next_locale
            wait(lambda:find('item:0').get('label')==text('General'),'language applied')
            wait(lambda:all(abs(a-b)<=1 for a,b in zip(next(r['frame'][2:] for r in rows() if r.get('role')=='AXWindow'),dimensions)),'immediate window size')
            assert json.loads((data/'language.json').read_text())==locale
            press('item:0'); wait(lambda:find('field:3').get('label')==text('Window Size'),'translated preferences'); capture(locale+'-general')
            stop(); start(); root(); press('settings'); wait(lambda:find('item:0').get('label')==text('General'),'saved language after restart')
            press('item:0'); wait(lambda:find('field:3').get('value')==text(['Compact','Standard','Spacious'][size_option]),'saved size after restart')
            command('Calculator History','xcast:calculator-history'); wait(lambda:text('Copy a calculation result to save it here. History stays on this Mac.') in json.dumps(rows(),ensure_ascii=False),'translated empty history'); capture(locale+'-calculator')
            command('Docker Diagnostics','xcast:docker-diagnostics'); wait(lambda:text(ready) in json.dumps(rows(),ensure_ascii=False),'translated diagnostics'); capture(locale+'-docker')
        (OUT/'result.json').write_text(json.dumps({'passed':True,'calculator_copy_history_recopy_delete_clear':True,'docker_ready_retry_connections':True,'size_save_immediate_and_restart':True,'language_save_immediate_and_restart':['en','zh-CN','zh-TW','ja'],'native_pages':['general','calculator','docker'],'input':'per-process AX; no synthetic keyboard','executable_sha256':hashlib.sha256(BINARY.read_bytes()).hexdigest()},indent=2)+'\n')
    finally:
        if gui and gui.poll() is None: stop()
        log.close(); run(pasteboard,'restore',base/'clipboard.json')
