#!/usr/bin/env python3
"""Offline checks of the actual Sparkle downloader with a pinned fixture archive."""
import concurrent.futures
import hashlib
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile


def main():
    source = Path(__file__).resolve().parents[1] / 'sparkle.sh'
    with tempfile.TemporaryDirectory(prefix='xcast-sparkle-test-') as temp:
        root = Path(temp)
        (root / 'scripts').mkdir()
        (root / 'target/sparkle-2.10.1/Sparkle.framework').mkdir(parents=True)
        (root / 'target/sparkle-2.10.1/Sparkle.framework/Sparkle').write_text('poison')
        fixture = root / 'fixture'
        (fixture / 'Sparkle.framework').mkdir(parents=True)
        (fixture / 'Sparkle.framework/Sparkle').write_text('verified fixture')
        archive = root / 'fixture.tar.xz'
        with tarfile.open(archive, 'w:xz') as tar:
            tar.add(fixture / 'Sparkle.framework', arcname='Sparkle.framework')
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        script = root / 'scripts/sparkle.sh'
        # Only the offline test copy substitutes the pinned upstream digest.
        script.write_text(source.read_text().replace(
            '1a856d2a9edb8e628de88121d7be04cf0e2167f8641650b78fca00b14244cf27', digest))
        fake_bin = root / 'bin'
        fake_bin.mkdir()
        curl = fake_bin / 'curl'
        curl.write_text('#!/bin/bash\nset -eu\nwhile [[ "$1" != -o ]]; do shift; done\n'
                        'cp "$FIXTURE_ARCHIVE" "$2"\necho download >> "$DOWNLOAD_LOG"\n')
        curl.chmod(0o755)
        env = dict(os.environ, PATH=f'{fake_bin}:{os.environ["PATH"]}',
                   FIXTURE_ARCHIVE=str(archive), DOWNLOAD_LOG=str(root / 'downloads'))

        def run(ok=True):
            result = subprocess.run(['bash', str(script)], env=env, text=True, capture_output=True)
            assert (result.returncode == 0) == ok, result.stderr
            if ok:
                path = Path(result.stdout.strip())
                assert (path / 'Sparkle.framework/Sparkle').read_text() == 'verified fixture', 'poisoned extracted cache reused'
                return path
            assert not result.stdout.strip(), 'failed verification returned a usable path'

        first = run()
        (first / 'Sparkle.framework/Sparkle').write_text('tampered extraction')
        second = run()
        assert first != second
        assert (root / 'downloads').read_text().splitlines() == ['download']
        with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
            paths = list(pool.map(lambda _: run(), range(4)))
        assert len(set(paths + [first, second])) == 6, 'concurrent extractions shared a directory'
        cached = root / 'target/Sparkle-2.10.1.tar.xz'
        before = set((root / 'target').glob('.sparkle.*'))
        cached.write_bytes(b'corrupt archive')
        run(ok=False)
        assert set((root / 'target').glob('.sparkle.*')) == before, 'failed extraction leaked staging files'
        cached.unlink()
        archive.write_bytes(b'wrong download')
        run(ok=False)
        assert not cached.exists(), 'invalid download was cached'
        assert set((root / 'target').glob('.sparkle.*')) == before
        # A cold cache may receive simultaneous publishers, each with verified bytes.
        with tarfile.open(archive, 'w:xz') as tar:
            tar.add(fixture / 'Sparkle.framework', arcname='Sparkle.framework')
        unrelated = root / 'unrelated'
        cached.symlink_to(unrelated)
        run()
        assert not cached.is_symlink() and not unrelated.exists(), 'cache publication followed a symlink'
        cached.unlink()
        with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
            list(pool.map(lambda _: run(), range(4)))
        assert hashlib.sha256(cached.read_bytes()).hexdigest() == digest
    print('Sparkle cache checks passed: poison, reuse, isolated concurrency, corrupt cache/download, cleanup')


if __name__ == '__main__':
    main()
