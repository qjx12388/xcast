import subprocess

queries = ['max(2hours 30min,200min)', 'min(2hours 30min,200min)', 'sum(1h,30min)', 'average(1h,30min)', 'gcd(60min,30min)', 'max(1h,30min) to min', 'max(30min,1h)', 'sum(30min,1h)', 'sum(1h,sum(30min,15min))', 'max(1h,2kg)', 'sum(1m,2s)', 'round(1.5h)', 'round(1.25h,1)', 'abs(-2h)', 'min(1km,500m)', 'sum(1km,500m)', 'average(1km,500m)', 'max(500m,1km) to m', 'max(1h,30min,2h)', 'sum(1h,2)', 'sum(1kg,500g)']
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
