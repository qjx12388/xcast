import subprocess
queries = ['2^3^2 is what %', '-2^2 is what %', '(10%3)/8 is what %', '1/(1/0) is what %', '1e2/8 is what %', '750 m as % of 3 km', '2 kg as % of 8 kg', '1 kg as % of 8 m', '2 as % of 8', '2 / 8 as percent', '$2/$8 is what %', '€2 is what % of €8', '$2 is what % of €8', '1e309/8 is what %']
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
