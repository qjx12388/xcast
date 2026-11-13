import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest


CAPTURE = Path(__file__).with_name("bridge-test-capture.py")


class CaptureTest(unittest.TestCase):
    def test_timeout_captures_output_and_kills_process_group(self):
        with tempfile.TemporaryDirectory() as directory:
            npm = Path(directory) / "npm"
            npm.write_text(f'''#!{sys.executable}
import signal, subprocess, sys, time
if sys.argv[1:] == ["--version"]:
    print("fixture")
    sys.exit(0)
signal.signal(signal.SIGTERM, signal.SIG_IGN)
child = subprocess.Popen([sys.executable, "-c", "import signal,time; signal.signal(signal.SIGTERM, signal.SIG_IGN); time.sleep(60)"])
print("child", child.pid, flush=True)
time.sleep(60)
''')
            npm.chmod(0o755)
            env = {**os.environ, "PATH": directory + os.pathsep + os.environ["PATH"]}
            run = subprocess.run([sys.executable, str(CAPTURE), "--jobs", "1", "--timeout", "1"],
                                 env=env, text=True, capture_output=True, timeout=10)
            self.assertEqual(run.returncode, 1, run.stderr)
            logs = Path(run.stdout.splitlines()[0].removeprefix("Logs: "))
            result = json.loads((logs / "results.json").read_text())["results"][0]
            self.assertTrue(result["timed_out"])
            pid = int((logs / result["log"]).read_text().strip().split()[1])
            for _ in range(50):
                try:
                    os.kill(pid, 0)
                except ProcessLookupError:
                    break
                time.sleep(0.1)
            else:
                self.fail(f"child process {pid} survived timeout")


if __name__ == "__main__":
    unittest.main()
