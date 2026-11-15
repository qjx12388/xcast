import subprocess

queries = ['floor(12345678901234567)-12345678901234567', 'floor(1234567890123456)-1234567890123456', 'ceil(-9007199254740993)+9007199254740993', 'floor(9999999999999999)-9999999999999999', 'average(0x4,2)', 'average(2,0x4)', 'gcd(0x6,4)', 'gcd(6,0x4)', 'floor(0xF/2)', 'ceil(0xF/2)', 'floor(0xF)', 'ceil(0xF)', '0x1<<96', '(0x1<<96)+0', 'abs(0x1<<96)', '0xFFFFFFFFFFFFFFFFFFFFFFFF+1', '-0xFFFFFFFFFFFFFFFFFFFFFFFF-1', '0x1+.5', '0x1+1e-1', '0x1+1e+1', '0XFF+1', '0xFF+1 to hex', '0x1<<-1', '0x1<<128', '0x1&1.5', '0x4^.5', '0x4^0.5', '1 m to ft', '1 m to feet', '1 m to foot', '1 ft to inch', '1 km to m', '10000 m to m', '10000 m to ft', '1 kg to g', '1 l to ml', '1 C to F', '1 C to K', '-274 C to K', '-1 K to C', '10000 m is what % of 1 m', 'sum(-274C,0C)', 'min(-274C,0C)', 'max(-274C,0C)', 'avg(-274C,0C)', 'round(-274C)', 'floor(-274C)', 'ceil(-274C)', 'abs(-274C)', 'sum(-1K,1K)', 'min(-1K,0K)', '-273.1500000001 C to K', '1m to km', '1 hour to min', '1000000 m to m', '1 ft to m']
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
