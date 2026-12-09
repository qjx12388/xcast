#!/usr/bin/env node
import { connect } from 'node:net';
import { join } from 'node:path';
import { homedir } from 'node:os';

const MAX_FRAME_BYTES = 1_048_576;
const data = process.env.XCAST_DATA_DIR ?? join(homedir(), 'Library', 'Application Support', 'XCast');
const socket = connect(join(data, 'browser.sock'));
let browserBytes = Buffer.alloc(0);
let hostBytes = Buffer.alloc(0);

function parseJsonObject(raw) {
  let parsed;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return null;
  }
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
    return null;
  }
  return parsed;
}

process.stdin.on('data', chunk => {
  browserBytes = Buffer.concat([browserBytes, chunk]);
  while (browserBytes.length >= 4) {
    const length = browserBytes.readUInt32LE(0);
    if (length === 0 || length > MAX_FRAME_BYTES) process.exit(1);
    if (browserBytes.length < length + 4) break;
    const raw = browserBytes.subarray(4, length + 4).toString('utf8');
    browserBytes = browserBytes.subarray(length + 4);
    // Parse and re-serialize single-line JSON to prevent raw-newline frame smuggling
    // across auth/pair handshake and RPC messages on browser.sock.
    const parsed = parseJsonObject(raw);
    if (!parsed) process.exit(1);
    const line = Buffer.from(JSON.stringify(parsed) + '\n', 'utf8');
    if (line.length > MAX_FRAME_BYTES + 1) process.exit(1);
    socket.write(line);
  }
});

socket.on('data', chunk => {
  hostBytes = Buffer.concat([hostBytes, chunk]);
  if (hostBytes.length > MAX_FRAME_BYTES + 1) process.exit(1);
  let newline;
  while ((newline = hostBytes.indexOf(0x0a)) !== -1) {
    const raw = hostBytes.subarray(0, newline).toString('utf8').replace(/\r$/, '');
    hostBytes = hostBytes.subarray(newline + 1);
    const parsed = parseJsonObject(raw);
    if (!parsed) process.exit(1);
    const payload = Buffer.from(JSON.stringify(parsed), 'utf8');
    if (payload.length === 0 || payload.length > MAX_FRAME_BYTES) process.exit(1);
    const header = Buffer.alloc(4);
    header.writeUInt32LE(payload.length);
    process.stdout.write(header);
    process.stdout.write(payload);
  }
});
socket.on('error', () => process.exit(1));
socket.on('close', () => process.exit(0));
process.stdin.on('end', () => socket.end());
