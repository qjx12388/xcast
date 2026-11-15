import subprocess
queries = ['0x2^0.5*100000000000000', '0x2^0.5-1.4142135623731', '(0x2^0.5)*1000000000000000', '0x10^0.1', '(0x10^0.1)*100000000000000', '0x0^-0.5']
subprocess.run(["node", "docs/evidence/2026-11-15-r4-engine-reference/probe.cjs"], input="\n".join(queries)+"\n", text=True, check=True)
