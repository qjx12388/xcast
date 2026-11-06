import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import React from './node_modules/react/index.js';
import { Detail, ViewSession, configureRuntime, handleHostResult } from './sdk.mjs';
import { useStreamJSON } from './stream-json.mjs';

async function until(predicate) {
  for (let i = 0; i < 300 && !predicate(); i++) await new Promise(resolve => setTimeout(resolve, 5));
  assert.ok(predicate(), 'expected stream JSON hook update');
}
function reply(call, body, status = 200) {
  handleHostResult({ type: 'host_result', call_id: call.call_id, ok: true,
    value: { status, statusText: status === 200 ? 'OK' : 'Bad Request', url: call.payload.url,
      headers: [['content-type', 'application/json']], body: Buffer.from(body).toString('base64') } });
}
async function isolated(run) {
  const directory = await mkdtemp(join(tmpdir(), 'xcast-stream-json-'));
  const old = process.env.XCAST_DATA_DIR; process.env.XCAST_DATA_DIR = directory;
  const calls = [];
  configureRuntime({ root: join(directory, 'extension'), command: { name: 'stream-json' }, send: call => calls.push(call) });
  try { await run(calls); } finally {
    if (old === undefined) delete process.env.XCAST_DATA_DIR; else process.env.XCAST_DATA_DIR = old;
    await rm(directory, { recursive: true, force: true });
  }
}

test('useStreamJSON transforms, filters and paginates while caching only first page', () => isolated(async calls => {
  let hook;
  const callbacks = [];
  const session = new ViewSession(() => {
    hook = useStreamJSON('https://example.com/items', { pageSize: 2,
      transform: item => ({ ...item, label: item.name.toUpperCase() }), filter: item => item.id !== 2,
      onData: (data, pagination) => callbacks.push({ data, pagination }) });
    return React.createElement(Detail, { markdown: JSON.stringify(hook.data) });
  }, {}, () => {});
  try {
    await session.start(); await until(() => calls.length === 1);
    reply(calls[0], JSON.stringify([{ id: 1, name: 'a' }, { id: 2, name: 'b' }, { id: 3, name: 'c' }, { id: 4, name: 'd' }]));
    await until(() => !hook.isLoading && hook.data?.length === 2);
    assert.equal(hook.error, undefined);
    assert.deepEqual(hook.data.map(item => item.label), ['A', 'C']);
    assert.deepEqual(callbacks[0].data.map(item => item.label), ['A', 'C']);
    assert.deepEqual(callbacks[0].pagination, { page: 0, lastItem: undefined, cursor: undefined });
    await hook.pagination.onLoadMore();
    await until(() => callbacks.length === 2);
    assert.deepEqual(callbacks[1].data.map(item => item.label), ['D']);
    assert.deepEqual(callbacks[1].pagination, { page: 1, lastItem: { id: 3, name: 'c', label: 'C' }, cursor: undefined });
  } finally { session.stop(); }
}));

test('useStreamJSON dataPath, transform/filter and pagination expose List pagination', () => isolated(async calls => {
  let hook;
  const session = new ViewSession(() => {
    hook = useStreamJSON('https://example.com/items', { pageSize: 2, dataPath: 'items',
      transform: item => ({ name: item.name.toUpperCase() }), filter: item => item.name !== 'B' });
    return React.createElement(Detail, { markdown: JSON.stringify(hook.data) });
  }, {}, () => {});
  try {
    await session.start(); await until(() => calls.length === 1);
    reply(calls[0], JSON.stringify({ items: [{ name: 'a' }, { name: 'B' }, { name: 'c' }, { name: 'd' }] }));
    await until(() => !hook.isLoading && hook.data.length === 2 && hook.pagination.hasMore);
    await hook.pagination.onLoadMore();
    await until(() => hook.data.length === 3 && !hook.pagination.hasMore);
    assert.deepEqual(hook.data.map(item => item.name), ['A', 'C', 'D']);
  } finally { session.stop(); }
}));

test('useStreamJSON supports file URLs and execute gating', async () => {
  const directory = await mkdtemp(join(tmpdir(), 'xcast-stream-file-'));
  const file = join(directory, 'items.json'); await writeFile(file, '[{"id":1},{"id":2}]');
  let hook, setExecute;
  configureRuntime({ root: join(directory, 'extension'), command: { name: 'stream-file' }, send: () => {} });
  const session = new ViewSession(() => {
    const [execute, set] = React.useState(false); setExecute = set;
    hook = useStreamJSON(new URL(`file://${file}`), { execute, pageSize: 1 });
    return React.createElement(Detail, { markdown: JSON.stringify(hook.data) });
  }, {}, () => {});
  try {
    await session.start(); assert.equal(hook.isLoading, false);
    await React.act(async () => setExecute(true));
    await until(() => !hook.isLoading && hook.data.length === 1);
    assert.equal(hook.pagination.hasMore, true);
  } finally { session.stop(); await rm(directory, { recursive: true, force: true }); }
});

test('useStreamJSON emits completed array items before the HTTP stream closes', () => isolated(async calls => {
  let hook;
  const session = new ViewSession(() => {
    hook = useStreamJSON('https://example.com/stream', { pageSize: 1 });
    return React.createElement(Detail, { markdown: JSON.stringify(hook.data) });
  }, {}, () => {});
  try {
    await session.start(); await until(() => calls.length === 1);
    const call = calls[0];
    handleHostResult({ type: 'host_result', call_id: call.call_id, ok: true,
      value: { status: 200, statusText: 'OK', url: call.payload.url,
        headers: [['content-type', 'application/json']],
        bodyChunks: [Buffer.from('[{"id":1},').toString('base64'), Buffer.from('{"id":2}]').toString('base64')] } });
    await until(() => hook.data?.[0]?.id === 1);
    await until(() => !hook.isLoading && hook.data.length === 1);
    assert.equal(hook.pagination.hasMore, true);
    await hook.pagination.onLoadMore();
    await until(() => hook.data.length === 2);
    assert.deepEqual(hook.data.map(item => item.id), [1, 2]);
  } finally { session.stop(); }
}));

test('RegExp dataPath locates and streams a nested array', () => isolated(async calls => {
  let hook;
  const session = new ViewSession(() => {
    hook = useStreamJSON('https://example.com/regex', { dataPath: /payload\.items/g, pageSize: 1 });
    return React.createElement(Detail, { markdown: JSON.stringify(hook.data) });
  }, {}, () => {});
  try {
    await session.start(); await until(() => calls.length === 1);
    const call = calls[0];
    handleHostResult({ type: 'host_result', call_id: call.call_id, ok: true,
      value: { status: 200, statusText: 'OK', url: call.payload.url,
        headers: [['content-type', 'application/json']],
        bodyChunks: [Buffer.from('{"payload":{"items":[{"id":1},').toString('base64'), Buffer.from('{"id":2}]}}').toString('base64')] } });
    await until(() => !hook.isLoading && hook.data?.[0]?.id === 1);
    assert.equal(hook.pagination.hasMore, true);
    await hook.pagination.onLoadMore(); await until(() => hook.data.length === 2);
  } finally { session.stop(); }
}));

test('useStreamJSON reports malformed JSON only after stream closes', () => isolated(async calls => {
  let hook;
  const session = new ViewSession(() => {
    hook = useStreamJSON('https://example.com/bad');
    return React.createElement(Detail, { markdown: String(hook.error?.message ?? '') });
  }, {}, () => {});
  try {
    await session.start(); await until(() => calls.length === 1);
    const call = calls[0];
    handleHostResult({ type: 'host_result', call_id: call.call_id, ok: true,
      value: { status: 200, statusText: 'OK', url: call.payload.url,
        headers: [['content-type', 'application/json']], bodyChunks: [Buffer.from('[{"id":1},').toString('base64'), Buffer.from('{oops]').toString('base64')] } });
    await until(() => !hook.isLoading && !!hook.error);
    assert.match(hook.error.message, /Unexpected|JSON/);
  } finally { session.stop(); }
}));

test('string dataPath matches the complete nested path, not a same-named sibling', () => isolated(async calls => {
  let hook;
  const session = new ViewSession(() => {
    hook = useStreamJSON('https://example.com/nested', { dataPath: 'a.items' });
    return React.createElement(Detail, { markdown: JSON.stringify(hook.data) });
  }, {}, () => {});
  try {
    await session.start(); await until(() => calls.length === 1);
    reply(calls[0], JSON.stringify({ a: { items: [{ id: 'a' }] }, b: { items: [{ id: 'b' }] } }));
    await until(() => !hook.isLoading);
    assert.deepEqual(hook.data, [{ id: 'a' }]);
  } finally { session.stop(); }
}));

test('nested arrays reject truncated JSON and trailing garbage at EOF', () => isolated(async calls => {
  let hook;
  const session = new ViewSession(() => {
    hook = useStreamJSON('https://example.com/invalid', { dataPath: 'a.items' });
    return React.createElement(Detail, { markdown: String(hook.error?.message ?? '') });
  }, {}, () => {});
  try {
    await session.start(); await until(() => calls.length === 1);
    reply(calls[0], '{"a":{"items":[1]}false');
    await until(() => !hook.isLoading && !!hook.error);
    assert.match(hook.error.message, /JSON|trailing|unexpected/i);
  } finally { session.stop(); }
}));

test('a nested array emits its first item before the HTTP body closes', () => isolated(async calls => {
  let hook;
  const session = new ViewSession(() => {
    hook = useStreamJSON('https://example.com/early', { dataPath: 'payload.items', pageSize: 1 });
    return React.createElement(Detail, { markdown: JSON.stringify(hook.data) });
  }, {}, () => {});
  try {
    await session.start(); await until(() => calls.length === 1);
    const call = calls[0];
    const headers = { kind: 'headers', status: 200, statusText: 'OK', url: call.payload.url,
      headers: [['content-type', 'application/json']] };
    handleHostResult({ type: 'host_chunk', call_id: call.call_id, value: headers });
    handleHostResult({ type: 'host_chunk', call_id: call.call_id, value: {
      kind: 'data', body: Buffer.from('{"payload":{"items":[{"id":1},').toString('base64') } });
    await until(() => hook.data?.[0]?.id === 1);
    assert.equal(hook.data[0].id, 1);
    handleHostResult({ type: 'host_chunk', call_id: call.call_id, value: {
      kind: 'data', body: Buffer.from('{"id":2}]}}').toString('base64') } });
    handleHostResult({ type: 'host_chunk', call_id: call.call_id, value: { kind: 'end' } });
    handleHostResult({ type: 'host_result', call_id: call.call_id, ok: true, value: null });
  } finally { session.stop(); }
}));
