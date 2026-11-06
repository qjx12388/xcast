import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import React from './node_modules/react/index.js';
import { Action, ActionPanel, Cache, List, Toast, ViewSession, configureRuntime, handleHostResult, handleToastAction } from './sdk.mjs';
import { showFailureToast, useAI, useForm, useFrecencySorting, usePromise } from './utils.mjs';

async function until(predicate) {
  for (let i = 0; i < 200 && !predicate(); i++) await new Promise(resolve => setTimeout(resolve, 5));
  assert.ok(predicate(), 'expected asynchronous hook update');
}

test('useForm reset only replaces state for explicit truthy values', async () => {
  let form;
  let resetCount = 0;
  const session = new ViewSession(() => {
    form = useForm({ initialValues: { value: 'initial' }, onSubmit: () => {} });
    form.itemProps.value.ref({ reset: () => { resetCount++; } });
    return React.createElement(List, null);
  }, {}, () => {});
  try {
    await session.start();
    form.setValue('value', 'changed');
    await session.flush();
    form.reset();
    await session.flush();
    assert.equal(form.values.value, 'changed');
    form.reset(undefined);
    await session.flush();
    assert.equal(form.values.value, 'changed');
    form.reset(null);
    await session.flush();
    assert.equal(form.values.value, 'changed');
    form.setValidationError('value', 'invalid');
    await session.flush();
    assert.equal(form.itemProps.value.error, 'invalid');
    assert.equal(resetCount, 3);
    form.reset({ other: 'explicit' });
    assert.equal(resetCount, 4);
    assert.equal(form.itemProps.value.error, undefined);
    form.reset({ value: 'explicit' });
    await session.flush();
    assert.equal(form.values.value, 'explicit');
  } finally { session.stop(); }
});

function reply(call, value, ok = true) {
  handleHostResult({ type: 'host_result', call_id: call.call_id, ok,
    ...(ok ? { value } : { error: value }) });
}

test('usePromise matches Raycast pagination callbacks and pagination shape', async () => {
  const pages = [];
  const callbacks = [];
  let hook;
  const session = new ViewSession(() => {
    hook = usePromise(() => async pagination => {
      pages.push(pagination);
      return { data: [pagination.page + 1], hasMore: pagination.page < 1, cursor: `cursor-${pagination.page}` };
    }, [], { onData: (data, pagination) => callbacks.push({ data, pagination }) });
    return React.createElement(List, null);
  }, {}, () => {});
  try {
    await session.start();
    await until(() => hook.data?.length === 1);
    assert.deepEqual(callbacks[0], { data: [1], pagination: { page: 0, lastItem: undefined, cursor: undefined } });
    assert.equal(hook.pagination.pageSize, 1);
    await hook.pagination.onLoadMore();
    await until(() => hook.data?.length === 2);
    assert.deepEqual(callbacks[1], { data: [2], pagination: { page: 1, lastItem: 1, cursor: 'cursor-0' } });
    assert.deepEqual(hook.data, [1, 2]);
    assert.equal(hook.pagination.hasMore, false);
  } finally { session.stop(); }

  let plain;
  const nonPaginated = new ViewSession(() => {
    plain = usePromise(async () => 'value');
    return React.createElement(List, null);
  }, {}, () => {});
  try {
    await nonPaginated.start();
    await until(() => plain.data === 'value');
    assert.equal(plain.pagination, undefined);
  } finally { nonPaginated.stop(); }
});

test('usePromise uses Raycast default page size when the first page is terminal', async () => {
  let hook;
  const session = new ViewSession(() => {
    hook = usePromise(() => async () => ({ data: ['only-page'], hasMore: false }), []);
    return React.createElement(List, null);
  }, {}, () => {});
  try {
    await session.start();
    await until(() => hook.data?.[0] === 'only-page');
    assert.equal(hook.pagination.pageSize, 50);
    assert.equal(hook.pagination.hasMore, false);
  } finally {
    await session.stop();
  }
});

test('usePromise binds Promise.all and ignores an aborted invocation', async () => {
  let hook;
  const promises = [Promise.resolve('a'), Promise.resolve('b')];
  const session = new ViewSession(() => {
    hook = usePromise(Promise.all, [promises]);
    return React.createElement(List, null);
  }, {}, () => {});
  try {
    await session.start();
    await until(() => Array.isArray(hook.data));
    assert.deepEqual(hook.data, ['a', 'b']);
    assert.equal(hook.error, undefined);
  } finally { session.stop(); }
});

test('useAI streams into React, resets on prompt changes and suppresses stale completions', async () => {
  const calls = [];
  const completed = [];
  let hook;
  configureRuntime({ send: call => calls.push(call) });
  function Screen() {
    const [prompt, setPrompt] = React.useState('first');
    hook = useAI(prompt, { creativity: 'low', model: 'test-model', onData: value => completed.push(value) });
    return React.createElement(List, { isLoading: hook.isLoading },
      React.createElement(List.Item, { title: hook.data || 'empty',
        actions: React.createElement(ActionPanel, null,
          React.createElement(Action, { title: 'Next', onAction: () => setPrompt('second') })) }));
  }
  const views = [];
  const session = new ViewSession(Screen, {}, view => views.push(view));
  try {
    await session.start();
    assert.equal(calls.length, 1);
    assert.deepEqual(calls[0].payload, { prompt: 'first', creativity: 0.3, model: 'test-model' });
    assert.equal(hook.isLoading, true);
    handleHostResult({ type: 'host_chunk', call_id: calls[0].call_id, value: '你好 ' });
    await until(() => views.some(event => event.view?.items?.[0]?.title === '你好 '));
    assert.equal(hook.isLoading, true);
    await session.action(session.snapshot().items[0].actions[0].id);
    await until(() => calls.length === 2);
    assert.equal(hook.data, '');
    handleHostResult({ type: 'host_chunk', call_id: calls[0].call_id, value: 'stale' });
    reply(calls[0], 'stale completion');
    handleHostResult({ type: 'host_chunk', call_id: calls[1].call_id, value: 'fresh ' });
    handleHostResult({ type: 'host_chunk', call_id: calls[1].call_id, value: 'answer' });
    await until(() => hook.data === 'fresh answer');
    reply(calls[1], 'fresh answer');
    await until(() => !hook.isLoading);
    assert.deepEqual(completed, [undefined]);
    assert.equal(hook.error, undefined);
    assert.ok(views.some(event => event.view?.items?.[0]?.title === '你好 '));
  } finally { session.stop(); }
});

test('useAI execute=false disables explicit revalidation until enabled, stream=false waits for full text', async () => {
  const calls = [];
  let hook;
  let enable;
  configureRuntime({ send: call => calls.push(call) });
  const session = new ViewSession(() => {
    const [execute, setExecute] = React.useState(false);
    enable = () => setExecute(true);
    hook = useAI('manual', { execute, stream: false });
    return React.createElement(List, null, React.createElement(List.Item, { title: hook.data || 'empty' }));
  }, {}, () => {});
  try {
    await session.start();
    assert.equal(calls.length, 0);
    assert.equal(hook.isLoading, false);
    await hook.revalidate();
    assert.equal(calls.length, 0);
    assert.equal(hook.isLoading, false);
    enable();
    await until(() => calls.length === 1 && hook.isLoading);
    handleHostResult({ type: 'host_chunk', call_id: calls[0].call_id, value: 'partial' });
    await session.flush();
    assert.equal(hook.data, '');
    reply(calls[0], 'complete');
    await until(() => hook.data === 'complete' && !hook.isLoading);
  } finally { session.stop(); }
});

test('useAI provider failures expose errors and Retry replaces partial data', async () => {
  const calls = [];
  const events = [];
  let hook;
  configureRuntime({ send: message => message.type === 'host_call' ? calls.push(message) : events.push(message) });
  const session = new ViewSession(() => {
    hook = useAI('failure', { failureToastOptions: { title: 'Provider unavailable' } });
    return React.createElement(List, null, React.createElement(List.Item, { title: hook.data || 'empty' }));
  }, {}, () => {});
  try {
    await session.start();
    handleHostResult({ type: 'host_chunk', call_id: calls[0].call_id, value: 'partial' });
    reply(calls[0], 'provider rejected request', false);
    await until(() => hook.error?.message === 'provider rejected request');
    assert.equal(hook.isLoading, false);
    assert.equal(hook.data, 'partial');
    const toast = events.find(event => event.type === 'toast');
    assert.equal(toast.title, 'Provider unavailable');
    assert.equal(toast.primaryAction.title, 'Retry');
    const retry = handleToastAction(toast.id, 'primary');
    await until(() => calls.length === 2 && hook.data === '');
    reply(calls[1], 'recovered without chunks');
    await retry;
    await until(() => hook.data === 'recovered without chunks' && !hook.isLoading);
    assert.equal(hook.error, undefined);
  } finally { session.stop(); }
});

test('useAI cancels disabled and unmounted requests without late callbacks or error toasts', async () => {
  const calls = [];
  const events = [];
  const errors = [];
  let hook;
  configureRuntime({ send: message => message.type === 'host_call' ? calls.push(message) : events.push(message) });
  function Screen() {
    const [enabled, setEnabled] = React.useState(true);
    hook = useAI('cancel', { execute: enabled, onError: error => errors.push(error) });
    return React.createElement(List, null, React.createElement(List.Item, { title: hook.data || 'empty',
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action, { title: 'Disable', onAction: () => setEnabled(false) }),
        React.createElement(Action, { title: 'Enable', onAction: () => setEnabled(true) })) }));
  }
  const session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    await session.action(session.snapshot().items[0].actions[0].id);
    assert.equal(hook.isLoading, false);
    handleHostResult({ type: 'host_chunk', call_id: calls[0].call_id, value: 'late' });
    reply(calls[0], 'late failure', false);
    await session.flush();
    assert.equal(hook.data, '');
    await session.action(session.snapshot().items[0].actions[1].id);
    assert.equal(calls.length, 2);
  } finally { session.stop(); }
  handleHostResult({ type: 'host_chunk', call_id: calls[1].call_id, value: 'late' });
  reply(calls[1], 'late failure', false);
  await new Promise(resolve => setTimeout(resolve, 20));
  assert.deepEqual(errors, []);
  assert.deepEqual(events, []);
});

test('useAI uses the latest callbacks without restarting and keeps onData outside completion', async () => {
  const calls = [];
  const completed = [];
  let hook;
  configureRuntime({ send: call => calls.push(call) });
  function Screen() {
    const [label, setLabel] = React.useState('old');
    hook = useAI('same prompt', { onData: value => {
      completed.push([label, value]);
      return new Promise(() => {});
    } });
    return React.createElement(List, null, React.createElement(List.Item, { title: label,
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action, { title: 'Update callback', onAction: () => setLabel('new') })) }));
  }
  const session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    await session.action(session.snapshot().items[0].actions[0].id);
    assert.equal(calls.length, 1);
    reply(calls[0], 'done');
    await until(() => hook.data === 'done' && !hook.isLoading && completed.length === 1);
    assert.deepEqual(completed, [['new', undefined]]);
    let settled = false;
    const revalidation = hook.revalidate().then(() => { settled = true; });
    await until(() => calls.length === 2);
    reply(calls[1], 'again');
    await until(() => settled);
    await revalidation;
  } finally { session.stop(); }
});

test('useAI custom error callbacks suppress default toasts and receive normalized failures', async () => {
  const calls = [];
  const events = [];
  const errors = [];
  let hook;
  configureRuntime({ send: event => event.type === 'host_call' ? calls.push(event) : events.push(event) });
  const session = new ViewSession(() => {
    hook = useAI('failed prompt', { onError: error => errors.push(error) });
    return React.createElement(List);
  }, {}, () => {});
  try {
    await session.start();
    reply(calls[0], 'custom error', false);
    await until(() => !hook.isLoading && errors.length === 1);
    assert.equal(hook.error.message, 'custom error');
    assert.equal(errors[0], hook.error);
    assert.deepEqual(events, []);
  } finally { session.stop(); }
});

async function isolatedCache(run) {
  const data = await mkdtemp(join(tmpdir(), 'xcast-utils-'));
  const previous = process.env.XCAST_DATA_DIR;
  process.env.XCAST_DATA_DIR = data;
  configureRuntime({ root: join(data, 'extension'), command: { name: 'utils' } });
  try { await run(data); }
  finally {
    if (previous === undefined) delete process.env.XCAST_DATA_DIR;
    else process.env.XCAST_DATA_DIR = previous;
    await rm(data, { recursive: true, force: true });
  }
}

test('useFrecencySorting persists visits, resets one item, preserves input and isolates namespaces', async () => {
  await isolatedCache(async () => {
    const items = [{ id: 'alpha' }, { id: 'beta' }, { id: 'gamma' }];
    let hook;
    const Screen = ({ namespace }) => {
      hook = useFrecencySorting(items, { namespace });
      return React.createElement(List, null, hook.data.map(item => React.createElement(List.Item, { key: item.id, title: item.id })));
    };
    const order = () => hook.data.map(item => item.id);
    async function open(namespace, run) {
      const session = new ViewSession(() => React.createElement(Screen, { namespace }), {}, () => {});
      try { await session.start(); await run(session); } finally { session.stop(); }
    }
    await open('first', async session => {
      assert.deepEqual(order(), ['alpha', 'beta', 'gamma']);
      await hook.visitItem(items[1]);
      await hook.visitItem(items[1]);
      await hook.visitItem(items[2]);
      await session.flush();
      assert.deepEqual(order(), ['beta', 'gamma', 'alpha']);
      assert.deepEqual(items.map(item => item.id), ['alpha', 'beta', 'gamma']);
    });
    await open('first', async session => {
      assert.deepEqual(order(), ['beta', 'gamma', 'alpha']);
      await hook.resetRanking(items[1]);
      await session.flush();
      assert.deepEqual(order(), ['gamma', 'alpha', 'beta']);
    });
    await open('second', async () => assert.deepEqual(order(), ['alpha', 'beta', 'gamma']));
  });
});

test('useFrecencySorting decays old visits, supports custom keys and migrates legacy entries on writes', async () => {
  await isolatedCache(async () => {
    const cache = new Cache({ namespace: 'default' });
    const now = Date.now();
    const halfLife = 10 * 24 * 60 * 60 * 1000;
    const stored = { old: { lastVisited: now - 10 * halfLife, frecency: 10000 },
      recent: now + halfLife * Math.log2(100) };
    const original = JSON.stringify(stored);
    cache.set('raycast_frecency_legacy', original);
    const items = ['old', 'recent', 'z', 'a', '__proto__'];
    let hook;
    const session = new ViewSession(() => {
      hook = useFrecencySorting(items, { namespace: 'legacy', key: item => item,
        sortUnvisited: (a, b) => a.localeCompare(b) });
      return React.createElement(List, null, hook.data.map(item => React.createElement(List.Item, { key: item, title: item })));
    }, {}, () => {});
    try {
      await session.start();
      assert.deepEqual(hook.data.slice(0, 2), ['recent', 'old']);
      assert.ok(hook.data.indexOf('a') < hook.data.indexOf('z'));
      assert.equal(cache.get('raycast_frecency_legacy'), original, 'mount must not rewrite legacy values');
      await hook.visitItem('__proto__');
      await session.flush();
      const ranks = JSON.parse(cache.get('raycast_frecency_legacy'));
      assert.equal(typeof ranks.old, 'number');
      assert.equal(typeof ranks.__proto__, 'number');
      assert.equal(hook.data[0], '__proto__');
    } finally { session.stop(); }
  });
});

test('useFrecencySorting synchronizes consumers and handles an empty input', async () => {
  await isolatedCache(async () => {
    let first, second;
    function Consumer({ empty }) {
      const hook = useFrecencySorting(empty ? undefined : [{ id: 'a' }, { id: 'b' }]);
      if (empty) first = hook; else second = hook;
      return React.createElement(List, null, hook.data.map(item => React.createElement(List.Item, { key: item.id, title: item.id })));
    }
    const session = new ViewSession(() => React.createElement(React.Fragment, null,
      React.createElement(Consumer, { empty: true }), React.createElement(Consumer, { empty: false })), {}, () => {});
    try {
      await session.start();
      assert.deepEqual(first.data, []);
      await first.visitItem({ id: 'b' });
      await session.flush();
      assert.deepEqual(second.data.map(item => item.id), ['b', 'a']);
      await assert.rejects(first.visitItem({ id: 1 }), /string id/);
    } finally { session.stop(); }
  });
});

test('showFailureToast copies logs on demand and retains a custom primary action', async () => {
  const events = [];
  configureRuntime({ send(message) {
    events.push(message);
    if (message.type === 'host_call') queueMicrotask(() => reply(message));
  } });
  const error = new Error('diagnostic details');
  const toast = await showFailureToast(error);
  assert.equal(toast.style, Toast.Style.Failure);
  assert.equal(toast.title, 'Something went wrong');
  assert.equal(events.filter(event => event.type === 'host_call').length, 0);
  await handleToastAction(toast.id, 'primary');
  assert.equal(events.find(event => event.method === 'clipboard_copy').payload.text, error.stack);
  assert.equal(toast.visible, false);
  let retried = false;
  const custom = await showFailureToast('failure', { title: 'Custom failure', message: 'Custom message',
    primaryAction: { title: 'Try Again', onAction: () => { retried = true; } } });
  assert.equal(custom.message, 'Custom message');
  assert.equal(custom.secondaryAction.title, 'Copy Logs');
  await handleToastAction(custom.id, 'primary');
  assert.equal(retried, true);
  await custom.hide();
});
