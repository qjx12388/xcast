#!/usr/bin/env python3
"""Capture synthetic native UI pages and verify native mouse and AX actions.
Usage: python3 scripts/acceptance/interface-polish.py OUTPUT_DIRECTORY
Build xcast-desktop first. Requires an unlocked macOS session and AX/screen access.
"""
import hashlib,json,os,subprocess,time,sys,tempfile,sqlite3
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
OUT=Path(sys.argv[1]).resolve(); OUT.mkdir(parents=True,exist_ok=True)
(OUT/'result.json').unlink(missing_ok=True)
TEMP=tempfile.TemporaryDirectory(prefix='xcast-interface-');BASE=Path(TEMP.name).resolve(); EXT=BASE/'extension';(EXT/'dist').mkdir(parents=True,exist_ok=True)
(EXT/'package.json').write_text(json.dumps({'name':'visual-polish-fixture','type':'module','commands':[{'name':'visual','title':'Interface Gallery','mode':'view'}]}))
(EXT/'dist/visual.js').write_text(r'''
import React from 'react';
import {Action,ActionPanel,Color,Detail,Form,Grid,Icon,List,LocalStorage} from '@raycast/api';
const h=React.createElement;
export default function Command(){
 const [page,setPage]=React.useState('list');const [submits,setSubmits]=React.useState(0);const [name,setName]=React.useState('Weekly design review');const [enabled,setEnabled]=React.useState(true);
 React.useEffect(()=>{void LocalStorage.setItem('state',JSON.stringify({page,name,enabled,submits}));},[page,name,enabled,submits]);
 const actions=h(ActionPanel,{title:'Design workspace'},h(ActionPanel.Section,{title:'Navigate'},...['list','grid','detail','form'].map((p,i)=>h(Action,{key:p,title:'Open '+p,icon:Icon.ArrowRight,autoFocus:i===2,shortcut:{modifiers:['cmd'],key:String(i+1)},onAction:()=>setPage(p)}))),h(ActionPanel.Section,{title:'Manage'},h(Action,{title:'Remove from favorites',icon:Icon.Trash,style:Action.Style.Destructive,onAction:()=>{}})));
 if(page==='detail')return h(Detail,{actions,markdown:'# A calmer workspace\n\nSearch your apps, run a command, or pick up where you left off.\n\n`⌘ K` opens the action panel.\n\n[Read the guide](https://example.com/guide)',metadata:h(Detail.Metadata,null,h(Detail.Metadata.Label,{title:'Status',text:'Ready',icon:{source:Icon.CheckCircle,tintColor:Color.Green}}),h(Detail.Metadata.Label,{title:'Workspace',text:'Personal'}),h(Detail.Metadata.Separator),h(Detail.Metadata.TagList,{title:'Tags'},h(Detail.Metadata.TagList.Item,{text:'Design',color:Color.Purple}),h(Detail.Metadata.TagList.Item,{text:'Product'})),h(Detail.Metadata.Link,{title:'Documentation',text:'View guide',target:'https://example.com/guide'}))});
 if(page==='form')return h(Form,{actions:h(ActionPanel,null,h(Action.SubmitForm,{title:'Save workspace',onSubmit:()=>setSubmits(n=>n+1)}))},h(Form.Description,{text:'Create a focused space for your next project.'}),h(Form.TextField,{id:'name',title:'Name',value:name,onChange:setName}),h(Form.TextField,{id:'description',title:'Description',placeholder:'What are you working on?'}),h(Form.Separator),h(Form.Dropdown,{id:'space',title:'Workspace',defaultValue:'personal'},h(Form.Dropdown.Item,{value:'personal',title:'Personal',icon:Icon.Person}),h(Form.Dropdown.Item,{value:'team',title:'Design team',icon:Icon.Person})),h(Form.Checkbox,{id:'pin',title:'Preferences',label:'Pin to favorites',value:enabled,onChange:setEnabled}),h(Form.TextArea,{id:'notes',title:'Notes',defaultValue:'Review typography, spacing, and keyboard navigation.'}));
 const items=[['Design system','Components and visual guidelines',Icon.Brush,Color.Purple],['Project notes','Ideas worth keeping',Icon.Document,Color.Blue],['Weekly review','Friday at 10:00',Icon.Calendar,Color.Orange],['Quick links','Your frequently visited pages',Icon.Link,Color.Green],['Command library','Tools for your workflow',Icon.Terminal,Color.Red],['Reading list','Saved for a quiet moment',Icon.Book,Color.Yellow]];
 if(page==='grid')return h(Grid,{columns:3,searchBarPlaceholder:'Search your workspace...',actions},h(Grid.Section,{title:'Your workspace'},...items.map(([title,subtitle,icon,color])=>h(Grid.Item,{key:title,title,subtitle,content:{source:icon,tintColor:color},actions}))));
 return h(List,{searchBarPlaceholder:'Search your workspace...',actions},h(List.Section,{title:'Favorites'},...items.slice(0,3).map(([title,subtitle,icon,color])=>h(List.Item,{key:title,title,subtitle,icon:{source:icon,tintColor:color},accessories:[{text:'Workspace'}],actions}))),h(List.Section,{title:'More to explore'},...items.slice(3).map(([title,subtitle,icon,color])=>h(List.Item,{key:title,title,subtitle,icon:{source:icon,tintColor:color},actions}))));
}
''')
subprocess.run(['node','--check',str(EXT/'dist/visual.js')],check=True)
BINARY=Path(os.environ.get('XCAST_ACCEPTANCE_BINARY',str(ROOT/'target/debug/xcast-desktop'))); AX=BASE/'ax'; INPUT=BASE/'input'
APPEARANCE=os.environ.get('XCAST_ACCEPTANCE_APPEARANCE','dark')
assert APPEARANCE in ('dark','light')
subprocess.run(['swiftc',str(ROOT/'scripts/acceptance/native-ax.swift'),'-o',str(AX)],check=True)
subprocess.run(['swiftc',str(ROOT/'scripts/acceptance/text-expansion-fixture.swift'),'-o',str(INPUT)],check=True)
env={**os.environ,'XCAST_DATA_DIR':str(BASE/'data')};env.pop('XCAST_DEV_LAUNCH',None)
subprocess.run([str(AX),'--check'],check=True)
for args in [('add-link','Design guide','https://example.com/guide'),('add-link','微信文档','https://example.com/chinese'),('add-note','Project notebook','Review the command palette.'),('add-snippet','Team greeting','Hello, design team!')]:
 subprocess.run([str(BINARY),*args],env=env,check=True,stdout=subprocess.DEVNULL)
subprocess.run([str(BINARY),'extension-add',str(EXT)],env=env,check=True,stdout=subprocess.DEVNULL)
# The installed app owns the normal launcher shortcut during this isolated run.
(BASE/'data/launcher-settings.json').write_text(json.dumps({'hotkey':'ctrl+alt+meta+F19'}))
LAYOUT=os.environ.get('XCAST_ACCEPTANCE_LAYOUT','standard')
DIMENSIONS={'compact':(680,440),'standard':(750,475),'spacious':(900,600)}[LAYOUT]
(BASE/'data/layout.json').write_text(json.dumps(LAYOUT))
log=(OUT/'launcher.log').open('w');gui=subprocess.Popen([str(BINARY)],env=env,stdout=log,stderr=log)
def tree():
 r=subprocess.run([str(AX),str(gui.pid)],text=True,capture_output=True)
 return json.loads(r.stdout) if r.returncode==0 else []
def find(label):return next((r for r in tree() if r.get('id')==label or r.get('label')==label),{})
def wait(fn,label):
 end=time.monotonic()+30
 while time.monotonic()<end:
  assert gui.poll() is None,'GUI exited: '+(OUT/'launcher.log').read_text()
  if fn():return
  time.sleep(.15)
 raise AssertionError(label+': '+json.dumps(tree()))
def ax(op,label,*values):subprocess.run([str(AX),str(gui.pid),op,label,*values],check=True,stdout=subprocess.DEVNULL)
def click(label):
 wait(activate,'foreground before click')
 rows=tree(); target=next(r for r in rows if r.get('id')==label); window=next(r for r in rows if r.get('role')=='AXWindow')
 x,y,w,h=target['frame']; wx,wy,_,_=window['frame']; assert w>0 and h>0,target
 subprocess.run([str(INPUT),'click-window',str(gui.pid),str(x+w/2-wx),str(y+h/2-wy)],check=True)
def field(index, value):
 target='field:'+str(index)
 ax('set',target,value)
 wait(lambda:find(target).get('value')==value,'field saved in view: '+target)
def search(query, title):
 ax('set','input',query)
 def ready():
  rows=tree()
  return any(r.get('id')=='input' and r.get('value')==query for r in rows) and any(r.get('id','').startswith('entry:') and r.get('label')==title and r.get('selected') for r in rows)
 wait(ready,'selected search result: '+title)
def activate():
 return subprocess.run(['osascript','-e',f'tell application "System Events" to set frontmost of first application process whose unix id is {gui.pid} to true'],capture_output=True).returncode==0
def capture(name):
 wait(activate,'foreground')
 time.sleep(.5); rows=tree();
 windows=[r for r in rows if r.get('role')=='AXWindow'];assert windows,'owned window missing'
 x,y,w,h=windows[0]['frame'];assert all(abs(actual-wanted)<=1 for actual,wanted in zip((w,h),DIMENSIONS)),(w,h)
 for r in rows:
  if r.get('id') in ('input','submit','actions') and r.get('frame',[0,0,0,0])[2]>0:
   a,b,c,d=r['frame'];assert x<=a and y<=b and a+c<=x+w+1 and b+d<=y+h+1,(name,r)
 (OUT/(name+'.json')).write_text(json.dumps(rows,indent=2))
 wid=subprocess.check_output([str(INPUT),'window',str(gui.pid)],text=True).strip()
 subprocess.run(['screencapture','-x','-o','-l',wid,str(OUT/(name+'.png'))],check=True)
 print(name,flush=True)
STORAGE=BASE/'data/extensions'/hashlib.sha256(str(EXT).encode()).hexdigest()/'storage.json'
def state():
 try:return json.loads(json.loads(STORAGE.read_text())['state'])
 except (OSError,ValueError,KeyError):return {}
try:
 wait(activate,'foreground')
 wait(lambda:find('input'),'root input')
 ax('press','settings');wait(lambda:find('item:0').get('label')=='General','settings hub')
 ax('set','input','General');wait(lambda:find('item:0') and not find('item:1'),'settings filter')
 for query,title in [('深色','General'),('熱鍵','Launcher Shortcut'),('ホットキー','Launcher Shortcut'),('copy paste','Clipboard History')]:
  ax('set','input',query);wait(lambda:find('item:0').get('label')==title and not find('item:1'),'settings keywords: '+query)
 ax('set','input','');wait(lambda:find('item:6'),'settings filter restore')
 ax('press','item:0');wait(lambda:find('field:0'),'general settings')
 ax('press','field:0');wait(lambda:find('option:2'),'appearance choices')
 ax('press','option:'+str({'dark':1,'light':2}[APPEARANCE]));wait(lambda:not find('option:0'),'appearance chosen')
 ax('press','submit');wait(lambda:find('item:0').get('label')=='General','preferences saved')
 capture('settings')
 assert json.loads((BASE/'data/appearance.json').read_text())==APPEARANCE,'appearance persistence'
 gui.terminate();gui.wait(timeout=10)
 gui=subprocess.Popen([str(BINARY)],env=env,stdout=log,stderr=log)
 wait(activate,'foreground');wait(lambda:find('settings'),'restart root')
 ax('press','settings');wait(lambda:find('item:0').get('label')=='General','settings after restart')
 ax('press','item:0');wait(lambda:find('field:0').get('value')==APPEARANCE.title(),'appearance survives restart')
 capture('general')
 ax('press','back');wait(lambda:find('item:0').get('label')=='General','general back')
 ax('press','back');wait(lambda:find('settings'),'hub back')
 wait(lambda:any(r.get('id','').startswith('entry:app:') for r in tree()),'application catalog')
 entries=[r for r in tree() if r.get('id','').startswith('entry:')];assert entries and not entries[0]['id'].startswith('entry:xcast:'),'configuration obscures local tools'
 capture('root')
 ax('set','input','Calculator');wait(lambda:find('input').get('value')=='Calculator','application query');time.sleep(1);capture('application')
 assert any(r.get('id','').startswith('entry:app:') and r.get('label')=='Calculator' for r in tree()),'application result missing'
 ax('press','actions');wait(lambda:find('action:1'),'main actions');capture('main-actions')
 ax('set','input','Favorites');wait(lambda:find('action:1') and not find('action:0'),'main action filtering')
 ax('press','submit');wait(lambda:find('input').get('value')=='Calculator','filtered favorite applied through Return handler')
 ax('set','input','');wait(lambda:next((r.get('label') for r in tree() if r.get('id','').startswith('entry:')),None)=='Calculator','favorite first')
 favorite=next(r['id'].removeprefix('entry:') for r in tree() if r.get('id','').startswith('entry:'))
 with sqlite3.connect(BASE/'data/xcast.sqlite') as db:
  assert db.execute('SELECT favorite FROM launcher_usage WHERE id=?',(favorite,)).fetchone()==(1,),'favorite not persisted'
 gui.terminate();gui.wait(timeout=10)
 gui=subprocess.Popen([str(BINARY)],env=env,stdout=log,stderr=log)
 wait(activate,'foreground');wait(lambda:next((r.get('label') for r in tree() if r.get('id','').startswith('entry:')),None)=='Calculator','favorite survives restart')
 ax('press','actions');wait(lambda:find('Remove from Favorites'),'remove favorite action')
 ax('press','action:1');wait(lambda:not find('action:1'),'remove favorite')
 with sqlite3.connect(BASE/'data/xcast.sqlite') as db:
  assert db.execute('SELECT favorite FROM launcher_usage WHERE id=?',(favorite,)).fetchone()==(0,),'unfavorite not persisted'
 ax('set','input','Calculator');wait(lambda:find('input').get('value')=='Calculator','select favorite again');time.sleep(.3)
 ax('press','actions');wait(lambda:find('Add to Favorites'),'add favorite again')
 ax('press','action:1');wait(lambda:not find('action:1'),'favorite reapplied')
 ax('set','input','');wait(lambda:next((r.get('label') for r in tree() if r.get('id','').startswith('entry:')),None)=='Calculator','favorite restored');capture('root')

 # Search, command preferences and immediate hotkey registration share production UI paths.
 search('wxwd','微信文档')
 search('wei xin wen dang','微信文档')
 search('2+3*4','14');capture('calculator')
 search('Calculator','Calculator')
 ax('press','actions');wait(lambda:find('Configure Alias & Shortcut'),'command settings action')
 capture('before-command-settings')
 ax('press','action:2');wait(lambda:find('field:0'),'alias form')
 assert find('heading').get('label')=='Calculator',tree()
 field(0,'mathbox');field(1,'ctrl+alt+meta+F17')
 ax('press','submit');wait(lambda:find('settings'),'command settings saved')
 search('mathbox','Calculator');capture('alias')
 with sqlite3.connect(BASE/'data/xcast.sqlite') as db:
  assert db.execute('SELECT alias,hotkey FROM launcher_preferences WHERE id=?',(favorite,)).fetchone()==('mathbox','ctrl+alt+meta+F17')
 # A second native process probes registration without sending any keystroke.
 probe_source=BASE/'probe.swift';probe=BASE/'probe'
 probe_source.write_text("""import Carbon
let code=UInt32(CommandLine.arguments[1])!
var ref: EventHotKeyRef?
let status=RegisterEventHotKey(code, UInt32(controlKey | optionKey | cmdKey), EventHotKeyID(signature:0x58435052,id:1), GetApplicationEventTarget(), OptionBits(kEventHotKeyExclusive), &ref)
if let ref=ref { UnregisterEventHotKey(ref) }
print(status)
""")
 subprocess.run(['swiftc',str(probe_source),'-o',str(probe)],check=True)
 def occupied(code):return subprocess.check_output([str(probe),str(code)],text=True).strip()!='0'
 assert occupied(64),'command shortcut not registered immediately' # F17
 ax('press','settings');wait(lambda:find('item:0').get('label')=='General','settings for shortcut')
 ax('set','input','Launcher Shortcut');wait(lambda:find('item:0').get('label')=='Launcher Shortcut','filtered settings')
 ax('press','item:0');wait(lambda:find('field:0'),'shortcut form')
 field(0,'ctrl+alt+meta+F17');ax('press','submit');wait(lambda:find('status'),'conflict retains form')
 assert json.loads((BASE/'data/launcher-settings.json').read_text())['hotkey']=='ctrl+alt+meta+F19','conflict changed launcher shortcut'
 capture('shortcut-conflict')
 field(0,'ctrl+alt+meta+F18');ax('press','submit')
 wait(lambda:find('item:0').get('label')=='Launcher Shortcut','return preserves settings filter')
 assert find('input').get('value')=='Launcher Shortcut','settings query lost'
 assert occupied(79) and not occupied(80),'launcher shortcut not rebound immediately' # F18 / F19
 ax('set','input','');wait(lambda:find('Command Settings'),'command settings in hub')
 ax('press',find('Command Settings')['id']);wait(lambda:find('heading').get('label')=='Command Settings','command settings list')
 ax('set','input','Settings');wait(lambda:find('item:1'),'command settings multiple results')
 second_title=find('item:1')['label'];ax('press','item:1');wait(lambda:find('field:0'),'second command preferences')
 click('back');wait(lambda:find('input').get('value')=='Settings' and find('item:1').get('selected'),'mouse back restores second selection');assert find('item:1')['label']==second_title
 ax('set','input','mathbox');wait(lambda:find('item:0').get('label')=='Calculator','command settings filter')
 ax('press','item:0');wait(lambda:find('field:0').get('value')=='mathbox','saved alias form');capture('command-settings')
 ax('press','back');wait(lambda:find('input').get('value')=='mathbox' and find('item:0').get('selected'),'command back restores filter and selection')
 ax('press','item:0');wait(lambda:find('field:0'),'reopen command settings')
 field(1,'');ax('press','submit');wait(lambda:find('input').get('value')=='mathbox' and find('item:0').get('selected'),'command save restores filter and selection');assert not occupied(64),'removed shortcut still registered'
 ax('press','back');wait(lambda:find('item:0').get('label')=='General','command settings back to hub')
 ax('press','back');wait(lambda:find('settings'),'settings back to search')
 assert find('input').get('value')=='mathbox','root query lost'
 assert find('entry:'+favorite).get('selected'),'root selection lost'
 gui.terminate();gui.wait(timeout=10)
 gui=subprocess.Popen([str(BINARY)],env=env,stdout=log,stderr=log)
 wait(activate,'foreground');wait(lambda:find('settings'),'restart after shortcut changes');assert occupied(79),'launcher shortcut lost on restart'
 ax('set','input','Settings');wait(lambda:len([r for r in tree() if r.get('id','').startswith('entry:')])>1,'multiple root results')
 first_entry=next(r['id'] for r in tree() if r.get('id','').startswith('entry:') and r.get('selected'))
 second_entry=next(r['id'] for r in tree() if r.get('id','').startswith('entry:') and r['id']!=first_entry)
 ax('focus',second_entry)
 wait(lambda:any(r.get('id','').startswith('entry:') and r.get('selected') and r.get('id')!=first_entry for r in tree()),'second root selection')
 selected_entry=next(r['id'] for r in tree() if r.get('id','').startswith('entry:') and r.get('selected'))
 ax('press','settings');wait(lambda:find('item:0'),'settings from multi-result query');click('back')
 wait(lambda:find('input').get('value')=='Settings' and find(selected_entry).get('selected'),'root restores selected entry')
 for query,entry,expected in [('Clipboard History','entry:xcast:clipboard-history','Search clipboard history'),('Search Files','entry:xcast:search-files','Search files')]:
  ax('set','input',query);wait(lambda:find(entry),'builtin result: '+query);ax('press',entry);wait(lambda:find('back') and not find('settings'),'builtin with back: '+query)
  click('back');wait(lambda:find('settings') and find('input').get('value')==query,'builtin back restores query: '+query)
 ax('set','input','mathbox');wait(lambda:any(r.get('label')=='Calculator' for r in tree()),'alias survives restart')

 ax('set','input','zzzzzzzzzzzzzzzzzzzzzzzz');wait(lambda:not any(r.get('id','').startswith('entry:') for r in tree()),'empty results');capture('empty')
 assert not find('submit') and not find('actions'),'empty results advertise unavailable actions'
 ax('set','input','Project notebook');wait(lambda:any(r.get('id','').startswith('entry:note:') and r.get('label')=='Project notebook' for r in tree()),'note query')
 note=next(r['id'] for r in tree() if r.get('id','').startswith('entry:note:'))
 ax('press',note);wait(lambda:find('note:title'),'note editor')
 ax('set','note:title','Revised project notebook');wait(lambda:find('note:title').get('value')=='Revised project notebook','note title')
 ax('press','submit');wait(lambda:find('input'),'save note')
 with sqlite3.connect(BASE/'data/xcast.sqlite') as db:
  assert db.execute('SELECT title FROM entries WHERE id=?',(note.removeprefix('entry:'),)).fetchone()==('Revised project notebook',),'note submit did not save'
  assert db.execute('SELECT launches FROM launcher_usage WHERE id=?',(note.removeprefix('entry:'),)).fetchone()==(1,),'note launch not recorded'

 gui.terminate();gui.wait(timeout=10)
 gui=subprocess.Popen([str(BINARY)],env=env,stdout=log,stderr=log)
 wait(activate,'foreground');wait(lambda:find('input'),'extension search input')
 ax('set','input','Interface Gallery');wait(lambda:any(r.get('id','').startswith('entry:extension:') and r.get('label')=='Interface Gallery' for r in tree()),'extension search result')
 extension=next(r['id'] for r in tree() if r.get('id','').startswith('entry:extension:') and r.get('label')=='Interface Gallery')
 ax('press',extension)
 wait(lambda:find('item:0'),'list loaded');capture('list')
 click('actions');wait(lambda:find('action:2'),'mouse opens actions');assert state().get('page')=='list','Actions also ran primary'
 click('actions');wait(lambda:not find('action:0'),'mouse closes actions')
 click('actions');wait(lambda:find('action:2'),'mouse reopens actions before primary')
 click('submit');wait(lambda:state().get('page')=='detail','mouse primary action')
 ax('press','actions');wait(lambda:find('action:0'),'return to gallery list');ax('press','action:0');wait(lambda:state().get('page')=='list','gallery list restored')
 for page,index in [('grid',1),('detail',2),('form',3)]:
  ax('press','actions');wait(lambda:find('action:'+str(index)),'actions');
  if page=='grid':
   assert find('action:2').get('selected'),'extension autoFocus lost when opening actions'
   ax('press','actions');wait(lambda:not find('action:0'),'close actions')
   ax('press','actions');wait(lambda:find('action:2').get('selected'),'extension autoFocus lost on reopen')
   capture('actions')
   ax('set','input','zzzzzznomatches');wait(lambda:not find('action:0') and not find('submit'),'empty extension actions hide primary')
   ax('set','input','');wait(lambda:find('action:2'),'restore extension actions')
  ax('press','action:'+str(index));wait(lambda:state().get('page')==page,'page '+page)
  if find('action:0'):ax('press','actions')
  capture(page)
  if page=='detail':
   metadata=find('metadata');document=find('detail');assert metadata and document,'detail regions missing'
   mx,my,mw,mh=metadata['frame'];dx,dy,dw,dh=document['frame']
   assert mx>dx+dw*.55 and my<dy+40 and mw>=200,(metadata,document)

 # Verify form remains operable after style changes; this uses native AX, not key injection.
 ax('set','field:1','Revised workspace');wait(lambda:state().get('name')=='Revised workspace','form edit')
 ax('press','field:5');wait(lambda:state().get('enabled') is False,'checkbox')
 click('field:6');click('submit');wait(lambda:state().get('submits')==1,'mouse submit while textarea focused')
 click('field:6');ax('press','submit');wait(lambda:state().get('submits')==2,'AX submit while textarea focused')
 # Physical keyboard/IME acceptance remains separate from native mouse and AX checks.
 capture('form-submitted')
 # System is a separate persisted choice and remains available after either explicit theme.
 # Return from the extension before opening the same local settings command.
 for _ in range(8):
  if find('settings'):break
  ax('press','back');time.sleep(.2)
 wait(lambda:find('settings'),'return to root')
 ax('press','settings');wait(lambda:find('item:0').get('label')=='General','settings for system')
 ax('press','item:0');wait(lambda:find('field:0'),'general for system')
 ax('press','field:0');wait(lambda:find('option:0'),'system choice')
 ax('press','option:0');wait(lambda:not find('option:0'),'system chosen')
 ax('press','submit');wait(lambda:find('item:0').get('label')=='General','system saved')
 assert json.loads((BASE/'data/appearance.json').read_text())=='system','system persistence'
 (OUT/'result.json').write_text(json.dumps({'passed':True,'appearance':APPEARANCE,'layout':LAYOUT,'settings_filter':True,'appearance_restart':True,'system_choice':True,'pages':['settings','general','root','application','empty','main-actions','calculator','before-command-settings','alias','shortcut-conflict','command-settings','list','actions','grid','detail','form'],'form_edit':True,'checkbox':True,'note_save':True,'launch_recording':True,'empty_search':True,'application_search':True,'window_geometry':True,'default_order':True,'main_actions_filter':True,'favorite_toggle':True,'favorite_restart':True,'detail_sidebar':True,'extension_action_autofocus':True,'pinyin_search':True,'arithmetic_search':True,'alias_restart':True,'command_hotkey_immediate_register_remove':True,'launcher_hotkey_conflict_rollback':True,'launcher_hotkey_immediate_rebind_restart':True,'settings_return_filter':True,'settings_multilingual_keywords':True,'command_back_and_save_context':True,'root_search_context':True,'mouse_primary_action':True,'mouse_actions_no_bubbling':True,'textarea_mouse_and_ax_submit':True},indent=2))
finally:
 gui.terminate()
 try:gui.wait(timeout=10)
 except subprocess.TimeoutExpired:gui.kill();gui.wait()
 log.close()
 TEMP.cleanup()
