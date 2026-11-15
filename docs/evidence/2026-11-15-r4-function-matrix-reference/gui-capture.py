import subprocess, json
queries=['tan(1)','asin(1)','acos(1)','atan(1)','sinh(1)','asinh(1)','exp(1)','log2(8)','cbrt(-8)','e+0','tau+0','phi+0','π+0']
pids=subprocess.check_output(['pgrep','-f','^/Applications/Raycast.app/Contents/MacOS/Raycast$'],text=True).split()
if len(pids)!=1: raise RuntimeError('Raycast PID not unique')
pid=pids[0]
def read(q): return subprocess.check_output(['/tmp/xcast-functions-ax',pid,q],text=True).splitlines()
def verified(lines,q): return 'set 0' in lines and any('|AXTextField|' in x and x.endswith('|'+q) for x in lines)
print(json.dumps({'pid':pid}),flush=True)
try:
 for i,q in enumerate(queries):
  lines=read(q)
  if i==0 and not verified(lines,q):
   print(json.dumps({'event':'Root Search unavailable; requesting activation','initial':lines}),flush=True)
   subprocess.run(['open','-a','Raycast'],check=True)
   lines=read(q)
  print(json.dumps({'query':q,'verified':verified(lines,q),'ax':lines},ensure_ascii=False),flush=True)
  if not verified(lines,q): raise RuntimeError('Query not verified; stopping')
finally:
 print(json.dumps({'event':'clear','ax':read('')},ensure_ascii=False),flush=True)
