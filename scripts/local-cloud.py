#!/usr/bin/env python3
"""Start the local Docker cloud and save its non-secret desktop connection."""
import argparse
import json
import os
from pathlib import Path
import secrets
import subprocess
import tempfile
import time
import urllib.request

ROOT = Path(__file__).resolve().parents[1]


def create_once(path, content, mode):
    try:
        fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, mode)
    except FileExistsError:
        return False
    with os.fdopen(fd, 'w') as file:
        file.write(content)
    return True


def prepare(root):
    create_once(root / '.env', 'POSTGRES_PASSWORD=' + secrets.token_hex(32) + '\n', 0o600)
    directory = root / 'secrets'
    directory.mkdir(mode=0o700, exist_ok=True)
    # This is the helper-owned default secret directory, never a custom key parent.
    directory.chmod(0o700)
    create_once(directory / 'store-signing-key.hex', secrets.token_hex(32) + '\n', 0o444)


def run(*args):
    result = subprocess.run(args, cwd=ROOT, check=True, text=True, capture_output=True)
    return result.stdout.strip()


def self_test():
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        prepare(root)
        env = (root / '.env').read_bytes()
        key = (root / 'secrets/store-signing-key.hex').read_bytes()
        prepare(root)
        assert (root / '.env').read_bytes() == env
        assert (root / 'secrets/store-signing-key.hex').read_bytes() == key
        assert len(bytes.fromhex(key.decode())) == 32
        assert (root / '.env').stat().st_mode & 0o777 == 0o600
        assert (root / 'secrets').stat().st_mode & 0o777 == 0o700
        assert not create_once(root / '.env', 'overwrite', 0o600)
    print('PASS: idempotent setup, secret preservation, private settings')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--connect', action='store_true', help='save this connection for the desktop app')
    parser.add_argument('--self-test', action='store_true')
    args = parser.parse_args()
    if args.self_test:
        return self_test()
    prepare(ROOT)
    compose = ['docker', 'compose']
    # Keep Compose diagnostics visible; this command never deletes volumes or recreates keys.
    subprocess.run([*compose, 'up', '-d', '--build', '--wait', '--wait-timeout', '120'], cwd=ROOT, check=True)
    mapping = run(*compose, 'port', 'server', '8787')
    configured = json.loads(run(*compose, 'config', '--format', 'json'))
    api_port = int(configured['services']['server']['ports'][0]['published'])
    port = api_port or int(mapping.rsplit(':', 1)[1])
    url = f'http://127.0.0.1:{port}'
    for attempt in range(30):
        try:
            with urllib.request.urlopen(url + '/health', timeout=2) as response:
                assert response.status == 200
            break
        except (OSError, AssertionError):
            if attempt == 29:
                raise RuntimeError('Cloud health check failed') from None
            time.sleep(1)
    pin = run(*compose, 'exec', '-T', 'server', 'xcast-server', 'store-public-key')
    assert len(pin) == 64 and len(bytes.fromhex(pin)) == 32, 'invalid public key'
    connection = {'url': url, 'store_public_key': pin}
    output = ROOT / 'target/local-cloud-connection.json'
    output.parent.mkdir(exist_ok=True)
    output.write_text(json.dumps(connection, indent=2) + '\n')
    if args.connect:
        data = Path(os.environ.get('XCAST_DATA_DIR', str(Path.home() / 'Library/Application Support/XCast')))
        data.mkdir(parents=True, exist_ok=True)
        destination = data / 'cloud.json'
        temporary = data / ('.cloud-' + secrets.token_hex(8) + '.tmp')
        temporary.write_text(output.read_text())
        temporary.replace(destination)
    registry = run(*compose, 'exec', '-T', 'server', 'printenv', 'XCAST_OCI_PUBLIC_REGISTRY')
    print(json.dumps({'connection_file': str(output), 'connected': args.connect,
                      'url': url, 'registry': registry}, ensure_ascii=False))


if __name__ == '__main__':
    main()
