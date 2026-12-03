import test from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { createRuntime, oauthProviders } from './server.mjs';
import { mkdtemp, cp, rm, mkdir, writeFile, readFile, symlink, realpath } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import http from 'node:http';
import { createInterface } from 'node:readline';

const directory = fileURLToPath(new URL('../examples/docker-demo/', import.meta.url));
const token = 'test-token-that-is-at-least-thirty-two-characters';

test('OAuth declarations are bounded and reject ambiguous identities and unsafe endpoints', () => {
  const provider = { id: 'example', clientId: 'client', authorizationEndpoint: 'https://example.com/auth', tokenEndpoint: 'https://example.com/token' };
  assert.deepEqual(oauthProviders([provider]), [provider]);
  assert.deepEqual(oauthProviders(undefined), []);
  const broker = {...provider,scopes:['read','offline_access'],api:[{origin:'https://api.example.com',pathPrefix:'/v1',methods:['GET']}]};
  assert.deepEqual(oauthProviders([broker]),[broker]);
  for (const change of [{scopes:['read write']},{scopes:['bad\\scope']},{api:[{origin:'https://api.example.com/v1',pathPrefix:'/v1',methods:['GET']}]},
    {api:[{origin:'https://api.example.com',pathPrefix:'/v1/%2f',methods:['GET']}]},{api:[{origin:'https://api.example.com',pathPrefix:'/v1',methods:['CONNECT']}]}]) {
    assert.throws(()=>oauthProviders([{...broker,...change}]),/xcastOAuth/);
  }

  for (const invalid of [[provider, provider], [{ ...provider, tokenEndpoint: 'http://remote.example/token' }],
    [{ ...provider, authorizationEndpoint: 'https://user:pass@example.com/auth' }],
    [{ ...provider, tokenEndpoint: 'https://example.com/token?override=1' }], [{ ...provider, extra: true }]]) {
    assert.throws(() => oauthProviders(invalid), /xcastOAuth/);
  }
});

test('authenticated session renders, handles an action and returns host calls', async () => {
  const server = await createRuntime({ directory, token });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const base = `http://127.0.0.1:${server.address().port}`;
  const request = (path, options = {}) => fetch(base + path, { ...options, headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json' } });
  try {
    assert.equal((await fetch(`${base}/v1/extensions`)).status, 401);
    const list = await (await request('/v1/extensions')).json();
    assert.equal(list.extensions[0].id, 'docker-demo');
    assert.deepEqual(list.extensions[0].permissions, ['clipboard.write', 'browser.open', 'files.read', 'clipboard.read']);
    assert.equal((await request('/v1/sessions', { method: 'POST', body: JSON.stringify({ extensionId: 'docker-demo', command: '../bad' }) })).status, 404);
    const create = await request('/v1/sessions', { method: 'POST', body: JSON.stringify({ extensionId: 'docker-demo', command: 'hello' }) });
    assert.equal(create.status, 201);
    const { id } = await create.json();
    let cursor = 0;
    const collect = async predicate => {
      const deadline = Date.now() + 8000;
      while (Date.now() < deadline) {
        const response = await request(`/v1/sessions/${id}/events?after=${cursor}`);
        assert.equal(response.status, 200);
        const { events, closed } = await response.json();
        for (const event of events) {
          cursor = event.seq;
          if (predicate(event.message)) return event.message;
        }
        assert.equal(closed, false, 'worker closed unexpectedly');
        await new Promise(resolve => setTimeout(resolve, 20));
      }
      assert.fail('timed out waiting for worker event');
    };
    const view = await collect(message => message.type === 'view');
    assert.equal(view.view.items[0].title, 'Hello from Docker');
    assert.equal((await request(`/v1/sessions/${id}/events?after=${cursor}`)).status, 200);
    assert.equal((await request(`/v1/sessions/${id}/events?after=0`)).status, 410);
    const action = view.view.items[0].actions[0];
    assert.equal(action.title, 'Copy greeting');
    assert.equal((await request(`/v1/sessions/${id}/messages`, { method: 'POST', body: JSON.stringify({ type: 'invoke', command: 'hello' }) })).status, 400);
    assert.equal((await request(`/v1/sessions/${id}/messages`, { method: 'POST', body: JSON.stringify({ type: 'action', action_id: action.id, request_id: 'action-1' }) })).status, 200);
    const host = await collect(message => message.type === 'host_call');
    assert.equal(host.method, 'clipboard_copy');
    assert.equal((await request(`/v1/sessions/${id}/messages`, { method: 'POST', body: JSON.stringify({ type: 'host_result', call_id: host.call_id, ok: true, value: null }) })).status, 200);
    const result = await collect(message => message.type === 'result' && message.request_id === 'action-1');
    assert.equal(result.ok, true);
    assert.equal((await request(`/v1/sessions/${id}`, { method: 'DELETE' })).status, 200);
    assert.equal((await request(`/v1/sessions/${id}/events`)).status, 404);
  } finally { await new Promise(resolve => server.close(resolve)); }
});

test('token length and event cursor are validated', async () => {
  await assert.rejects(createRuntime({ directory, token: 'short' }), /token/);
  const server = await createRuntime({ directory, token });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  try {
    const base = `http://127.0.0.1:${server.address().port}`;
    const headers = { authorization: `Bearer ${token}`, 'content-type': 'application/json' };
    const response = await fetch(`${base}/v1/sessions`, { method: 'POST', headers, body: JSON.stringify({ extensionId: 'docker-demo', command: 'hello' }) });
    const { id } = await response.json();
    assert.equal((await fetch(`${base}/v1/sessions/${id}/events?after=-1`, { headers })).status, 400);
    assert.equal((await fetch(`${base}/v1/sessions/${id}/events?after=999999`, { headers })).status, 400);
  } finally { await new Promise(resolve => server.close(resolve)); }
});

test('HTTP authentication, paths, cursor and oversized input are enforced', async () => {
  const server = await createRuntime({ directory, token });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const base = `http://127.0.0.1:${server.address().port}`;
  const headers = { authorization: `Bearer ${token}`, 'content-type': 'application/json' };
  try {
    assert.equal((await fetch(`${base}/v1/extensions`)).status, 401);
    assert.equal((await fetch(`${base}/v1/extensions`, { headers: { authorization: `Bearer ${'x'.repeat(token.length)}` } })).status, 401);
    for (const path of ['/v1/sessions/not-a-uuid/events', '/v1/sessions/00000000-0000-0000-0000-000000000000/events', '/v1/sessions/../../extensions/extra']) {
      assert.equal((await fetch(base + path, { headers })).status, 404);
    }
    const large = JSON.stringify({ extensionId: 'docker-demo', command: 'hello', args: { value: 'x'.repeat(1024 * 1024) } });
    assert.equal((await fetch(`${base}/v1/sessions`, { method: 'POST', headers, body: large })).status, 413);
    const response = await fetch(`${base}/v1/sessions`, { method: 'POST', headers, body: JSON.stringify({ extensionId: 'docker-demo', command: 'hello' }) });
    assert.equal(response.status, 201);
    const { id } = await response.json();
    assert.equal((await fetch(`${base}/v1/sessions/${id}/messages`, { method: 'POST', headers, body: large })).status, 413);
    for (const cursor of ['-1', '01', '1.1', '9007199254740992', '999999']) {
      assert.equal((await fetch(`${base}/v1/sessions/${id}/events?after=${cursor}`, { headers })).status, 400);
    }
  } finally { await new Promise(resolve => server.close(resolve)); }
});

test('session limit is released and closing a session terminates its worker', async () => {
  const worker = fileURLToPath(new URL('./fixtures/process-worker.mjs', import.meta.url));
  const server = await createRuntime({ directory, token, worker });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const base = `http://127.0.0.1:${server.address().port}`;
  const headers = { authorization: `Bearer ${token}`, 'content-type': 'application/json' };
  const create = () => fetch(`${base}/v1/sessions`, { method: 'POST', headers, body: JSON.stringify({ extensionId: 'docker-demo', command: 'hello' }) });
  try {
    const ids = [];
    for (let i = 0; i < 16; i++) {
      const response = await create();
      assert.equal(response.status, 201);
      ids.push((await response.json()).id);
    }
    assert.equal((await create()).status, 429);
    let pid;
    for (let i = 0; i < 100 && !pid; i++) {
      const data = await (await fetch(`${base}/v1/sessions/${ids[0]}/events`, { headers })).json();
      pid = data.events.find(event => event.message.type === 'ready')?.message.pid;
      if (!pid) await new Promise(resolve => setTimeout(resolve, 20));
    }
    assert.ok(pid, 'worker did not start');
    process.kill(pid, 0);
    assert.equal((await fetch(`${base}/v1/sessions/${ids[0]}`, { method: 'DELETE', headers })).status, 200);
    assert.equal((await fetch(`${base}/v1/sessions/${ids[0]}/events`, { headers })).status, 404);
    let alive = true;
    for (let i = 0; i < 100 && alive; i++) {
      try { process.kill(pid, 0); await new Promise(resolve => setTimeout(resolve, 20)); }
      catch (error) { if (error.code !== 'ESRCH') throw error; alive = false; }
    }
    assert.equal(alive, false, 'worker still running after session deletion');
    assert.equal((await create()).status, 201);
  } finally { await new Promise(resolve => server.close(resolve)); }
});

test('idle sessions expire and their worker exits using shortened test timings', async () => {
  const worker = fileURLToPath(new URL('./fixtures/process-worker.mjs', import.meta.url));
  const server = await createRuntime({ directory, token, worker, idleSessionTimeoutMs: 250, sessionSweepIntervalMs: 20 });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const base = `http://127.0.0.1:${server.address().port}`;
  const headers = { authorization: `Bearer ${token}`, 'content-type': 'application/json' };
  try {
    const create = await fetch(`${base}/v1/sessions`, { method: 'POST', headers, body: JSON.stringify({ extensionId: 'docker-demo', command: 'hello' }) });
    const { id } = await create.json();
    let pid;
    for (let i = 0; i < 100 && !pid; i++) {
      const data = await (await fetch(`${base}/v1/sessions/${id}/events`, { headers })).json();
      pid = data.events?.find(event => event.message.type === 'ready')?.message.pid;
      if (!pid) await new Promise(resolve => setTimeout(resolve, 10));
    }
    assert.ok(pid);
    await new Promise(resolve => setTimeout(resolve, 400));
    assert.equal((await fetch(`${base}/v1/sessions/${id}/events`, { headers })).status, 404);
    assert.throws(() => process.kill(pid, 0), error => error.code === 'ESRCH');
    assert.equal((await fetch(`${base}/v1/sessions`, { method: 'POST', headers, body: JSON.stringify({ extensionId: 'docker-demo', command: 'hello' }) })).status, 201);
  } finally { await new Promise(resolve => server.close(resolve)); }
});

test('a slow request body reaches an absolute deadline and returns 408', async () => {
  const server = await createRuntime({ directory, token, requestBodyTimeoutMs: 150 });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  try {
    const status = await new Promise((resolve, reject) => {
      const request = http.request({ host: '127.0.0.1', port: server.address().port, path: '/v1/sessions', method: 'POST', headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json', 'content-length': '100' } }, response => { response.resume(); response.on('end', () => resolve(response.statusCode)); });
      request.on('error', reject);
      request.write('{');
      const trickle = setInterval(() => request.write(' '), 30);
      request.on('close', () => clearInterval(trickle));
    });
    assert.equal(status, 408);
  } finally { await new Promise(resolve => server.close(resolve)); }
});

test('hostile worker output is stopped without taking down the runtime', async () => {
  const worker = fileURLToPath(new URL('./fixtures/output-worker.mjs', import.meta.url));
  const server = await createRuntime({ directory, token, worker });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const base = `http://127.0.0.1:${server.address().port}`;
  const headers = { authorization: `Bearer ${token}`, 'content-type': 'application/json' };
  try {
    for (const mode of ['events', 'bytes', 'line', 'json']) {
      const created = await fetch(`${base}/v1/sessions`, { method: 'POST', headers, body: JSON.stringify({ extensionId: 'docker-demo', command: 'hello', args: { mode } }) });
      assert.equal(created.status, 201);
      const { id } = await created.json();
      let stopped = false;
      for (let i = 0; i < 100 && !stopped; i++) {
        const response = await fetch(`${base}/v1/sessions/${id}/events`, { headers });
        if (mode === 'events' || mode === 'bytes') {
          assert.ok(response.status === 200 || response.status === 410);
          stopped = response.status === 410;
          await response.arrayBuffer();
        } else {
          assert.equal(response.status, 200);
          stopped = (await response.json()).closed;
        }
        if (!stopped) await new Promise(resolve => setTimeout(resolve, 20));
      }
      assert.ok(stopped, `${mode} worker was not stopped`);
      assert.equal((await fetch(`${base}/v1/sessions/${id}/messages`, { method: 'POST', headers, body: '{"type":"search"}' })).status, 409);
      assert.equal((await fetch(`${base}/v1/sessions/${id}`, { method: 'DELETE', headers })).status, 200);
      assert.equal((await fetch(`${base}/v1/extensions`, { headers })).status, 200);
    }
  } finally { await new Promise(resolve => server.close(resolve)); }
});

test('GUI test proxy observes sessions and simulates disconnect and recovery', async () => {
  const server = await createRuntime({ directory, token });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const proxy = spawn(process.execPath, [fileURLToPath(new URL('./fixtures/gui-test-proxy.mjs', import.meta.url)), `http://127.0.0.1:${server.address().port}`], { stdio: ['pipe', 'pipe', 'inherit'] });
  const lines = createInterface({ input: proxy.stdout })[Symbol.asyncIterator]();
  const next = async () => JSON.parse((await lines.next()).value);
  try {
    const { port } = await next();
    const base = `http://127.0.0.1:${port}`;
    const headers = { authorization: `Bearer ${token}`, 'content-type': 'application/json' };
    const created = await fetch(`${base}/v1/sessions`, { method: 'POST', headers, body: JSON.stringify({ extensionId: 'docker-demo', command: 'hello' }) });
    const { id } = await created.json();
    assert.deepEqual(await next(), { type: 'create', id, status: 201 });
    proxy.stdin.write('{"online":false}\n');
    assert.deepEqual(await next(), { type: 'connection', online: false });
    assert.equal((await fetch(`${base}/v1/extensions`, { headers })).status, 503);
    proxy.stdin.write('{"online":true}\n');
    assert.deepEqual(await next(), { type: 'connection', online: true });
    assert.equal((await fetch(`${base}/v1/extensions`, { headers })).status, 200);
    assert.equal((await fetch(`${base}/v1/sessions/${id}`, { method: 'DELETE', headers })).status, 200);
    assert.deepEqual(await next(), { type: 'delete', id, status: 200 });
  } finally { proxy.kill(); await new Promise(resolve => server.close(resolve)); }
});

test('dependency installation requires a lockfile and loads a third-party package', async () => {
  const root = await mkdtemp(join(process.cwd(), '.xcast-dependency-'));
  const fixture = fileURLToPath(new URL('./fixtures/external-dependency/', import.meta.url));
  const installer = fileURLToPath(new URL('./install-dependencies.mjs', import.meta.url));
  try {
    await cp(fixture, root, { recursive: true });
    await rm(join(root, 'package-lock.json'));
    let install = spawnSync(process.execPath, [installer, root], { encoding: 'utf8' });
    assert.notEqual(install.status, 0);
    assert.match(install.stderr, /no package-lock.json/);
    await cp(join(fixture, 'package-lock.json'), join(root, 'package-lock.json'));
    install = spawnSync(process.execPath, [installer, root], { encoding: 'utf8' });
    assert.equal(install.status, 0, install.stderr);
    const server = await createRuntime({ directory: root, token });
    await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
    try {
      const base = `http://127.0.0.1:${server.address().port}`;
      const headers = { authorization: `Bearer ${token}`, 'content-type': 'application/json' };
      const response = await fetch(`${base}/v1/sessions`, { method: 'POST', headers, body: JSON.stringify({ extensionId: 'dependency-fixture', command: 'hello' }) });
      assert.equal(response.status, 201);
      const { id } = await response.json();
      let view, lastEvents;
      for (let i = 0; i < 100 && !view; i++) {
        const events = await (await fetch(`${base}/v1/sessions/${id}/events?after=0`, { headers })).json();
        lastEvents = events;
        view = events.events?.find(event => event.message.type === 'view')?.message.view;
        if (!view) await new Promise(resolve => setTimeout(resolve, 50));
      }
      assert.equal(view?.items[0].title, 'External dependency loaded', JSON.stringify(lastEvents));
    } finally { await new Promise(resolve => server.close(resolve)); }
  } finally { await rm(root, { recursive: true, force: true }); }
});

test('capabilities example sends host requests and displays success and denial', async () => {
  const server = await createRuntime({ directory, token });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const base = `http://127.0.0.1:${server.address().port}`;
  const headers = { authorization: `Bearer ${token}`, 'content-type': 'application/json' };
  const request = (path, options = {}) => fetch(base + path, { ...options, headers });
  try {
    const created = await request('/v1/sessions', { method: 'POST', body: JSON.stringify({ extensionId: 'docker-demo', command: 'capabilities' }) });
    assert.equal(created.status, 201);
    const { id } = await created.json();
    let cursor = 0;
    const collect = async predicate => {
      const deadline = Date.now() + 8000;
      while (Date.now() < deadline) {
        const response = await request(`/v1/sessions/${id}/events?after=${cursor}`);
        assert.equal(response.status, 200);
        const { events, closed } = await response.json();
        for (const event of events) {
          cursor = event.seq;
          if (predicate(event.message)) return event.message;
        }
        assert.equal(closed, false, 'worker closed unexpectedly');
        await new Promise(resolve => setTimeout(resolve, 20));
      }
      assert.fail('timed out waiting for capabilities event');
    };
    const send = async message => assert.equal((await request(`/v1/sessions/${id}/messages`, { method: 'POST', body: JSON.stringify(message) })).status, 200);
    let view = (await collect(message => message.type === 'view')).view;
    const invoke = async (title, method, result, check) => {
      const action = view.actions.find(action => action.title === title);
      assert.ok(action, title);
      await send({ type: 'action', action_id: action.id, request_id: title });
      const host = await collect(message => message.type === 'host_call');
      assert.equal(host.method, method);
      check?.(host.payload);
      await send({ type: 'host_result', call_id: host.call_id, ...result });
      view = (await collect(message => message.type === 'view')).view;
      return view;
    };
    await send({ type: 'field', field_id: 'files', value: ['/selected/example.txt'] });
    view = (await collect(message => message.type === 'view')).view;
    await invoke('Read selected file', 'file_read', { ok: true, value: { data: Buffer.from('hello').toString('base64') } }, payload => assert.equal(payload.path, '/selected/example.txt'));
    assert.match(JSON.stringify(view), /File: 5 bytes/);
    await send({ type: 'field', field_id: 'path', value: '/not-selected/example.txt' });
    view = (await collect(message => message.type === 'view')).view;
    await invoke('Try entered path', 'file_read', { ok: false, error: 'file path was not selected in FilePicker' }, payload => assert.equal(payload.path, '/not-selected/example.txt'));
    assert.match(JSON.stringify(view), /not selected/);
    await invoke('Read clipboard text', 'clipboard_read', { ok: false, error: 'permission denied' });
    assert.match(JSON.stringify(view), /permission denied/);
    await invoke('Read clipboard text', 'clipboard_read', { ok: true, value: { text: 'test clipboard' } });
    assert.match(JSON.stringify(view), /Clipboard: test clipboard/);
    await invoke('Open HTTPS URL', 'open', { ok: false, error: 'permission denied' }, payload => assert.equal(payload.target, 'https://example.com/'));
    assert.match(JSON.stringify(view), /permission denied/);
    await invoke('Open HTTPS URL', 'open', { ok: true, value: null });
    assert.match(JSON.stringify(view), /Open request accepted/);
  } finally { await new Promise(resolve => server.close(resolve)); }
});

test('POST /v1/tools and menu-bar lifecycle work with isolation, timeouts, and clean teardown', async () => {
  const root = await mkdtemp(join(process.cwd(), '.xcast-tools-'));
  try {
    await mkdir(join(root, 'dist'), { recursive: true });
    await writeFile(join(root, 'package.json'), JSON.stringify({
      name: 'tool-menu-demo',
      title: 'Tool & Menu Demo',
      type: 'module',
      commands: [{ name: 'menu', title: 'Status Menu', mode: 'menu-bar', interval: '1m' }],
      tools: [
        { name: 'echo-tool', title: 'Echo Tool', description: 'Echo query' },
        { name: 'host-tool', title: 'Host Tool' },
        { name: 'slow-tool', title: 'Slow Tool' },
      ],
      xcastPermissions: ['clipboard.read'],
    }));
    await writeFile(
      join(root, 'dist/echo-tool.js'),
      `export default async function(input) { return 'echo:' + String(input.query ?? ''); }\n`
    );
    await writeFile(
      join(root, 'dist/host-tool.js'),
      `import { Clipboard } from '@raycast/api'; export default async function() { return await Clipboard.readText(); }\n`
    );
    await writeFile(
      join(root, 'dist/slow-tool.js'),
      `export default async function() { await new Promise(() => {}); }\n`
    );
    await writeFile(
      join(root, 'dist/menu.js'),
      `import React from 'react'; import { MenuBarExtra } from '@raycast/api'; export default function() { return React.createElement(MenuBarExtra, { title: 'Live Menu' }, React.createElement(MenuBarExtra.Item, { title: 'Item A' })); }\n`
    );

    const server = await createRuntime({ directory: root, token, toolTimeoutMs: 250 });
    await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
    const base = `http://127.0.0.1:${server.address().port}`;
    const headers = { authorization: `Bearer ${token}`, 'content-type': 'application/json' };
    try {
      const extResp = await fetch(`${base}/v1/extensions`, { headers });
      assert.equal(extResp.status, 200);
      const { extensions } = await extResp.json();
      assert.equal(extensions[0].tools.length, 3);
      assert.equal(extensions[0].commands[0].mode, 'menu-bar');
      assert.equal(extensions[0].commands[0].intervalSeconds, 60);

      const unknown = await fetch(`${base}/v1/tools`, {
        method: 'POST', headers, body: JSON.stringify({ extensionId: 'tool-menu-demo', tool: 'missing' }),
      });
      assert.equal(unknown.status, 404);

      const badInput = await fetch(`${base}/v1/tools`, {
        method: 'POST', headers, body: JSON.stringify({ extensionId: 'tool-menu-demo', tool: 'echo-tool', input: ['bad'] }),
      });
      assert.equal(badInput.status, 400);

      const okResp = await fetch(`${base}/v1/tools`, {
        method: 'POST', headers, body: JSON.stringify({ extensionId: 'tool-menu-demo', tool: 'echo-tool', input: { query: 'r9' } }),
      });
      assert.equal(okResp.status, 200);
      assert.deepEqual(await okResp.json(), { ok: true, value: 'echo:r9' });

      const deniedHost = await fetch(`${base}/v1/tools`, {
        method: 'POST', headers, body: JSON.stringify({ extensionId: 'tool-menu-demo', tool: 'host-tool', input: {} }),
      });
      assert.equal(deniedHost.status, 422);
      const deniedBody = await deniedHost.json();
      assert.match(deniedBody.error, /denied/);

      const timedOut = await fetch(`${base}/v1/tools`, {
        method: 'POST', headers, body: JSON.stringify({ extensionId: 'tool-menu-demo', tool: 'slow-tool', input: {} }),
      });
      assert.equal(timedOut.status, 504);

      // Menu-bar session start/view/delete across > MAX_SESSIONS iterations without leaking slots
      for (let i = 0; i < 18; i++) {
        const created = await fetch(`${base}/v1/sessions`, {
          method: 'POST', headers, body: JSON.stringify({ extensionId: 'tool-menu-demo', command: 'menu' }),
        });
        assert.equal(created.status, 201);
        const { id } = await created.json();
        if (i === 0) {
          let view;
          for (let attempt = 0; attempt < 100 && !view; attempt++) {
            const ev = await (await fetch(`${base}/v1/sessions/${id}/events?after=0`, { headers })).json();
            view = ev.events?.find(e => e.message.type === 'view')?.message.view;
            if (!view) await new Promise(r => setTimeout(r, 20));
          }
          assert.equal(view?.kind, 'menu-bar');
          assert.equal(view?.title, 'Live Menu');
        }
        assert.equal((await fetch(`${base}/v1/sessions/${id}`, { method: 'DELETE', headers })).status, 200);
      }
    } finally {
      await new Promise(resolve => server.close(resolve));
    }
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test('symlinked extension and data directories work under Node --permission without weakening isolation', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-symlink-'));
  const previousDataDir = process.env.XCAST_EXTENSION_DATA_DIR;
  try {
    const realExt = join(root, 'real-ext');
    const realParent = join(root, 'real-parent');
    const linkExt = join(root, 'link-ext');
    const linkParent = join(root, 'link-parent');
    const outsideSecret = join(root, 'outside.mjs');
    const outsideWriteTarget = join(root, 'outside-write.txt');
    const cwdEscapeTarget = join(process.cwd(), `.xcast-cwd-escape-${process.pid}.txt`);
    await mkdir(join(realExt, 'dist'), { recursive: true });
    await mkdir(realParent, { recursive: true });
    await writeFile(outsideSecret, 'export default "leaked-secret";\n');
    await writeFile(join(realExt, 'package.json'), JSON.stringify({
      name: 'symlink-tool-demo',
      title: 'Symlink Tool Demo',
      type: 'module',
      commands: [{ name: 'hello', title: 'Hello', mode: 'no-view' }],
      tools: [
        { name: 'echo-tool', title: 'Echo Tool' },
        { name: 'data-dir-tool', title: 'Data Dir Tool' },
        { name: 'data-rw-tool', title: 'Data RW Tool' },
        { name: 'escape-import-tool', title: 'Escape Import Tool' },
        { name: 'escape-read-tool', title: 'Escape Read Tool' },
        { name: 'escape-write-tool', title: 'Escape Write Tool' },
        { name: 'cwd-write-tool', title: 'CWD Write Tool' },
      ],
    }));
    await writeFile(
      join(realExt, 'dist/echo-tool.js'),
      `export default async function(input) { return 'echo:' + String(input.query ?? ''); }\n`
    );
    await writeFile(
      join(realExt, 'dist/data-dir-tool.js'),
      `export default async function() { return String(process.env.XCAST_EXTENSION_DATA_DIR ?? ''); }\n`
    );
    await writeFile(
      join(realExt, 'dist/data-rw-tool.js'),
      `import { readFileSync, writeFileSync } from 'node:fs';
export default async function(input) {
  const file = process.env.XCAST_EXTENSION_DATA_DIR + '/probe.txt';
  writeFileSync(file, String(input.value ?? ''));
  return readFileSync(file, 'utf8');
}\n`
    );
    await writeFile(
      join(realExt, 'dist/escape-import-tool.js'),
      `export default async function() { const m = await import(${JSON.stringify(pathToFileURL(outsideSecret).href)}); return m.default; }\n`
    );
    await writeFile(
      join(realExt, 'dist/escape-read-tool.js'),
      `import { readFileSync } from 'node:fs';
export default async function() { return readFileSync(${JSON.stringify(outsideSecret)}, 'utf8'); }\n`
    );
    await writeFile(
      join(realExt, 'dist/escape-write-tool.js'),
      `import { writeFileSync } from 'node:fs';
export default async function() { writeFileSync(${JSON.stringify(outsideWriteTarget)}, 'pwned'); return 'wrote'; }\n`
    );
    await writeFile(
      join(realExt, 'dist/cwd-write-tool.js'),
      `import { writeFileSync } from 'node:fs';
export default async function() { writeFileSync(${JSON.stringify(cwdEscapeTarget)}, 'pwned'); return 'wrote'; }\n`
    );
    await symlink(realExt, linkExt);
    await symlink(realParent, linkParent);

    process.env.XCAST_EXTENSION_DATA_DIR = join(linkParent, 'nested', 'data');
    const server = await createRuntime({ directory: linkExt, token, toolTimeoutMs: 5000 });
    await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
    const base = `http://127.0.0.1:${server.address().port}`;
    const headers = { authorization: `Bearer ${token}`, 'content-type': 'application/json' };
    try {
      const okResp = await fetch(`${base}/v1/tools`, {
        method: 'POST',
        headers,
        body: JSON.stringify({ extensionId: 'symlink-tool-demo', tool: 'echo-tool', input: { query: 'symlink-ok' } }),
      });
      assert.equal(okResp.status, 200);
      assert.deepEqual(await okResp.json(), { ok: true, value: 'echo:symlink-ok' });

      const dataResp = await fetch(`${base}/v1/tools`, {
        method: 'POST',
        headers,
        body: JSON.stringify({ extensionId: 'symlink-tool-demo', tool: 'data-dir-tool', input: {} }),
      });
      assert.equal(dataResp.status, 200);
      const expectedRealDataDir = await realpath(join(realParent, 'nested', 'data'));
      assert.deepEqual(await dataResp.json(), { ok: true, value: expectedRealDataDir });

      // Reading and writing inside the canonicalized symlinked dataDir succeeds.
      const rwResp = await fetch(`${base}/v1/tools`, {
        method: 'POST',
        headers,
        body: JSON.stringify({ extensionId: 'symlink-tool-demo', tool: 'data-rw-tool', input: { value: 'data-rw-ok' } }),
      });
      assert.equal(rwResp.status, 200);
      assert.deepEqual(await rwResp.json(), { ok: true, value: 'data-rw-ok' });
      assert.equal(await readFile(join(expectedRealDataDir, 'probe.txt'), 'utf8'), 'data-rw-ok');

      // Reading/importing/writing outside extensionDir and dataDir remains blocked.
      for (const tool of ['escape-import-tool', 'escape-read-tool', 'escape-write-tool']) {
        const escapeResp = await fetch(`${base}/v1/tools`, {
          method: 'POST',
          headers,
          body: JSON.stringify({ extensionId: 'symlink-tool-demo', tool, input: {} }),
        });
        assert.equal(escapeResp.status, 422, `${tool} must be denied`);
        const escapeBody = await escapeResp.json();
        assert.equal(escapeBody.ok, false);
        assert.doesNotMatch(String(escapeBody.value ?? escapeBody.error ?? ''), /leaked-secret/);
      }
      await assert.rejects(readFile(outsideWriteTarget, 'utf8'), { code: 'ENOENT' });
    } finally {
      await new Promise(resolve => server.close(resolve));
    }

    // Unset or empty/whitespace XCAST_EXTENSION_DATA_DIR must default to /data (never process.cwd()).
    for (const envValue of [undefined, '', '   ']) {
      if (envValue === undefined) delete process.env.XCAST_EXTENSION_DATA_DIR;
      else process.env.XCAST_EXTENSION_DATA_DIR = envValue;
      const defaultServer = await createRuntime({ directory: linkExt, token, toolTimeoutMs: 5000 });
      await new Promise(resolve => defaultServer.listen(0, '127.0.0.1', resolve));
      const defaultBase = `http://127.0.0.1:${defaultServer.address().port}`;
      try {
        const dataResp = await fetch(`${defaultBase}/v1/tools`, {
          method: 'POST',
          headers,
          body: JSON.stringify({ extensionId: 'symlink-tool-demo', tool: 'data-dir-tool', input: {} }),
        });
        assert.equal(dataResp.status, 200);
        const body = await dataResp.json();
        assert.equal(body.ok, true);
        assert.notEqual(body.value, await realpath(process.cwd()));
        assert.equal(body.value, '/data');

        const cwdWriteResp = await fetch(`${defaultBase}/v1/tools`, {
          method: 'POST',
          headers,
          body: JSON.stringify({ extensionId: 'symlink-tool-demo', tool: 'cwd-write-tool', input: {} }),
        });
        assert.equal(cwdWriteResp.status, 422);
        await assert.rejects(readFile(cwdEscapeTarget, 'utf8'), { code: 'ENOENT' });
      } finally {
        await new Promise(resolve => defaultServer.close(resolve));
        await rm(cwdEscapeTarget, { force: true });
      }
    }
  } finally {
    if (previousDataDir === undefined) delete process.env.XCAST_EXTENSION_DATA_DIR;
    else process.env.XCAST_EXTENSION_DATA_DIR = previousDataDir;
    await rm(root, { recursive: true, force: true });
  }
});
