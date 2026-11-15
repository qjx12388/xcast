import subprocess
for query in ('20% of 3','10% of 3'):
    output = subprocess.check_output(['/tmp/xcast-percent',query],text=True).splitlines()
    values = [line.split('|',4)[-1] for line in output if '|AXStaticText|' in line]
    try:
        i = values.index('Calculator')
        print(repr(query),repr(values[i:i+5]),flush=True)
    except ValueError:
        print(repr(query),'no calculator match observed',flush=True)
subprocess.run(['/tmp/xcast-percent',''],stdout=subprocess.DEVNULL,check=True)
