import subprocess
queries = ['25% of $60', '25% of €60', '25% off $60', '25% off €60', '15% tip on $80', '15% tip on €80', '20% vat in $120', '20% vat in €120', '15% decrease from $80', '15% decrease from €80', '25% off $60 split 3', '15% tip on $80 split 3', '$60 split 3', '60 split 3', '$0.10 split 3', '$1 split 8', '15% tip on $0.10', '$60 split 2.5', '$60 split 0', '$60 split -3', '0% tip on $80', '-20% vat in $120', '25% OFF $1,200', '25% off 60 USD', '25% off ($40 + $20)']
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
