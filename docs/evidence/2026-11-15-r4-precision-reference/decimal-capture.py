import subprocess

queries = ['1/3', '2/3', '1/6', '1/7', '1/8', '1/20000000000', '1e-10', '1e-11', '1e-20', '1e-100', '1e-308', '1e-320', '1e-324', '1e-330', '1e308*10', '1e309', '0.1+0.2', '0.12345678901234567890+0', 'round(1.005,2)', 'round(2.675,2)', 'round(-1.005,2)', 'round(1.23456789015,10)', 'round(1.23456789014,10)', 'round(5e-11,10)', 'round(4e-11,10)', 'sqrt(2)', 'sin(1)', '1/0', '0/0', '99999999999999999999999999999999999999+1']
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
