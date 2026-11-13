#!/usr/bin/env python3
"""Capture synthetic native UI pages and verify native mouse and AX actions.
Diagnostic reproduction only.
Usage: XCAST_ACCEPTANCE_BINARY=/absolute/path/to/xcast-desktop python3 docs/evidence/2026-11-11-usability/navigation-repro.py OUTPUT_DIRECTORY
Build xcast-desktop first. Requires an unlocked macOS session and AX/screen access.
"""
import hashlib,json,os,subprocess,time,sys,tempfile,sqlite3
from pathlib import Path
ROOT=Path(__file__).resolve().parents[3]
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
 x,y,w,h=windows[0]['frame'];assert (w,h)==(750,475),(w,h)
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
 wait(activate,'foreground');wait(lambda:find('settings'),'root')
 ax('press','settings');wait(lambda:find('Command Settings'),'hub')
 ax('press',find('Command Settings')['id']);wait(lambda:find('heading').get('label')=='Command Settings','commands')
 ax('set','input','Calculator');wait(lambda:find('item:0').get('label')=='Calculator','calculator')
 ax('press','item:0');wait(lambda:find('field:0'),'prefs')
 field(0,'mathbox');ax('press','submit');wait(lambda:find('heading').get('label')=='Command Settings','save')
 for i in range(25):
  ax('set','input','Settings');wait(lambda:find('item:1'),'second command')
  ax('press','item:1');wait(lambda:find('field:0'),'second prefs')
  click('back');wait(lambda:find('input').get('value')=='Settings' and find('item:1').get('selected'),'restore second')
  ax('set','input','mathbox');wait(lambda:find('item:0').get('label')=='Calculator','filtered')
  ax('press','item:0');wait(lambda:find('field:0').get('value')=='mathbox','saved alias form')
  ax('press','back');wait(lambda:find('input').get('value')=='mathbox' and find('item:0').get('selected'),'back')
  print('navigation round',i+1,flush=True)
finally:
 gui.terminate();gui.wait(timeout=10);log.close();TEMP.cleanup()
