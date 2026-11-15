import subprocess
queries = ['12 inches in ft', '1 ft to ft', '1 inch to inch', '1 m to meter', '1 l to milliliter', 'avg(1,2,3)', 'avg(1)', 'avg(1h,30min)', 'pi*1e27-3141592653589793238462643383', 'pi*1e28-31415926535897932384626433832', 'sin(pi)', 'pi*1e15-3141592653589790', 'sum(-274C,0C)', '1 m to ft']
subprocess.run(["node", "docs/evidence/2026-11-15-r4-engine-reference/probe.cjs"], input="\n".join(queries)+"\n", text=True, check=True)
