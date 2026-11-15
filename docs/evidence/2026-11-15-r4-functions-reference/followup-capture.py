import subprocess

queries = ['round(23.456,1)', 'round(123.456,-1)', 'round(-1.5)', 'round(1.005,2)', 'round(2.5)', 'abs(-3)+sqrt(4)', 'sum(1,2,3)*2', 'min(3,5)', 'gcd(48,18)', 'sum(1)', 'sum()', 'min(1)', 'average(1)', 'sin(pi/2)', 'sin(90)', 'log(0)', 'sqrt(-1)', '255 to base 7', '255 to binary', '255 to octal', '-255 to hex', '0xFF+1']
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
