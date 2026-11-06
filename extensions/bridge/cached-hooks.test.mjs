import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import React from './node_modules/react/index.js';
import { Cache, Detail, ViewSession, configureRuntime } from './sdk.mjs';
import { useCachedPromise, useCachedState } from './utils.mjs';

const pause = milliseconds => new Promise(resolve => setTimeout(resolve, milliseconds));
async function until(predicate) {
  for (let i = 0; i < 100 && !predicate(); i++) await pause(5);
  assert.ok(predicate(), 'expected hook update');
}
async function isolated(run) {
  const directory = await mkdtemp(join(tmpdir(), 'xcast-cache-hooks-'));
  const previous = process.env.XCAST_DATA_DIR;
  process.env.XCAST_DATA_DIR = directory;
  configureRuntime({ root: join(directory, 'extension'), command: { name: 'cached' } });
  try { await run(); }
  finally {
    if (previous === undefined) delete process.env.XCAST_DATA_DIR;
    else process.env.XCAST_DATA_DIR = previous;
    await rm(directory, { recursive: true, force: true });
  }
}

test('cached state debounces writes, synchronizes before disk writes, and flushes on unmount', () => isolated(async () => {
  let first, second;
  const cache = new Cache({ namespace: 'debounced' });
  const writes = [];
  const original = Cache.prototype.set;
  Cache.prototype.set = function(key, value) { writes.push([key, value]); return original.call(this, key, value); };
  function Screen() {
    first = useCachedState('count', 0, { cacheNamespace: 'debounced', cacheWriteDebounce: 60_000 });
    second = useCachedState('count', 0, { cacheNamespace: 'debounced', cacheWriteDebounce: 60_000 });
    return React.createElement(Detail, { markdown: `${first[0]} / ${second[0]}` });
  }
  const session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    first[1](n => n + 1);
    second[1](n => n + 1);
    await session.flush();
    assert.equal(first[0], 2);
    assert.equal(second[0], 2);
    assert.deepEqual(writes, []);
    assert.equal(cache.has('count'), false);
    session.stop();
    assert.deepEqual(writes, [['count', '2']]);
    assert.equal(cache.get('count'), '2');
  } finally { session.stop(); Cache.prototype.set = original; }
}));

test('cached state resets its timer and isolates changing keys and namespaces', context => isolated(async () => {
  let hook, change;
  function Screen() {
    const [key, setKey] = React.useState('first');
    change = setKey;
    hook = useCachedState(key, 0, { cacheNamespace: key, cacheWriteDebounce: 50 });
    return React.createElement(Detail, { markdown: String(hook[0]) });
  }
  const session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    context.mock.timers.enable({ apis: ['setTimeout'] });
    await React.act(async () => { hook[1](1); });
    context.mock.timers.tick(25);
    await React.act(async () => { hook[1](2); });
    const first = new Cache({ namespace: 'first' });
    context.mock.timers.tick(49);
    assert.equal(first.has('first'), false);
    context.mock.timers.tick(1);
    assert.equal(first.get('first'), '2');
    await React.act(async () => { hook[1](3); change('second'); });
    assert.equal(hook[0], 0);
    assert.equal(first.get('first'), '3');
    hook[1](9);
    session.stop();
    assert.equal(new Cache({ namespace: 'second' }).get('second'), '9');
    assert.equal(first.get('first'), '3');
  } finally { session.stop(); context.mock.timers.reset(); }
}));

test('cached promise mutations use stale data, persist optimistic values and roll back failures', () => isolated(async () => {
  let hook, finish;
  const updates = [];
  function Screen() {
    hook = useCachedPromise(() => new Promise(resolve => { finish = resolve; }), [], {
      initialData: [1], cacheWriteDebounce: 60_000, onData: data => updates.push(data),
    });
    return React.createElement(Detail, { markdown: JSON.stringify(hook.data) });
  }
  const first = new ViewSession(Screen, {}, () => {});
  try {
    await first.start();
    await until(() => finish);
    finish([2]);
    await until(() => hook.data[0] === 2);
    await hook.mutate(Promise.resolve(), { optimisticUpdate: data => [...data, 3], shouldRevalidateAfter: false });
    await first.flush();
    assert.deepEqual(hook.data, [2, 3]);
    await assert.rejects(hook.mutate(Promise.reject(new Error('save failed')), {
      optimisticUpdate: data => [...data, 4], shouldRevalidateAfter: false,
    }), /save failed/);
    await first.flush();
    assert.deepEqual(hook.data, [2, 3]);
    assert.deepEqual(updates, [[2]], 'mutation must not invoke the fetch callback');
  } finally { first.stop(); }
  const second = new ViewSession(Screen, {}, () => {});
  try {
    await second.start();
    assert.deepEqual(hook.data, [2, 3], 'restart restores the last optimistic result');
    await hook.mutate(Promise.resolve(), { optimisticUpdate: data => [...data, 5], shouldRevalidateAfter: false });
    await second.flush();
    assert.deepEqual(hook.data, [2, 3, 5], 'mutation uses cache before revalidation resolves');
  } finally { second.stop(); }
}));

test('cached promise pagination, custom rollback and disabled rollback survive restart', () => isolated(async () => {
  let hook, execute = true;
  function Screen() {
    hook = useCachedPromise(() => async ({ page }) => ({ data: [page], hasMore: page < 1 }), [], {
      cacheWriteDebounce: 60_000, execute,
    });
    return React.createElement(Detail, { markdown: JSON.stringify(hook.data ?? []) });
  }
  const first = new ViewSession(Screen, {}, () => {});
  try {
    await first.start();
    await until(() => hook.data?.length === 1);
    await hook.pagination.onLoadMore();
    await first.flush();
    assert.deepEqual(hook.data, [0, 1]);
    await assert.rejects(hook.mutate(Promise.reject(new Error('failed')), {
      optimisticUpdate: data => [...data, 2], rollbackOnError: data => data.slice(0, -1),
    }));
    await first.flush();
    assert.deepEqual(hook.data, [0, 1]);
    await assert.rejects(hook.mutate(Promise.reject(new Error('keep optimistic')), {
      optimisticUpdate: data => [...data, 3], rollbackOnError: false,
    }));
    await first.flush();
    assert.deepEqual(hook.data, [0, 1, 3]);
  } finally { first.stop(); }
  execute = false;
  const second = new ViewSession(Screen, {}, () => {});
  try {
    await second.start();
    assert.deepEqual(hook.data, [0, 1, 3]);
  } finally { second.stop(); }
}));

test('cached promise separates typed argument identities and retains previous data through errors', () => isolated(async () => {
  let hook, change;
  const requests = [];
  function Screen() {
    const [argument, setArgument] = React.useState(undefined);
    change = setArgument;
    hook = useCachedPromise(value => new Promise((resolve, reject) => requests.push({ value, resolve, reject })), [argument], {
      initialData: 'initial', keepPreviousData: true, onError() {},
    });
    return React.createElement(Detail, { markdown: hook.data });
  }
  const session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    await until(() => requests.length === 1);
    requests[0].resolve('undefined-result');
    await until(() => hook.data === 'undefined-result');
    change(null);
    await until(() => requests.length === 2);
    requests[1].resolve('null-result');
    await until(() => hook.data === 'null-result');
    change(undefined);
    await until(() => requests.length === 3);
    assert.equal(hook.data, 'undefined-result', 'undefined and null must have distinct cache keys');
    requests[2].reject(new Error('offline'));
    await until(() => hook.error);
    assert.equal(hook.data, 'undefined-result');
    change('unseen');
    await until(() => requests.length === 4);
    assert.equal(hook.data, 'undefined-result');
  } finally { session.stop(); }
}));
