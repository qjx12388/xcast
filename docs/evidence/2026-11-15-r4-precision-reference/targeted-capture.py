import subprocess

queries = ['79228162514264337593543950335+0', '79228162514264337593543950335+1', '79228162514264337593543950335+10', '79228162514264337593543950335 to hex', '79228162514264337593543950336 to hex', '0xFFFFFFFFFFFFFFFFFFFFFFFF to decimal', '0xFFFFFFFFFFFFFFFFFFFFFFFF+1', '0x1<<96 to decimal', '1e-9+0', '1e-10+0', '1e-11+0', '1e-12+0', '1e-20+0', '1e-21+0', '1e-22+0', '1e-23+0', '1e-24+0', '1e-25+0', '1e-26+0', '1e-27+0', '1e-28+0', '1e-29+0', '1e-30+0', '5e-29+0', '4e-29+0', 'round(1,28)', 'round(1,29)', '1/30000000000', '1/70000000000', '12.345678901234e-11+0', 'round(9007199254740993,0)', 'floor(1.99999999999999999)', '(1.0000000000000001-1)*1e16', '1e-100*1e100', 'round(1e-20,30)', '9007199254740993 m to m', '1 ft to m', '1 m to ft', 'sum(9007199254740993m,1m)', 'sum(1ft,1m)', '1e-20 m to m', '-273.1500000001 C to K', '1e20+0', '1e28+0', '1e29+0', '0x1000000000000000000000000000000 to decimal', '999999999999999999999999999999999999+0', '9999999999999999999999999999999999999+0', '99999999999999999999999999999999999999+0', '999999999999999999999999999999999999999+0']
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
