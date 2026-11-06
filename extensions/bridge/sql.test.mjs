import test from 'node:test';
import assert from 'node:assert/strict';
import React from './node_modules/react/index.js';
import { Detail, ViewSession, configureRuntime, handleHostResult } from './sdk.mjs';
import { executeSQL, useSQL } from './utils.mjs';

async function until(predicate) {
  for (let i = 0; i < 200 && !predicate(); i++) await new Promise(resolve => setTimeout(resolve, 5));
  assert.ok(predicate(), 'expected SQL hook update');
}
function reply(call, value, ok = true) {
  handleHostResult({ type: 'host_result', call_id: call.call_id, ok,
    ...(ok ? { value } : { error: value }) });
}

test('executeSQL validates inputs and mediates typed rows through the host', async () => {
  const calls = [];
  configureRuntime({ send: call => calls.push(call) });
  await assert.rejects(executeSQL('', 'SELECT 1'), /databasePath/);
  await assert.rejects(executeSQL('/db', ''), /query/);
  await assert.rejects(executeSQL('/db', 'x'.repeat(65537)), /64 KiB/);
  assert.equal(calls.length, 0);
  const pending = executeSQL('/fixture.sqlite', 'SELECT * FROM items');
  assert.equal(calls[0].method, 'sql_query');
  assert.equal(calls[0].payload.databasePath, '/fixture.sqlite');
  reply(calls[0], [{ title: 'Hello 世界', id: 1, value: null }]);
  assert.deepEqual(await pending, [{ title: 'Hello 世界', id: 1, value: null }]);
});

test('useSQL supports execute gating, lifecycle callbacks, query changes and stale suppression', async () => {
  const calls = [], received = [], started = [];
  let hook, setQuery, setExecute;
  configureRuntime({ send: call => calls.push(call) });
  const session = new ViewSession(() => {
    const [query, change] = React.useState('SELECT 1');
    const [execute, changeExecute] = React.useState(false);
    setQuery = change; setExecute = changeExecute;
    hook = useSQL('/fixture.sqlite', query, { execute, permissionPriming: 'Search the fixture',
      onData: data => received.push(data), onWillExecute: args => started.push(args) });
    return React.createElement(Detail, { markdown: JSON.stringify(hook.data) });
  }, {}, () => {});
  try {
    await session.start();
    assert.equal(hook.isLoading, false);
    assert.equal(calls.length, 0);
    await React.act(async () => setExecute(true));
    await until(() => calls.length === 1);
    assert.equal(calls[0].payload.permissionPriming, 'Search the fixture');
    assert.deepEqual(started[0], ['/fixture.sqlite', 'SELECT 1']);
    await React.act(async () => setQuery('SELECT 2'));
    await until(() => calls.length === 2);
    reply(calls[1], [{ id: 2 }]);
    reply(calls[0], [{ id: 1 }]);
    await until(() => !hook.isLoading && hook.data?.[0].id === 2);
    assert.deepEqual(received, [[{ id: 2 }]]);
    assert.equal(hook.permissionView, undefined);
  } finally { session.stop(); }
});

test('useSQL exposes permission priming, settings action and retry, then clears permissionView', async () => {
  const calls = [], events = [];
  let hook;
  configureRuntime({ send: call => call.type === 'host_call' ? calls.push(call) : events.push(call) });
  const session = new ViewSession(() => {
    hook = useSQL('/protected.sqlite', 'SELECT title FROM items', { permissionPriming: 'Search your notes.' });
    return hook.permissionView ?? React.createElement(Detail, { markdown: JSON.stringify(hook.data) });
  }, {}, () => {});
  try {
    await session.start();
    reply(calls[0], 'XCAST_SQL_ACCESS_DENIED: macOS denied database access', false);
    await until(() => !!hook.permissionView);
    await session.flush();
    assert.match(session.snapshot().markdown, /Search your notes/);
    assert.equal(events.some(event => event.type === 'toast'), false);
    const actions = session.snapshot().actions;
    assert.equal(actions[0].title, 'Open Full Disk Access Settings');
    const opening = session.action(actions[0].id);
    await until(() => calls.length === 2);
    assert.match(calls[1].payload.target, /Privacy_AllFiles/);
    reply(calls[1], null);
    await opening;
    const retrying = session.action(actions[1].id);
    await until(() => calls.length === 3);
    reply(calls[2], [{ title: 'Allowed' }]);
    await retrying;
    await until(() => hook.data?.[0].title === 'Allowed');
    assert.equal(hook.permissionView, undefined);
  } finally { session.stop(); }
});

test('useSQL preserves generic errors and supports optimistic mutation rollback and revalidation', async () => {
  const calls = [], errors = [];
  let hook;
  configureRuntime({ send: call => calls.push(call) });
  const session = new ViewSession(() => {
    hook = useSQL('/fixture.sqlite', 'SELECT * FROM items', { onError: error => errors.push(error.message) });
    return React.createElement(Detail, { markdown: JSON.stringify(hook.data) });
  }, {}, () => {});
  try {
    await session.start();
    reply(calls[0], 'SQL syntax error', false);
    await until(() => !!hook.error);
    assert.equal(hook.permissionView, undefined);
    assert.deepEqual(errors, ['SQL syntax error']);
    hook.revalidate();
    await until(() => calls.length === 2);
    reply(calls[1], [{ id: 1 }]);
    await until(() => !!hook.data);
    await assert.rejects(hook.mutate(Promise.reject(new Error('failed')), {
      optimisticUpdate: data => [...data, { id: 2 }],
    }), /failed/);
    await until(() => calls.length === 3);
    reply(calls[2], [{ id: 1 }]);
    await until(() => !hook.isLoading && hook.data?.length === 1);
    await session.flush();
    assert.deepEqual(hook.data, [{ id: 1 }]);
    await hook.mutate(Promise.resolve(), { optimisticUpdate: data => [...data, { id: 3 }] });
    await until(() => calls.length === 4);
    reply(calls[3], [{ id: 1 }, { id: 3 }]);
    await until(() => !hook.isLoading && hook.data.length === 2);
  } finally { session.stop(); }
});
