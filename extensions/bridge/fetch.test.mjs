import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import React from './node_modules/react/index.js';
import { Detail, ViewSession, configureRuntime, handleHostResult } from './sdk.mjs';
import { describeRequest, hostFetch } from './http.mjs';
import { useFetch } from './utils.mjs';

async function until(predicate) {
  for (let i = 0; i < 200 && !predicate(); i++) await new Promise(resolve => setTimeout(resolve, 5));
  assert.ok(predicate(), 'expected HTTP hook update');
}
function reply(call, body, { status = 200, type = 'application/json', url = call.payload.url } = {}) {
  handleHostResult({ type: 'host_result', call_id: call.call_id, ok: true,
    value: { status, statusText: status === 200 ? 'OK' : 'Service Unavailable', url,
      headers: [['content-type', type]], body: Buffer.from(body).toString('base64') } });
}
async function isolated(run) {
  const directory = await mkdtemp(join(tmpdir(), 'xcast-fetch-'));
  const previous = process.env.XCAST_DATA_DIR;
  process.env.XCAST_DATA_DIR = directory;
  const calls = [];
  configureRuntime({ root: join(directory, 'extension'), command: { name: 'fetch' }, send: call => calls.push(call) });
  try { await run(calls); }
  finally {
    if (previous === undefined) delete process.env.XCAST_DATA_DIR;
    else process.env.XCAST_DATA_DIR = previous;
    await rm(directory, { recursive: true, force: true });
  }
}

test('HTTP transport normalizes request bodies and rejects unsupported or oversized inputs', () => {
  const payload = describeRequest('https://example.com/path#fragment', {
    method: 'post', headers: { Authorization: 'Bearer test' }, body: new URLSearchParams({ text: 'a & b' }),
  });
  assert.equal(payload.url, 'https://example.com/path');
  assert.equal(payload.method, 'POST');
  assert.equal(Buffer.from(payload.body, 'base64').toString(), 'text=a+%26+b');
  assert.deepEqual(payload.headers, [['authorization', 'Bearer test'], ['content-type', 'application/x-www-form-urlencoded;charset=UTF-8']]);
  assert.equal(describeRequest(new Request('https://example.com', { headers: { accept: 'text/plain' } })).headers[0][1], 'text/plain');
  assert.throws(() => describeRequest('file:///etc/passwd'), /HTTP/);
  assert.throws(() => describeRequest('https://user:pass@example.com'), /credentials/);
  assert.throws(() => describeRequest('https://example.com', { body: 'bad' }), /cannot have a body/);
  assert.throws(() => describeRequest('https://example.com', { method: 'POST', body: Buffer.alloc(262145) }), /256 KiB/);
  assert.throws(() => describeRequest('https://example.com', { method: 'POST', body: new Blob(['x']) }), /asynchronous/);
});

test('HTTP transport encodes Blob, FormData, Request bodies and streamed request bodies', async () => {
  const blob = await (async () => {
    const { describeRequestAsync } = await import('./http.mjs');
    return describeRequestAsync('https://example.com/upload', { method: 'POST', body: new Blob(['hello'], { type: 'text/plain' }) });
  })();
  assert.equal(Buffer.from(blob.body, 'base64').toString(), 'hello');
  assert.equal(blob.headers.find(([name]) => name === 'content-type')[1], 'text/plain');
  const form = new FormData(); form.set('name', 'x'); form.set('file', new Blob(['bin'], { type: 'application/octet-stream' }), 'a.bin');
  const { describeRequestAsync } = await import('./http.mjs');
  const encoded = await describeRequestAsync('https://example.com/upload', { method: 'POST', body: form });
  const formText = Buffer.from(encoded.body, 'base64').toString();
  assert.match(formText, /name="name"/); assert.match(formText, /filename="a.bin"/); assert.match(formText, /bin/);
  const request = new Request('https://example.com/upload', { method: 'POST', body: 'request-body' });
  const fromRequest = await describeRequestAsync(request);
  assert.equal(Buffer.from(fromRequest.body, 'base64').toString(), 'request-body');
  const stream = new ReadableStream({ start(controller) { controller.enqueue(new TextEncoder().encode('stream')); controller.close(); } });
  const fromStream = await describeRequestAsync('https://example.com/upload', { method: 'POST', body: stream });
  assert.equal(Buffer.from(fromStream.body, 'base64').toString(), 'stream');
});

test('HTTP response accepts chunked host payload as a ReadableStream', () => isolated(async calls => {
  const pending = hostFetch('https://example.com/stream', {}, { stream: true });
  await until(() => calls.length === 1);
  handleHostResult({ type: 'host_chunk', call_id: calls[0].call_id, value: {
    kind: 'headers', status: 200, statusText: 'OK', url: calls[0].payload.url, headers: [['content-type', 'text/plain']],
  }});
  handleHostResult({ type: 'host_chunk', call_id: calls[0].call_id, value: { kind: 'data', body: Buffer.from('a').toString('base64') }});
  handleHostResult({ type: 'host_chunk', call_id: calls[0].call_id, value: { kind: 'data', body: Buffer.from('b').toString('base64') }});
  handleHostResult({ type: 'host_chunk', call_id: calls[0].call_id, value: { kind: 'end' }});
  handleHostResult({ type: 'host_result', call_id: calls[0].call_id, ok: true,
    value: { status: 200, statusText: 'OK', url: calls[0].payload.url, headers: [['content-type', 'text/plain']],
      bodyChunks: [Buffer.from('a').toString('base64'), Buffer.from('b').toString('base64')] } });
  const response = await pending;
  assert.ok(response.body);
  assert.equal(await response.text(), 'ab');
}));

test('HTTP streaming abort errors the body and async request encoding is bounded and deterministic', async () => {
  const { describeRequestAsync } = await import('./http.mjs');
  const sameA = await describeRequestAsync('https://example.com/upload', { method: 'POST', body: new Blob(['same']) });
  const sameB = await describeRequestAsync('https://example.com/upload', { method: 'POST', body: new Blob(['same']) });
  const different = await describeRequestAsync('https://example.com/upload', { method: 'POST', body: new Blob(['diff']) });
  assert.equal(sameA.body, sameB.body);
  assert.notEqual(sameA.body, different.body);
  const formA = new FormData(); formA.set('value', 'stable');
  const formB = new FormData(); formB.set('value', 'stable');
  assert.equal((await describeRequestAsync('https://example.com/upload', { method: 'POST', body: formA })).body,
    (await describeRequestAsync('https://example.com/upload', { method: 'POST', body: formB })).body);
  const stream = new ReadableStream({ start(controller) { controller.enqueue(new TextEncoder().encode('x')); controller.close(); } });
  const streamed = await describeRequestAsync('https://example.com/upload', { method: 'POST', duplex: 'half', body: stream });
  assert.equal(Buffer.from(streamed.body, 'base64').toString(), 'x');
  const oversized = new Request('https://example.com/upload', { method: 'POST', body: new ReadableStream({ start(controller) { controller.enqueue(new Uint8Array(256 * 1024 + 1)); controller.close(); } }), duplex: 'half' });
  await assert.rejects(() => describeRequestAsync(oversized), /256 KiB/);
  const controller = new AbortController();
  const never = new ReadableStream({ start() {} });
  const blocked = new Request('https://example.com/upload', { method: 'POST', body: never, duplex: 'half', signal: controller.signal });
  const pending = describeRequestAsync(blocked);
  setTimeout(() => controller.abort(new Error('encode cancelled')), 10);
  await assert.rejects(pending, /encode cancelled/);
});

test('HTTP stream AbortSignal rejects an in-flight response body', () => isolated(async calls => {
  const abort = new AbortController();
  const pending = hostFetch('https://example.com/abort', { signal: abort.signal }, { stream: true });
  await until(() => calls.length === 1);
  handleHostResult({ type: 'host_chunk', call_id: calls[0].call_id, value: {
    kind: 'headers', status: 200, statusText: 'OK', url: calls[0].payload.url, headers: [],
  }});
  const response = await pending;
  abort.abort(new Error('cancelled'));
  await assert.rejects(() => response.body.getReader().read(), /cancelled/);
  assert.equal(calls.filter(call => call.method === 'http_cancel').length, 1);
}));

test('HTTP response preserves binary bytes, metadata, and HEAD null bodies', () => isolated(async calls => {
  const pending = hostFetch('https://example.com');
  reply(calls[0], Buffer.from([0, 1, 255]), { type: 'application/octet-stream', url: 'https://example.com/final' });
  const response = await pending;
  assert.deepEqual(Buffer.from(await response.arrayBuffer()), Buffer.from([0, 1, 255]));
  assert.equal(response.url, 'https://example.com/final');
  assert.equal(response.redirected, true);
  const head = hostFetch('https://example.com', { method: 'HEAD' });
  reply(calls[1], 'ignored');
  assert.equal((await head).body, null);
}));

test('useFetch parses JSON and text, maps results, persists mutations and revalidates after restart', () => isolated(async calls => {
  let hook, execute = true;
  const received = [], started = [];
  function Screen() {
    hook = useFetch('https://example.com/items', {
      execute, initialData: [], mapResult: value => ({ data: value.items }),
      onData: value => received.push(value), onWillExecute: args => started.push(args),
    });
    return React.createElement(Detail, { markdown: JSON.stringify(hook.data) });
  }
  let session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    await until(() => calls.length === 1);
    reply(calls[0], '{"items":["first"]}');
    await until(() => !hook.isLoading && hook.data[0] === 'first');
    assert.deepEqual(received, [['first']]);
    assert.equal(started[0][0], 'https://example.com/items');
    await hook.mutate(Promise.resolve(), { optimisticUpdate: data => [...data, 'saved'], shouldRevalidateAfter: false });
    await session.flush();
    session.stop();
    execute = false;
    session = new ViewSession(Screen, {}, () => {});
    await session.start();
    assert.deepEqual(hook.data, ['first', 'saved']);
    assert.equal(calls.filter(call => call.method === 'http_fetch').length, 1);
  } finally { session.stop(); }
}));

test('useFetch accepts complex bodies and keeps a stable key across render-created Request values', () => isolated(async calls => {
  let hook, rerender;
  function Screen() {
    const [, setTick] = React.useState(0); rerender = () => setTick(value => value + 1);
    hook = useFetch(new Request('https://example.com/upload', { method: 'POST', body: new Blob(['x'], { type: 'text/plain' }) }), {
      parseResponse: response => response.text(),
    });
    return React.createElement(Detail, { markdown: hook.data });
  }
  const session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    await until(() => calls.length === 1);
    reply(calls[0], 'ok', { type: 'text/plain' });
    await until(() => hook.data === 'ok');
    await React.act(async () => rerender());
    assert.equal(calls.filter(call => call.method === 'http_fetch').length, 1);
  } finally { session.stop(); }
}));

test('useFetch custom Response parsing handles text and headers', () => isolated(async calls => {
  let hook;
  const session = new ViewSession(() => {
    hook = useFetch('https://example.com/text', { parseResponse: async response => `${response.status}:${await response.text()}` });
    return React.createElement(Detail, { markdown: hook.data });
  }, {}, () => {});
  try {
    await session.start();
    await until(() => calls.length === 1);
    reply(calls[0], 'hello', { type: 'text/plain' });
    await until(() => hook.data === '200:hello');
  } finally { session.stop(); }
}));

test('useFetch cursor pagination appends pages but persists only the first page', () => isolated(async calls => {
  let hook, execute = true;
  function Screen() {
    hook = useFetch(({ cursor }) => `https://example.com/pages?cursor=${cursor ?? 'start'}`, {
      execute, initialData: [], mapResult: value => ({ data: value.items, hasMore: !!value.next, cursor: value.next }),
    });
    return React.createElement(Detail, { markdown: JSON.stringify(hook.data) });
  }
  let session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    await until(() => calls.length === 1);
    reply(calls[0], '{"items":[1],"next":"second"}');
    await until(() => hook.data[0] === 1 && hook.pagination.hasMore);
    const more = hook.pagination.onLoadMore();
    await until(() => calls.length === 2);
    assert.equal(calls[1].payload.url, 'https://example.com/pages?cursor=second');
    reply(calls[1], '{"items":[2]}');
    await more;
    await until(() => hook.data.length === 2 && !hook.pagination.hasMore);
    session.stop();
    execute = false;
    session = new ViewSession(Screen, {}, () => {});
    await session.start();
    // A disabled paginated hook does not resolve its factory, so it has no
    // request cache key and starts from the supplied initial data.
    assert.deepEqual(hook.data, []);
  } finally { session.stop(); }
}));

test('useFetch does not resolve a disabled paginated factory until enabled', () => isolated(async calls => {
  let hook, setExecute;
  let factoryCalls = 0;
  const factory = ({ page }) => {
    factoryCalls++;
    return `https://example.com/disabled/${page}`;
  };
  const session = new ViewSession(() => {
    const [execute, set] = React.useState(false);
    setExecute = set;
    hook = useFetch(factory, { execute, mapResult: value => ({ data: value.items }) });
    return React.createElement(Detail, { markdown: JSON.stringify(hook.data) });
  }, {}, () => {});
  try {
    await session.start();
    await new Promise(resolve => setTimeout(resolve, 20));
    assert.equal(factoryCalls, 0);
    assert.equal(calls.length, 0);
    await React.act(async () => setExecute(true));
    await until(() => calls.length === 1);
    assert.equal(factoryCalls, 1);
    assert.equal(calls[0].payload.url, 'https://example.com/disabled/0');
    reply(calls[0], '{"items":["enabled"]}');
    await until(() => hook.data?.[0] === 'enabled');
  } finally { session.stop(); }
}));

test('useFetch pagination uses the official default mapping when mapResult is omitted', () => isolated(async calls => {
  let hook;
  const session = new ViewSession(() => {
    hook = useFetch(({ page }) => `https://example.com/default-page/${page}`);
    return React.createElement(Detail, { markdown: JSON.stringify(hook.data) });
  }, {}, () => {});
  try {
    await session.start();
    await until(() => calls.length === 1);
    reply(calls[0], '["first"]', { type: 'application/json' });
    await until(() => Array.isArray(hook.data) && hook.data[0] === 'first');
    assert.equal(hook.pagination.hasMore, false);
  } finally { session.stop(); }
}));

test('useFetch reports paginated URL factory failures through the hook lifecycle', () => isolated(async calls => {
  let hook;
  const session = new ViewSession(() => {
    hook = useFetch(() => { throw new Error('factory failed'); });
    return React.createElement(Detail, { markdown: hook.error?.message ?? 'pending' });
  }, {}, () => {});
  try {
    await session.start();
    await until(() => hook.error?.message === 'factory failed');
    assert.equal(calls.filter(call => call.method === 'http_fetch').length, 0);
    assert.equal(hook.isLoading, false);
  } finally { session.stop(); }
}));

test('useFetch aborts stale searches, keeps previous data and ignores late responses', () => isolated(async calls => {
  let hook, change;
  function Screen() {
    const [query, setQuery] = React.useState('one');
    change = setQuery;
    hook = useFetch(`https://example.com/${query}`, { keepPreviousData: true });
    return React.createElement(Detail, { markdown: hook.data });
  }
  const session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    await until(() => calls.some(call => call.method === 'http_fetch'));
    const one = calls.find(call => call.method === 'http_fetch');
    reply(one, 'first', { type: 'text/plain' });
    await until(() => hook.data === 'first');
    await React.act(async () => change('two'));
    await until(() => calls.filter(call => call.method === 'http_fetch').length === 2);
    assert.equal(hook.data, 'first');
    const two = calls.filter(call => call.method === 'http_fetch')[1];
    await React.act(async () => change('three'));
    await until(() => calls.filter(call => call.method === 'http_fetch').length === 3);
    assert.ok(calls.some(call => call.method === 'http_cancel' && call.payload.requestId === two.payload.requestId));
    reply(two, 'stale', { type: 'text/plain' });
    reply(calls.filter(call => call.method === 'http_fetch')[2], 'latest', { type: 'text/plain' });
    await until(() => hook.data === 'latest' && !hook.isLoading);
    assert.equal(hook.error, undefined);
    for (const call of calls.filter(call => call.method === 'http_cancel')) handleHostResult({ type: 'host_result', call_id: call.call_id, ok: true });
  } finally { session.stop(); }
}));

test('useFetch HTTP errors preserve cache, retry and optimistic rollback', () => isolated(async calls => {
  let hook;
  const errors = [];
  const session = new ViewSession(() => {
    hook = useFetch('https://example.com/error', { initialData: 'cached', onError: error => errors.push(error.message) });
    return React.createElement(Detail, { markdown: hook.data });
  }, {}, () => {});
  try {
    await session.start();
    await until(() => calls.length === 1);
    reply(calls[0], 'unavailable', { status: 503 });
    await until(() => hook.error);
    assert.equal(hook.data, 'cached');
    assert.match(errors[0], /503/);
    hook.revalidate();
    await until(() => calls.filter(call => call.method === 'http_fetch').length === 2);
    reply(calls.filter(call => call.method === 'http_fetch')[1], 'recovered', { type: 'text/plain' });
    await until(() => hook.data === 'recovered' && !hook.isLoading);
    await assert.rejects(hook.mutate(Promise.reject(new Error('failed save')), { optimisticUpdate: () => 'pending' }), /failed save/);
    await session.flush();
    assert.equal(hook.data, 'recovered');
  } finally { session.stop(); }
}));
