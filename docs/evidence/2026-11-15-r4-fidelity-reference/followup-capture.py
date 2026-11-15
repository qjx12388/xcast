import subprocess

queries = ['sqrt(9007199254740993)-94906265.6242516', 'sin(1)*1e15-841470984807897', 'pi*1e15-3141592653589790', '(2^0.5)*1e15-1414213562373100', 'average(0x1,2)', 'round(0x1/2,1)', 'round(0x1,1)', 'sum(0x1,0.5)', 'floor(0x10)+0x1', '0x8<<-1', '0x8>>-1', '0x8<<-2', '0x8>>-2', '0x8<<-1000', '0x1+.5 to hex', '0x1+.5 to decimal', '0B10+1', '0O10+1', '0x9^0.5', '0x4^-0.5', '0x2^0.5', '0x4^1.5', 'sum(-274C,0C)', 'min(-274C,0C)', 'max(-274C,0C)', 'avg(-274C,0C)', 'round(-274C)', 'floor(-274C)', 'ceil(-274C)', 'abs(-274C)', 'sum(-1K,1K)', 'min(-1K,0K)', '-273.1500000001 C to K', '1m to km', '1 hour to min', '1000000 m to m', '1 ft to m']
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
        if not verified(output, query):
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
