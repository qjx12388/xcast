import subprocess
queries = ['$1 split 8', '$-1 split 8', '-$1 split 8', '$1.005 split 1', '$2.675 split 1', '0% of $-0.01', '20% off $-80', '25% of £60', '15% tip on £0.10', '25% of ¥100', '¥100 split 3', '100 JPY split 3', '£1 split 8', '15% tip on $0.10 split 2', '15% tip on $0.10 split 3', '5% tip on $0.10 split 2', '10+5% tip on $80', '(10+5)% tip on $80', '$60 split (1+2)', '$40+€20', '0% off $9007199254740993', '$9007199254740993 split 1', '25% off 1,200 USD', '25% off 60 EUR']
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
