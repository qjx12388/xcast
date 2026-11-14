#!/usr/bin/env python3
"""Verify GitHub draft release assets against the staged release before publishing."""
import hashlib
import json
import re
import subprocess
import sys
import tempfile
from pathlib import Path


def digest(path):
    with path.open('rb') as source:
        return hashlib.file_digest(source, 'sha256').hexdigest()


def verify(version, staged):
    if not re.fullmatch(r'[0-9]+\.[0-9]+\.[0-9]+', version):
        raise ValueError('invalid release version')
    expected = {
        f'XCast-{version}-macos-arm64.zip', f'XCast-{version}-macos-x64.zip',
        f'XCast-{version}-windows-x86_64.zip', f'XCast-{version}-linux-x86_64.tar.gz',
    }
    inventory = expected | {'SHA256SUMS'}
    if {p.name for p in staged.iterdir()} != inventory:
        raise ValueError('staged asset inventory differs from expected release')
    lines = (staged / 'SHA256SUMS').read_text(encoding='utf-8').splitlines()
    checksums = {}
    for line in lines:
        match = re.fullmatch(r'([0-9a-f]{64})  (.+)', line)
        if not match or match[2] in checksums:
            raise ValueError('invalid or duplicate checksum entry')
        checksums[match[2]] = match[1]
    if checksums.keys() != expected:
        raise ValueError('checksum manifest inventory differs from expected release')
    for name, checksum in checksums.items():
        if digest(staged / name) != checksum:
            raise ValueError(f'staged checksum mismatch: {name}')

    release = json.loads(subprocess.check_output(
        ['gh', 'release', 'view', version, '--json', 'isDraft,assets'], text=True))
    names = [asset['name'] for asset in release['assets']]
    if release['isDraft'] is not True or len(names) != len(inventory) or set(names) != inventory:
        raise ValueError('GitHub release is not a draft or its asset inventory differs')
    with tempfile.TemporaryDirectory(prefix='xcast-release-verify-') as directory:
        downloaded = Path(directory)
        subprocess.run(['gh', 'release', 'download', version, '--dir', directory], check=True)
        if {p.name for p in downloaded.iterdir()} != inventory:
            raise ValueError('downloaded asset inventory differs from expected release')
        if (downloaded / 'SHA256SUMS').read_bytes() != (staged / 'SHA256SUMS').read_bytes():
            raise ValueError('uploaded checksum manifest differs from staged manifest')
        for name, checksum in checksums.items():
            if digest(downloaded / name) != checksum:
                raise ValueError(f'uploaded checksum mismatch: {name}')
    print('Verified GitHub draft inventory, checksum manifest, and uploaded artifact bytes.')


if __name__ == '__main__':
    if len(sys.argv) != 3:
        sys.exit('usage: verify-release-assets.py VERSION STAGED_DIRECTORY')
    try:
        verify(sys.argv[1], Path(sys.argv[2]))
    except (OSError, ValueError, KeyError, TypeError, subprocess.CalledProcessError) as error:
        sys.exit(f'draft verification failed: {error}')
