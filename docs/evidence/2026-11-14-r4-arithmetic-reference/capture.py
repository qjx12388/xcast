import subprocess
queries = ['1/8', '5/2', '2^3^2', '(2^3)^2', '2^(3^2)', '-2^2', '(-2)^2', '2^-2', '2^(-2)', '1/0', '0/0', 'sqrt(4)', '2+3*4', '5%2', '0.1+0.2', '1e3/8', '9007199254740993+1', '9^0.5', '(-8)^(1/3)', '2^0.5']
try:
    for query in queries:
        output = subprocess.check_output(['/tmp/xcast-percent',query],text=True).splitlines()
        if 'set 0' not in output or not any('|AXTextField|' in line and line.endswith('|'+query) for line in output):
            raise RuntimeError('Root Search query could not be verified; stopping')
        values = [line.split('|',4)[-1] for line in output if '|AXStaticText|' in line]
        try:
            i = values.index('Calculator')
            print(repr(query),repr(values[i:i+5]),flush=True)
        except ValueError:
            print(repr(query),'no calculator match observed',flush=True)
finally:
    subprocess.run(['/tmp/xcast-percent',''],stdout=subprocess.DEVNULL,check=True)
