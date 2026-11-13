// A live worker that exposes its PID so tests can verify process cleanup.
process.stdout.write(`${JSON.stringify({ type: 'ready', pid: process.pid })}\n`);
process.stdin.resume();
