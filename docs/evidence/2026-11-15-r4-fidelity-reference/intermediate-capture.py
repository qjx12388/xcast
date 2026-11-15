import subprocess
queries = ['(0xFFFFFFFFFFFFFFFFFFFFFFFF+1)-1', '(0xFFFFFFFFFFFFFFFFFFFFFFFF+1)/2', '(0x1<<96)-1', '(0x1<<96)&0xFF', '(0x1<<96)>>1', '0xFFFFFFFFFFFFFFFFFFFFFFFF+0.4', '0xFFFFFFFFFFFFFFFFFFFFFFFF+0.5', '0xFFFFFFFFFFFFFFFFFFFFFFFF*2/2', '0x1000000000000000000000000-1']
subprocess.run(["node", "docs/evidence/2026-11-15-r4-engine-reference/probe.cjs"], input="\n".join(queries)+"\n", text=True, check=True)
