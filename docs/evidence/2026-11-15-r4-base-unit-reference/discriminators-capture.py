import subprocess

queries = ['0x2&0x1+1', '1+0x10/2', 'min(2,0xF)']
pids = subprocess.check_output(['pgrep', '-f', '^/Applications/Raycast.app/Contents/MacOS/Raycast$'], text=True).split()
if len(pids) != 1:
    raise RuntimeError('Could not uniquely identify Raycast PID')
pid = pids[0]
print('selected PID', pid, flush=True)

def read(query):
    return subprocess.check_output(['/tmp/xcast-functions-ax', pid, query], text=True).splitlines()

def verified(output, query):
    return 'set 0' in output and any('|AXTextField|' in line and line.endswith('|'+query) for line in output)

try:
    for index, query in enumerate(queries):
        output = read(query)
        if index == 0 and not verified(output, query):
            print('Root Search unavailable; requesting Raycast activation once', flush=True)
            subprocess.run(['open', '-a', 'Raycast'], check=True)
            output = read(query)
        if not verified(output, query):
            raise RuntimeError('Root Search query could not be verified; stopping')
        values = [line.split('|',4)[-1] for line in output if '|AXStaticText|' in line]
        try:
            i = values.index('Calculator')
            print(repr(query), repr(values[i:i+5]), flush=True)
        except ValueError:
            print(repr(query), 'no calculator match observed', flush=True)
finally:
    read('')
