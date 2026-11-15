import subprocess

queries = ['9007199254740991 to hex', '9007199254740992 to hex', '9007199254740993 to hex', '9223372036854775807 to hex', '9223372036854775808 to hex', '18446744073709551615 to hex', '18446744073709551616 to hex', '170141183460469231731687303715884105727 to hex', '170141183460469231731687303715884105728 to hex', '-9007199254740993 to hex', '-9223372036854775808 to hex', '-9223372036854775809 to hex', '-170141183460469231731687303715884105728 to hex', '0x7FFFFFFFFFFFFFFF+1', '0xFFFFFFFFFFFFFFFF+1', '0x7FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF+1', '0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF+1', '0x80000000000000000000000000000000 to decimal', '0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF to decimal', '0x100000000000000000000000000000000 to decimal', '-0x80000000000000000000000000000000', '0x1<<63', '0x1<<64', '0x1<<126', '0x1<<127', '0x1<<128', '0x7FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF*2', '0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF>>1', '0x10000000000000000+1', '0xFFFFFFFFFFFFFFFF*0x2']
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
