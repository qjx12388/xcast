from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import json
import os
import subprocess
import time

out = Path(__file__).resolve().parent
os.chdir(out.parents[2])
results = []
def run(name, command, timeout=180):
    start = time.monotonic()
    with (out / (name + '.log')).open('w') as log:
        completed = subprocess.run(command, stdout=log, stderr=subprocess.STDOUT, timeout=timeout)
    text = (out / (name + '.log')).read_text()
    result = dict(name=name, command=command, exit_code=completed.returncode,
                  elapsed_seconds=round(time.monotonic()-start, 3),
                  test_summaries=[line for line in text.splitlines() if line.startswith('test result:')])
    print(json.dumps(result), flush=True)
    return result

for name, command in [
    ('sparkle-cache', ['python3','scripts/acceptance/test-sparkle-cache.py']),
    ('shell-syntax', ['bash','-n','scripts/sparkle.sh']),
    ('bundle-shell-syntax', ['bash','-n','scripts/bundle-macos.sh']),
    ('build-desktop', ['cargo','build','-p','xcast-desktop']),
    ('oauth', ['cargo','test','-p','xcast-desktop','oauth::tests::']),
    ('catalog-budget', ['cargo','test','-p','xcast-desktop','container_runtime::tests::verify_respects_total_budget']),
    ('workspace', ['cargo','test','--workspace']),
]:
    results.append(run(name, command))
    (out / 'results.json').write_text(json.dumps(results, indent=2)+'\n')
    if results[-1]['exit_code']:
        raise SystemExit(1)

for burst in range(1,6):
    with ThreadPoolExecutor(max_workers=3) as pool:
        futures = [pool.submit(run, f'concurrent-{burst}-{worker}', ['cargo','test','--workspace']) for worker in range(1,4)]
        results.extend(future.result() for future in futures)
    (out / 'results.json').write_text(json.dumps(results, indent=2)+'\n')
raise SystemExit(any(row['exit_code'] for row in results))
