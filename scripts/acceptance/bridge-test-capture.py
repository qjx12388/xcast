#!/usr/bin/env python3
"""Run complete Bridge test suites concurrently and retain each untruncated log."""

import argparse
import json
import os
import platform
import signal
import subprocess
import tempfile
import time
from pathlib import Path


def stop_group(process):
    try:
        os.killpg(process.pid, signal.SIGTERM)
    except ProcessLookupError:
        pass
    try:
        process.wait(timeout=2)
    except subprocess.TimeoutExpired:
        pass
    # A child may outlive npm even if npm has already exited.
    try:
        os.killpg(process.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    process.wait()


def main():
    def interrupt(_signum, _frame):
        raise KeyboardInterrupt

    signal.signal(signal.SIGTERM, interrupt)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rounds", type=int, default=1, choices=range(1, 11))
    parser.add_argument("--jobs", type=int, default=2, choices=range(1, 9))
    parser.add_argument("--timeout", type=float, default=120, help="seconds allowed per suite")
    args = parser.parse_args()
    if not 0 < args.timeout <= 3600:
        parser.error("--timeout must be greater than 0 and at most 3600 seconds")
    bridge = Path(__file__).resolve().parents[2] / "extensions" / "bridge"
    logs = Path(tempfile.mkdtemp(prefix="xcast-bridge-capture-"))
    print(f"Logs: {logs}", flush=True)
    results = []
    metadata = {"node": subprocess.check_output(["node", "--version"], text=True).strip(),
                "npm": subprocess.check_output(["npm", "--version"], text=True).strip(),
                "os": platform.platform(), "rounds": args.rounds, "jobs": args.jobs,
                "timeout_seconds": args.timeout}
    try:
        for round_no in range(1, args.rounds + 1):
            processes = []
            try:
                for job in range(1, args.jobs + 1):
                    name = f"round-{round_no}-job-{job}.log"
                    output = (logs / name).open("wb")
                    try:
                        process = subprocess.Popen(["npm", "test"], cwd=bridge, stdout=output, stderr=subprocess.STDOUT, start_new_session=True)
                    except BaseException:
                        output.close()
                        raise
                    processes.append((name, process, output, time.monotonic()))
                for name, process, output, started in processes:
                    timed_out = False
                    try:
                        code = process.wait(timeout=max(0, started + args.timeout - time.monotonic()))
                    except subprocess.TimeoutExpired:
                        timed_out = True
                        stop_group(process)
                        code = process.returncode
                    output.close()
                    results.append({"log": name, "exit_code": code, "timed_out": timed_out})
                    print(f"{name}: exit {code}" + (" (timeout)" if timed_out else ""), flush=True)
            finally:
                for _, process, output, _ in processes:
                    if process.poll() is None:
                        stop_group(process)
                    output.close()
            if any(result["exit_code"] != 0 or result["timed_out"] for result in results):
                break
    finally:
        (logs / "results.json").write_text(json.dumps({"environment": metadata, "results": results}, indent=2) + "\n")
    return int(any(result["exit_code"] != 0 or result["timed_out"] for result in results))


if __name__ == "__main__":
    raise SystemExit(main())
