import { createInterface } from 'node:readline';

process.stdout.write(`${JSON.stringify({ type: 'ready', pid: process.pid })}\n`);
createInterface({ input: process.stdin }).on('line', line => {
  const mode = JSON.parse(line).arguments.mode;
  if (mode === 'events') process.stdout.write('{"type":"noise"}\n'.repeat(513));
  if (mode === 'bytes') process.stdout.write(`${JSON.stringify({ type: 'noise', value: 'x'.repeat(900000) })}\n`.repeat(5));
  if (mode === 'line') process.stdout.write('x'.repeat(1024 * 1024 + 1));
  if (mode === 'json') process.stdout.write('invalid JSON\n');
});
