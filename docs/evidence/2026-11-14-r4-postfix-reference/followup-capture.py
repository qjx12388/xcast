import subprocess
queries = ['100+10%2', '10 % -3', '10%+2%', '10%*2+3', '(10%)*1', '(10%)+2', '200+10% of 2+3', '(200+10)% of 80', '200+10% off 80', '200+10% tip on 80', '200+10% vat in 80', '200+10% decrease from 80', '10+5% tip on 80', '2*10% of 60', '(2*10)% of 60', '2*10% off 60', '(2*10)% off 60', '2*10% vat in 60', '2*10% decrease from 60', '200+10%/2', '200/10%', '200+10%*2%', '10%%', '200+(10%*2)', '200+10%+10%']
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
