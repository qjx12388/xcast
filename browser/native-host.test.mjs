import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, rm } from 'node:fs/promises';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

test('native host preserves UTF-8 split across socket chunks in both directions', { skip: process.platform === 'win32' }, async () => {
  const dir = await mkdtemp(join(tmpdir(), 'xcast-native-host-'));
  const server = createServer();
  let child;
  try {
    server.listen(join(dir, 'browser.sock'));
    await once(server, 'listening');
    const connection = once(server, 'connection');
    child = spawn(process.execPath, [fileURLToPath(new URL('./native-host.mjs', import.meta.url))], {
      env: { ...process.env, XCAST_DATA_DIR: dir },
      stdio: ['pipe', 'pipe', 'pipe'],
    });
    const [socket] = await connection;
    const request = { id: '1', method: 'get_content_batch', options: { requests: [{ format: 'text', cssSelector: '.café' }] } };
    const bytes = Buffer.from(JSON.stringify(request) + '\n');
    const split = bytes.indexOf(Buffer.from('é')) + 1;
    const received = once(child.stdout, 'data', { signal: AbortSignal.timeout(5000) });
    socket.write(bytes.subarray(0, split));
    await new Promise(resolve => setTimeout(resolve, 100));
    socket.write(bytes.subarray(split));
    let [frame] = await received;
    while (frame.length < 4 || frame.length < frame.readUInt32LE(0) + 4) {
      const [chunk] = await once(child.stdout, 'data', { signal: AbortSignal.timeout(5000) });
      frame = Buffer.concat([frame, chunk]);
    }
    assert.deepEqual(JSON.parse(frame.subarray(4).toString()), request);

    const response = Buffer.from(JSON.stringify({ id: '1', ok: true, value: ['café'] }));
    const header = Buffer.alloc(4);
    header.writeUInt32LE(response.length);
    const forwarded = once(socket, 'data', { signal: AbortSignal.timeout(5000) });
    const responseSplit = response.indexOf(Buffer.from('é')) + 1;
    child.stdin.write(Buffer.concat([header, response.subarray(0, responseSplit)]));
    await new Promise(resolve => setTimeout(resolve, 100));
    child.stdin.write(response.subarray(responseSplit));
    let [line] = await forwarded;
    while (!line.includes(0x0a)) {
      const [chunk] = await once(socket, 'data', { signal: AbortSignal.timeout(5000) });
      line = Buffer.concat([line, chunk]);
    }
    assert.deepEqual(JSON.parse(line.toString()), { id: '1', ok: true, value: ['café'] });
    socket.destroy();
  } finally {
    child?.kill();
    server.close();
    await rm(dir, { recursive: true, force: true });
  }
});
