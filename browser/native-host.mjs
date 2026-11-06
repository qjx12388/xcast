#!/usr/bin/env node
import { connect } from 'node:net';
import { join } from 'node:path';
import { homedir } from 'node:os';

const data = process.env.XCAST_DATA_DIR ?? join(homedir(), 'Library', 'Application Support', 'XCast');
const socket = connect(join(data, 'browser.sock'));
let browserBytes = Buffer.alloc(0);
let hostBytes = '';

process.stdin.on('data', chunk => {
  browserBytes = Buffer.concat([browserBytes, chunk]);
  while (browserBytes.length >= 4) {
    const length = browserBytes.readUInt32LE(0);
    if (length > 1_048_576) process.exit(1);
    if (browserBytes.length < length + 4) break;
    socket.write(browserBytes.subarray(4, length + 4).toString('utf8') + '\n');
    browserBytes = browserBytes.subarray(length + 4);
  }
});

socket.on('data', chunk => {
  hostBytes += chunk.toString('utf8');
  if (hostBytes.length > 1_048_576) process.exit(1);
  let newline;
  while ((newline = hostBytes.indexOf('\n')) !== -1) {
    const payload = Buffer.from(hostBytes.slice(0, newline));
    hostBytes = hostBytes.slice(newline + 1);
    const header = Buffer.alloc(4);
    header.writeUInt32LE(payload.length);
    process.stdout.write(header);
    process.stdout.write(payload);
  }
});
socket.on('error', () => process.exit(1));
socket.on('close', () => process.exit(0));
process.stdin.on('end', () => socket.end());
