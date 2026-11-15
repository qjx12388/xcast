import subprocess
queries = ['25% off $40 + $20', '25% off ($40 + $20)', '10% of 2+3', '10% of (2+3)', '10+5% tip on $80', '(10+5)% tip on $80', '$60 split 1+2', '$60 split (1+2)', '25% off $60 split 3+2']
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
