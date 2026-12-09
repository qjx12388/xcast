import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, rm } from 'node:fs/promises';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

function encodeNativeFrame(value) {
  const payload = Buffer.from(typeof value === 'string' ? value : JSON.stringify(value), 'utf8');
  const header = Buffer.alloc(4);
  header.writeUInt32LE(payload.length);
  return Buffer.concat([header, payload]);
}

async function readNativeFrame(stdout) {
  let buf = Buffer.alloc(0);
  while (buf.length < 4 || buf.length < buf.readUInt32LE(0) + 4) {
    const [chunk] = await once(stdout, 'data', { signal: AbortSignal.timeout(5000) });
    buf = Buffer.concat([buf, chunk]);
  }
  const len = buf.readUInt32LE(0);
  return JSON.parse(buf.subarray(4, 4 + len).toString('utf8'));
}

async function readSocketLine(socket) {
  let buf = Buffer.alloc(0);
  while (!buf.includes(0x0a)) {
    const [chunk] = await once(socket, 'data', { signal: AbortSignal.timeout(5000) });
    buf = Buffer.concat([buf, chunk]);
  }
  const idx = buf.indexOf(0x0a);
  return JSON.parse(buf.subarray(0, idx).toString('utf8'));
}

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

test('native host relays pairing handshake messages and blocks newline frame smuggling', { skip: process.platform === 'win32' }, async () => {
  const dir = await mkdtemp(join(tmpdir(), 'xcast-native-host-pair-'));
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

    // Host -> Browser: auth_required
    const authReqPromise = readNativeFrame(child.stdout);
    socket.write(JSON.stringify({ type: 'auth_required', protocol: 2 }) + '\n');
    assert.deepEqual(await authReqPromise, { type: 'auth_required', protocol: 2 });

    // Browser -> Host: pair code
    const pairReadPromise = readSocketLine(socket);
    child.stdin.write(encodeNativeFrame({ type: 'pair', code: '482910', label: 'Chrome' }));
    assert.deepEqual(await pairReadPromise, { type: 'pair', code: '482910', label: 'Chrome' });

    // Host -> Browser: pair_result with token and blockedWebsites
    const pairResPromise = readNativeFrame(child.stdout);
    socket.write(JSON.stringify({
      type: 'pair_result',
      ok: true,
      clientId: 'cid-1',
      token: 'secret-paired-token-value',
      blockedWebsites: ['bank.com'],
    }) + '\n');
    assert.deepEqual(await pairResPromise, {
      type: 'pair_result',
      ok: true,
      clientId: 'cid-1',
      token: 'secret-paired-token-value',
      blockedWebsites: ['bank.com'],
    });

    // Browser -> Host: raw newline smuggling inside invalid JSON frame must exit process without forwarding
    const exited = once(child, 'exit', { signal: AbortSignal.timeout(5000) });
    child.stdin.write(encodeNativeFrame('{"type":"auth"}\n{"type":"pair","code":"000000"}'));
    const [exitCode] = await exited;
    assert.equal(exitCode, 1);
    socket.destroy();
  } finally {
    child?.kill();
    server.close();
    await rm(dir, { recursive: true, force: true });
  }
});
