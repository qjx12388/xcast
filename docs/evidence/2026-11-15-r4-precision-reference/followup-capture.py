import subprocess

queries = ['1e-10+0', '1e-11+0', '1e-20+0', '1e-30+0', '1e-40+0', '1e-50+0', '1e-100+0', '1e-308+0', '1e-330+0', '1/10000000000', '1/100000000000', '1/100000000000000000000', '0.00000000005+0', '0.00000000004+0', '9999999999999999999999999999999999999+1', '10000000000000000000000000000000000000+1', '0x7FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFE+1', '0x7FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF+0', '0x1<<125', '0x1<<126', '0x1<<127', '(0x1<<126)*2', '(-0x1)<<126', '(-0x1)<<127']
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
