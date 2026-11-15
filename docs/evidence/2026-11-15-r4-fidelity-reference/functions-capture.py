import subprocess

queries = ['floor(9007199254740991)', 'floor(9007199254740992)', 'floor(9007199254740993)', 'floor(9007199254740993)-9007199254740993', 'floor(9007199254740995)-9007199254740995', 'ceil(9007199254740993)-9007199254740993', 'floor(999999999999999.9)-999999999999999', 'ceil(999999999999999.1)-999999999999999', 'floor(123456789012345.9)', 'ceil(123456789012345.1)', 'floor(-1.000000000000001)', 'ceil(-1.000000000000001)', 'sqrt(2)', 'sqrt(9999999999999999999999999999)', 'sqrt(9007199254740993)', 'sqrt(4)*sqrt(4)', '2^0.5', '9^0.5', '2^53', '2^96', 'pi', 'pi+0', 'pi*1e16', 'sin(pi)', 'cos(pi)', 'sin(1e20)', 'cos(1e20)', 'log(1e28)', 'ln(1e28)', 'average(0x10,0x20)', 'avg(0x10,0x20)', 'gcd(0x10,0x18)', 'floor(0x10)', 'ceil(0x10)', 'round(0x10)', 'abs(0x10)', 'min(0x10,0x20)', 'max(0x10,0x20)', 'sum(0x10,0x20)', 'average(0x10,16)', 'average(16,0x10)', 'gcd(0x10,8)', 'floor(0x10)+0', 'ceil(0x10)+0']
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
