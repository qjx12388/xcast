#!/usr/bin/env python3
"""Exercise the release gate against a local fake GitHub CLI."""
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
VERSION = '0.1.1'
NAMES = [f'XCast-{VERSION}-macos-arm64.zip', f'XCast-{VERSION}-macos-x64.zip',
         f'XCast-{VERSION}-windows-x86_64.zip', f'XCast-{VERSION}-linux-x86_64.tar.gz']

with tempfile.TemporaryDirectory(prefix='xcast-release-test-') as directory:
    base = Path(directory)
    staged, uploaded, bin_dir = (base / name for name in ('staged', 'uploaded', 'bin'))
    for path in (staged, uploaded, bin_dir):
        path.mkdir()
    for name in NAMES:
        (staged / name).write_bytes(name.encode())
    manifest = ''.join(f'{hashlib.sha256((staged / name).read_bytes()).hexdigest()}  {name}\n' for name in NAMES)
    (staged / 'SHA256SUMS').write_text(manifest)
    fake_gh = bin_dir / 'gh'
    fake_gh.write_text('''#!/usr/bin/env python3
import json, os, shutil, sys
from pathlib import Path
if os.environ.get('GH_FAIL') == sys.argv[2]:
    sys.exit(1)
if sys.argv[1:3] == ['release', 'view']:
    print(Path(os.environ['GH_INVENTORY']).read_text())
elif sys.argv[1:3] == ['release', 'download']:
    target = Path(sys.argv[sys.argv.index('--dir') + 1])
    for asset in Path(os.environ['GH_ASSETS']).iterdir():
        shutil.copyfile(asset, target / asset.name)
else:
    sys.exit(2)
''')
    fake_gh.chmod(0o755)
    env = dict(os.environ, PATH=f'{bin_dir}{os.pathsep}{os.environ.get("PATH", "")}',
               GH_INVENTORY=str(base / 'inventory.json'), GH_ASSETS=str(uploaded))

    def reset():
        for path in uploaded.iterdir():
            path.unlink()
        for path in staged.iterdir():
            shutil.copyfile(path, uploaded / path.name)
        inventory([*NAMES, 'SHA256SUMS'])

    def inventory(names, draft=True):
        (base / 'inventory.json').write_text(json.dumps({'isDraft': draft, 'assets': [{'name': n} for n in names]}))

    def check(label, succeeds=False, **extra_env):
        result = subprocess.run([sys.executable, str(ROOT / 'scripts/verify-release-assets.py'), VERSION, str(staged)],
                                env=dict(env, **extra_env), capture_output=True, text=True)
        if (result.returncode == 0) != succeeds:
            raise AssertionError(f'{label}: exit {result.returncode}: {result.stdout}{result.stderr}')
        print(f'PASS {label}')

    reset(); check('valid draft', True)
    reset(); inventory(NAMES); check('missing asset')
    reset(); inventory([*NAMES, 'SHA256SUMS', 'extra']); check('extra asset')
    reset(); inventory([*NAMES, 'SHA256SUMS', NAMES[0]]); check('duplicate asset')
    reset(); (uploaded / NAMES[0]).write_bytes(b'corrupt'); check('corrupt upload')
    reset(); (uploaded / 'SHA256SUMS').write_text(manifest + '\n'); check('altered uploaded manifest')
    reset(); (uploaded / NAMES[0]).unlink(); check('missing downloaded asset')
    reset(); (uploaded / 'extra').write_bytes(b'extra'); check('extra downloaded asset')
    reset(); inventory([*NAMES, 'SHA256SUMS'], draft=False); check('published release')
    reset(); check('failed view', GH_FAIL='view')
    reset(); check('failed download', GH_FAIL='download')
    reset(); (staged / 'SHA256SUMS').write_text('malformed\n'); check('malformed staged manifest')
    (staged / 'SHA256SUMS').write_text(manifest + manifest.splitlines(keepends=True)[0]); check('duplicate checksum')
    (staged / 'SHA256SUMS').write_text(manifest.replace(manifest[:64], '0' * 64, 1)); check('incorrect staged checksum')
