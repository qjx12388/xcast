import subprocess
queries = ['1/8 is what %', '1/3 is what %', '2 is what % of 8', '2/8 as %', '-1/8 is what %', '1/-8 is what %', '0/8 is what %', '1/0 is what %', '0/0 is what %', '1/8 is what % please', '(1+1)/8 is what %', '1/(4+4) is what %', '1+1/8 is what %', '1/8 IS WHAT %', '1 / 8  is  what  %', '1/8 is what percent', '$2 is what % of $8', '25% off $60 split 3']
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
