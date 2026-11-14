#!/usr/bin/env python3
"""Native AX and keyboard acceptance in disposable, account-free data."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
OUT = Path(tempfile.mkdtemp(prefix="xcast-accessibility-", dir="/tmp")).resolve()
APP = Path(os.environ.get("XCAST_ACCEPTANCE_BINARY", ROOT / "target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop"))
EXT = OUT / "extension"
(EXT / "dist").mkdir(parents=True)
(EXT / "package.json").write_text(json.dumps({"name":"ax-acceptance", "type":"module", "commands":[{"name":"test", "title":"Accessibility Acceptance", "mode":"view"}]}))
(EXT / "dist/test.js").write_text(r'''
import React from 'react';
import {Action,ActionPanel,Form,List,Grid,Detail,LocalStorage,showToast} from '@raycast/api';
export default function Command() {
  const [page,setPage]=React.useState('form');
  const tagCount=React.useRef(0);
  const [name,setName]=React.useState('Alpha');
  const [secret,setSecret]=React.useState('fixture-secret');
  const [check,setCheck]=React.useState(false);
  const [region,setRegion]=React.useState('us');
  const [files,setFiles]=React.useState([]);
  React.useEffect(()=>{void LocalStorage.setItem('state',JSON.stringify({page,name,secret,check,region,files}));},[page,name,secret,check,region,files]);
  const actions=React.createElement(ActionPanel,null,
    React.createElement(Action,{title:'Open list',shortcut:{modifiers:['cmd'],key:'l'},onAction:()=>setPage('list')}),
    React.createElement(Action,{title:'Open grid',shortcut:{modifiers:['cmd'],key:'g'},onAction:()=>setPage('grid')}),
    React.createElement(Action,{title:'Open detail',shortcut:{modifiers:['cmd'],key:'d'},onAction:()=>setPage('detail')}),
    React.createElement(Action,{title:'Open preview',shortcut:{modifiers:['cmd'],key:'p'},onAction:()=>setPage('preview')}),
    React.createElement(Action,{title:'Empty results',shortcut:{modifiers:['cmd'],key:'e'},onAction:()=>setPage('empty')}),
    React.createElement(Action,{title:'Notify',onAction:()=>showToast({title:'Accessible toast',message:'Action available',primaryAction:{title:'Toast primary',onAction:()=>LocalStorage.setItem('toast','primary')},secondaryAction:{title:'Toast secondary',onAction:()=>LocalStorage.setItem('toast','secondary')}})}));
  if(page==='list')return React.createElement(List,{actions,isShowingDetail:true},React.createElement(List.Item,{title:'First result',subtitle:'First description',actions}),React.createElement(List.Item,{title:'Second result',subtitle:'Second description',actions,detail:React.createElement(List.Item.Detail,{markdown:'[Selected detail link](https://selected.test)'})}));
  if(page==='grid')return React.createElement(Grid,{actions},React.createElement(Grid.Item,{title:'Grid result',content:'G',actions}));
  if(page==='detail')return React.createElement(Detail,{markdown:'# Accessible detail\n\nLong content is readable. [First link](https://first.test) and [Second link](https://second.test).\n\n| Link |\n| --- |\n| [Table link](https://table.test) |\n\n'+Array.from({length:80},(_,i)=>'Paragraph '+i+' of accessible long content.').join('\n\n')+'\n\n[End link](https://end.test)\n\nEnd of long content.',actions,metadata:React.createElement(Detail.Metadata,null,
    React.createElement(Detail.Metadata.Link,{title:'Website',text:'Metadata link',target:'https://metadata.test'}),
    React.createElement(Detail.Metadata.TagList,{title:'Actions'},React.createElement(Detail.Metadata.TagList.Item,{text:'Metadata action',onAction:()=>LocalStorage.setItem('tag',String(++tagCount.current))})))});
  if(page==='preview')return React.createElement(Form,{actions},React.createElement(Form.TextArea,{id:'preview',title:'Preview body',enableMarkdown:true,defaultValue:'[Preview link](https://preview.test)'}));
  if(page==='empty')return React.createElement(List,{isLoading:true,actions},React.createElement(List.EmptyView,{title:'Waiting for results',description:'Loading fixture description'}));
  return React.createElement(Form,{actions},
    React.createElement(Form.Description,{text:'Instructions available to VoiceOver'}),
    React.createElement(Form.TextField,{id:'name',title:'Name',value:name,onChange:setName,error:'Example validation message'}),
    React.createElement(Form.Separator),
    React.createElement(Form.PasswordField,{id:'secret',title:'Password',value:secret,onChange:setSecret}),
    React.createElement(Form.Checkbox,{id:'check',title:'Enabled',label:'Enabled',value:check,onChange:setCheck}),
    React.createElement(Form.Dropdown,{id:'region',title:'Region',value:region,onChange:setRegion},React.createElement(Form.Dropdown.Item,{value:'us',title:'United States'}),React.createElement(Form.Dropdown.Item,{value:'cn',title:'China'})),
    React.createElement(Form.DatePicker,{id:'date',title:'Date'}),
    React.createElement(Form.TextArea,{id:'body',title:'Body',defaultValue:'Multiline\ntext'}),
    React.createElement(Form.FilePicker,{id:'files',title:'Files',value:files,onChange:setFiles,allowMultipleSelection:false}));
}''')
ENV = {**os.environ,"XCAST_DATA_DIR":str(OUT / "data")}
STORAGE = OUT / "data/extensions" / hashlib.sha256(str(EXT).encode()).hexdigest() / "storage.json"
AX, INPUT = OUT / "ax", OUT / "input"
subprocess.run(["swiftc",str(Path(__file__).with_name("native-ax.swift")),"-o",str(AX)],check=True)
subprocess.run([str(AX),"--check-input"],check=True)
subprocess.run(["swiftc",str(Path(__file__).with_name("text-expansion-fixture.swift")),"-o",str(INPUT)],check=True)
def wait(predicate,label):
    end=time.monotonic()+25
    while time.monotonic()<end:
        if predicate(): return
        time.sleep(.15)
    snapshot('failure')
    raise AssertionError(f"{label}: {OUT}")
def state(key="state"):
    try:
        value=json.loads(STORAGE.read_text()).get(key)
        return json.loads(value) if key=="state" else value
    except (FileNotFoundError,ValueError,TypeError):return {}
def tree():
    result=subprocess.run([str(AX),str(gui.pid)],text=True,capture_output=True)
    if result.returncode==2 and gui.poll() is None: return []
    result.check_returncode()
    return json.loads(result.stdout)
def find(label):return next((row for row in tree() if row.get('label')==label or row.get('id')==label),{})
def ax(op,label,*values):subprocess.run([str(AX),str(gui.pid),op,label,*values],check=True,stdout=subprocess.DEVNULL)
def osa(body):subprocess.run(["osascript","-e",f'tell application "System Events"\nset p to first application process whose unix id is {gui.pid}\n{body}\nend tell'],check=True,stdout=subprocess.DEVNULL)
def key(code,modifier=""):
    osa(f'tell p to key code {code}'+(f' using {modifier}' if modifier else ''))
def snapshot(name):
    rows=tree()
    assert 'fixture-secret' not in json.dumps(rows), 'password exposed in AX'
    (OUT / f'{name}.json').write_text(json.dumps(rows,indent=2))
    wid=subprocess.check_output([str(INPUT),'window',str(gui.pid)],text=True).strip()
    subprocess.run(['screencapture','-x','-l',wid,str(OUT/f'{name}.png')],check=True)
# VoiceOver must already be enabled, with scripting allowed in VoiceOver Utility.
# The harness never changes those user preferences or records another app's tree.
VOICEOVER = "--voiceover" in sys.argv
vo_rows = []
def vo(command):
    return subprocess.check_output(["osascript", "-e", 'tell application "VoiceOver" to '+command],text=True,timeout=10).strip()
def vo_record(step, expected):
    wait(lambda:expected in vo('get text under cursor of vo cursor'), 'VoiceOver '+step)
    cursor=vo('get text under cursor of vo cursor')
    assert 'fixture-secret' not in cursor, 'VoiceOver exposed password'
    row={'step':step,'cursor':cursor}
    # Speech can finish with a hint, or be interrupted by unrelated OS activity.
    # Retain only a phrase identifying the fixture control being checked.
    spoken=vo('get content of last phrase')
    assert 'fixture-secret' not in spoken, 'VoiceOver spoke password'
    if expected in spoken: row['spoken']=spoken
    vo_rows.append(row)
    (OUT/'voiceover.json').write_text(json.dumps(vo_rows,indent=2))
def vo_focus(label):
    ax('focus',label)
    wait(lambda:find(label).get('focused'), 'native focus '+label)
    # Respect users who keep VoiceOver and keyboard cursors independent.
    vo('tell commander to perform command "move voiceover cursor to keyboard focus"')
    vo_record(label,label)
def voiceover_form():
    vo_focus('Body');vo_focus('Name')
    for direction, end in [('right','Files'),('left','Name')]:
        visited=[]
        for step in range(12):
            vo('tell vo cursor to move '+direction)
            time.sleep(.5)
            cursor=vo('get text under cursor of vo cursor')
            # Only fixture control names are allowed into retained evidence.
            label=next((label for label in ['Name','Password','Enabled','Region','Choose Date','Date','Body','Files','Continue or run selected action','Show or hide actions','Back or close','Accessibility Acceptance','Instructions available'] if label in cursor),None)
            assert label, 'VoiceOver cursor left the fixture during traversal'
            vo_record(direction+' '+str(step+1),label)
            visited.append(cursor)
            if label == end: break
        assert label == end, 'VoiceOver '+direction+' did not reach '+end
        required = ['Password','Body','Files'] if direction == 'right' else ['Name','Password','Body']
        assert all(any(label in cursor for cursor in visited) for label in required), 'VoiceOver '+direction+' skips form controls'
    vo_focus('Enabled')
    vo('tell vo cursor to perform action')
    wait(lambda:state().get('check') is True,'VoiceOver checkbox action')
    vo_record('checkbox checked','Enabled')
    vo('tell vo cursor to perform action')
    wait(lambda:state().get('check') is False,'VoiceOver checkbox reset')
    vo_focus('Region');vo('tell vo cursor to perform action')
    wait(lambda:bool(find('China')),'VoiceOver opens dropdown')
    vo_focus('China');vo('tell vo cursor to perform action')
    wait(lambda:state().get('region')=='cn','VoiceOver selects dropdown option')
    ax('press','Region');wait(lambda:bool(find('United States')),'reset dropdown')
    ax('press','United States')
    wait(lambda:state().get('region')=='us' and find('Region').get('value')=='us' and not find('United States'),'reset region reaches native tree')
    vo_focus('Choose Date');vo('tell vo cursor to perform action')
    wait(lambda:any(row.get('role')=='AXDateTimeArea' for row in tree()),'VoiceOver opens date chooser')
    key(53);wait(lambda:not any(row.get('role')=='AXDateTimeArea' for row in tree()),'VoiceOver date cancel')
    vo_focus('Files');vo('tell vo cursor to perform action')
    wait(lambda:any(row.get('title')=='Choose' for row in tree()),'VoiceOver opens file chooser')
    key(53);wait(lambda:not any(row.get('title')=='Choose' for row in tree()),'VoiceOver file cancel')
    vo_focus('Name')
    checks['voiceover_form_traversal_and_actions']=True

original=subprocess.check_output([str(INPUT),'source'],text=True).strip()
gui=None
checks={}
try:
    subprocess.run([str(INPUT),'source','com.apple.keylayout.ABC'],check=True)
    subprocess.run([str(APP),'extension-add',str(EXT)],env=ENV,check=True)
    with (OUT/'launcher.log').open('w') as log:
        gui=subprocess.Popen([str(APP)],env=ENV,stdout=log,stderr=subprocess.STDOUT)
    wait(lambda:bool(find('input')),'launcher search')
    ax('set','input','Accessibility Acceptance')
    wait(lambda:bool(find('Accessibility Acceptance')),'fixture command')
    ax('press','Accessibility Acceptance')
    wait(lambda:bool(state()),'initial form')
    osa('set frontmost of p to true\nperform action "AXRaise" of window "XCast" of p')
    wait(lambda:bool(find('Name')),'semantic form tree')
    snapshot('form')
    name_bounds,password_bounds=find('Name')['frame'],find('Password')['frame']
    assert name_bounds[2]>0 and name_bounds[3]>0
    assert password_bounds[2]>0 and password_bounds[1]>=name_bounds[1]+name_bounds[3], (name_bounds,password_bounds)
    ax('hit','Name')
    ax('hit','submit');ax('hit','actions')
    checks['layout_bounds_and_hit_testing']=True
    assert find('Name')['role']=='AXTextField'
    assert 'Example validation message' in find('Name')['help']
    assert find('Password')['subrole']=='AXSecureTextField'
    assert any('Instructions available' in str(row.get('value','')) for row in tree())
    assert find('Enabled')['value'] == 0
    assert not next(row for row in tree() if 'Instructions available' in str(row.get('value','')))['actions']
    assert find('Choose Date')['actions']==['AXPress'] or 'AXPress' in find('Choose Date')['actions']
    assert not any(row.get('id','').startswith('action:') for row in tree()), 'closed ActionPanel exposed hidden actions'
    checks['form_semantics_and_password_masking']=True
    if VOICEOVER: voiceover_form()
    ax('set','Name','AX edited')
    wait(lambda:state().get('name')=='AX edited','AX text edit callback')
    ax('focus','Name');time.sleep(.3)
    key(48)
    wait(lambda:find('Password').get('focused'),'Tab skips separator')
    key(48,'shift down')
    wait(lambda:find('Name').get('focused'),'Shift Tab reverses')
    checks['forward_reverse_keyboard_focus']=True
    key(48);key(48);key(49)
    wait(lambda:state().get('check') is True,'keyboard checkbox callback')
    wait(lambda:find('Enabled').get('value') == 1,'numeric checkbox value')
    ax('press','Region')
    wait(lambda:bool(find('China')),'dropdown choices')
    snapshot('dropdown')
    ax('press','China')
    wait(lambda:state().get('region')=='cn','AX dropdown callback')
    checks['editable_values_and_choices']=True
    ax('press','Choose Date')
    wait(lambda:any(row.get('role')=='AXDateTimeArea' for row in tree()),'native date chooser')
    snapshot('date-chooser')
    key(53)
    wait(lambda:not any(row.get('role')=='AXDateTimeArea' for row in tree()),'date chooser Escape')
    ax('press','Files')
    wait(lambda:any(row.get('role')=='AXButton' and row.get('title')=='Choose' for row in tree()),'native file chooser')
    key(53)
    wait(lambda:not any(row.get('role')=='AXButton' and row.get('title')=='Choose' for row in tree()),'file chooser Escape')
    assert state()['files']==[]
    checks['native_date_and_file_chooser_cancellation']=True
    osa('tell p to keystroke "k" using command down')
    wait(lambda:bool(find('Filter actions')),'action panel')
    ax('set','Filter actions','Notify')
    wait(lambda:bool(find('Notify')) and not bool(find('Open list')),'filtered actions')
    ax('selection','Filter actions','1','3')
    wait(lambda:find('Filter actions').get('selection')==[1,3],'action filter text selection')
    snapshot('action-filter-selection')
    key(51)
    wait(lambda:find('Filter actions').get('value')=='Nfy','action filter edits its selected text')
    assert state()['name']=='AX edited', 'action filter changed the form input'
    ax('set','Filter actions','Notify')
    wait(lambda:bool(find('Notify')),'restore filtered action')
    ax('press','Notify')
    wait(lambda:bool(find('Toast primary')),'toast semantics')
    snapshot('toast')
    key(18,'{command down, shift down}')
    wait(lambda:state('toast')=='primary','toast keyboard action')
    ax('press','Toast secondary')
    wait(lambda:state('toast')=='secondary','toast AX action')
    checks['action_filter_and_toast_actions']=True
    assert any(row.get('role')=='FocusedWindow' and row.get('title')=='XCast' for row in tree()), 'toast stole keyboard focus'
    osa('tell p to keystroke "l" using command down')
    wait(lambda:bool(find('Second result')),'list semantics')
    key(125)
    wait(lambda:find('Second result').get('selected'),'list arrow navigation')
    assert find('input')['focused'] if find('input') else any(row.get('id')=='input' and row.get('focused') for row in tree())
    snapshot('list')
    if VOICEOVER: vo_focus('Second result')
    key(48)
    wait(lambda:find('Selected detail link').get('focused'),'list detail link Tab focus')
    ax('hit','Selected detail link')
    key(48,'shift down')
    wait(lambda:any(row.get('id')=='input' and row.get('focused') for row in tree()),'list detail returns search focus')
    osa('tell p to keystroke "g" using command down')
    wait(lambda:bool(find('Grid result')),'grid semantics')
    snapshot('grid')
    if VOICEOVER: vo_focus('Grid result')
    osa('tell p to keystroke "d" using command down')
    wait(lambda:any('Long content is readable' in row.get('label','') for row in tree()),'detail semantics')
    snapshot('detail')
    assert any('End of long content.' in row.get('label','') for row in tree())
    assert not any(row.get('id')=='input' for row in tree()), 'Detail exposed hidden search field'
    for via_ax in [False, True]:
        if via_ax: ax('press','actions')
        else: osa('tell p to keystroke "k" using command down')
        wait(lambda:find('Filter actions').get('focused'),'detail action filter receives focus')
        ax('set','Filter actions','Open grid')
        ax('selection','Filter actions','5','4')
        wait(lambda:find('Filter actions').get('selection')==[5,4],'detail action filter text selection')
        snapshot('detail-action-filter-'+('ax' if via_ax else 'keyboard'))
        key(53)
        wait(lambda:not find('Filter actions'),'detail action panel closes')
    checks['action_filter_selection_and_detail_focus']=True
    labels=['First link','Second link','Table link','End link','Website: Metadata link','Metadata action']
    for label in labels:
        key(48)
        wait(lambda:find(label).get('focused'),'Detail Tab '+label)
        wait(lambda:10 < find(label).get('frame',[0,0])[1] < find('submit')['frame'][1], 'Detail focused control scrolls into viewport '+label)
        ax('hit',label)
        if label!='Metadata action': assert find(label)['role']=='AXLink'
    key(36)
    wait(lambda:state('tag')=='1','keyboard metadata action')
    key(48,'shift down')
    wait(lambda:find('Website: Metadata link').get('focused'),'Detail reverse traversal')
    if VOICEOVER:
        for label in labels: vo_focus(label)
        vo('tell vo cursor to perform action')
        wait(lambda:state('tag')=='2','VoiceOver metadata action')
    snapshot('detail-controls')
    osa('tell p to keystroke "p" using command down')
    wait(lambda:bool(find('Preview link')),'Markdown preview link')
    ax('focus','Preview body');time.sleep(.2);key(48)
    wait(lambda:find('Preview link').get('focused'),'preview link keyboard focus')
    ax('hit','Preview link')
    key(48,'shift down')
    wait(lambda:find('Preview body').get('focused'),'preview link reverse traversal')
    if VOICEOVER: vo_focus('Preview link')
    snapshot('preview')
    checks['detail_links_metadata_actions_and_markdown_preview']=True
    osa('tell p to keystroke "e" using command down')
    wait(lambda:bool(find('Waiting for results')) and bool(find('Loading')),'loading and empty semantics')
    snapshot('empty')
    checks['long_content_loading_empty_and_error_help']=True
    checks['list_grid_detail_and_search_focus']=True
    key(53)
    wait(lambda:any(row.get('id')=='input' and row.get('label')=='Search' for row in tree()),'return to launcher and close notification')
    assert not find('Toast primary'), 'notification remained after leaving extension'
    assert gui.poll() is None, 'native window teardown terminated the app'
    checks['notification_teardown_and_back_navigation']=True
    osa('tell p to keystroke "n" using command down')
    wait(lambda:bool(find('Title')) and bool(find('Body')),'local note fields')
    if VOICEOVER: vo_focus('Title');vo_focus('Body')
    ax('set','Title','Accessible local note')
    ax('focus','Title');time.sleep(.2);key(48)
    wait(lambda:find('Body').get('focused'),'note Tab traversal')
    ax('set','Body','Accessible local body')
    key(36,'command down')
    wait(lambda:any(row.get('id')=='input' for row in tree()),'note saved')
    notes=json.loads(subprocess.check_output([str(APP),'search','Accessible local note'],env=ENV,text=True))
    assert any(row['target']=='Accessible local body' for row in notes)
    subprocess.run([str(APP),'add-snippet','Accessible arguments','{argument name="First"} {argument name="Second"}'],env=ENV,check=True)
    ax('set','input','Accessible arguments')
    wait(lambda:bool(find('Accessible arguments')),'local argument command')
    ax('press','Accessible arguments')
    wait(lambda:bool(find('First')) and bool(find('Second')),'argument fields')
    ax('set','First','One');ax('focus','First');time.sleep(.2);key(48)
    wait(lambda:find('Second').get('focused'),'argument Tab traversal')
    key(48,'shift down')
    wait(lambda:find('First').get('focused'),'argument reverse traversal')
    if VOICEOVER: vo_focus('Second');vo_focus('First')
    snapshot('arguments')
    key(53)
    checks['account_free_notes_and_argument_forms']=True
    (OUT/'result.json').write_text(json.dumps(checks,indent=2))
    print(f'PASS {checks}; artifacts {OUT}',flush=True)
finally:
    try:
        if gui:
            gui.terminate()
            try:gui.wait(timeout=10)
            except subprocess.TimeoutExpired:gui.kill();gui.wait()
    finally:
        subprocess.run([str(INPUT),'source',original],check=True)
