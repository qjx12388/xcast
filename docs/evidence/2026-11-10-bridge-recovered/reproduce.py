#!/usr/bin/env python3
"""Replay the recovered historical test without changing the working source."""
from pathlib import Path
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
BRIDGE = HERE.parents[2] / "extensions/bridge"
CURRENT = """    await session.field('files', [{ base64: 'L3RtcC//' }]);
    await session.focus('other');
    events.length = 0;
    await session.focus('files');"""
HISTORICAL = """    await session.field('files', [{ base64: 'L3RtcC//' }]);
    await session.focus('files');"""


def main():
    source = (BRIDGE / "worker.test.mjs").read_text()
    assert source.count(CURRENT) == 1, "FilePicker test changed; recheck the replay"
    for name, text, expected_exit in (
        ("historical", source.replace(CURRENT, HISTORICAL), 1),
        ("current", source, 0),
    ):
        with tempfile.NamedTemporaryFile(mode="w", prefix=".focus-replay-",
                                         suffix=".mjs", dir=BRIDGE, delete=False) as f:
            f.write(text)
            path = Path(f.name)
        try:
            result = subprocess.run(
                ["node", "--test", "--test-name-pattern=FilePicker focus and blur", str(path)],
                capture_output=True, text=True, timeout=20,
            )
        finally:
            path.unlink()
        output = result.stdout + result.stderr
        (HERE / f"{name}-repro.log").write_text(output)
        assert result.returncode == expected_exit, output
        if name == "historical":
            assert "value: []" in output and "Buffer(6)" in output, output
        print(f"{name}: expected exit {expected_exit}; observed {result.returncode}")


if __name__ == "__main__":
    main()
