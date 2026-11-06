import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { configureRuntime, LaunchType } from './sdk.mjs';
import { createDeeplink, DeeplinkType } from './utils.mjs';

test('extension deeplinks round-trip typed launch properties with the XCast identity', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-deeplink-'));
  try {
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'notes', author: 'A B', owner: 'team' }));
    configureRuntime({ root, manifest: { name: 'notes' }, command: { name: 'show' } });
    const url = new URL(createDeeplink({ command: 'show', launchType: LaunchType.Background,
      arguments: { query: 'a&b+c 中文' }, context: { count: 2, nested: [true] }, fallbackText: 'hello world' }));
    assert.equal(url.protocol, 'xcast:');
    assert.equal(url.pathname, '/team/notes/show');
    assert.equal(url.searchParams.get('launchType'), 'background');
    assert.deepEqual(JSON.parse(url.searchParams.get('arguments')), { query: 'a&b+c 中文' });
    assert.deepEqual(JSON.parse(url.searchParams.get('context')), { count: 2, nested: [true] });
    assert.equal(url.searchParams.get('fallbackText'), 'hello world');
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'notes', author: { name: 'A B' } }));
    assert.equal(new URL(createDeeplink({ command: 'show' })).pathname, '/A%20B/notes/show');
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'notes' }));
    assert.equal(new URL(createDeeplink({ command: 'show' })).pathname, '/local/notes/show');
  } finally { await rm(root, { recursive: true, force: true }); }
});

test('external and script links encode identity and repeated arguments without reading local files', () => {
  configureRuntime({ root: '/does-not-exist', manifest: { name: 'unused' }, command: { name: 'unused' } });
  const external = new URL(createDeeplink({ ownerOrAuthorName: 'Other Team', extensionName: 'notes', command: 'show' }));
  assert.equal(external.pathname, '/Other%20Team/notes/show');
  const script = new URL(createDeeplink({ type: DeeplinkType.ScriptCommand, command: 'hello world', arguments: ['$(touch no)', 'a&b', ''] }));
  assert.equal(script.hostname, 'script-commands');
  assert.equal(script.pathname, '/hello%20world');
  assert.deepEqual(script.searchParams.getAll('arguments'), ['$(touch no)', 'a&b', '']);
});

test('deeplink helper rejects invalid identities and launch properties', () => {
  const base = { ownerOrAuthorName: 'test', extensionName: 'notes', command: 'show' };
  for (const change of [{ command: '../bad' }, { extensionName: undefined }, { command: '' }, { command: '\0' },
    { type: 'invalid' }, { launchType: 'foreground' }, { context: [] }, { arguments: { q: 1 } }, { fallbackText: 1 }]) {
    assert.throws(() => createDeeplink({ ...base, ...change }));
  }
  assert.throws(() => createDeeplink({ ...base, context: { huge: 'x'.repeat(65536) } }), /64 KiB/);
  assert.throws(() => createDeeplink({ type: DeeplinkType.ScriptCommand, command: 'show', arguments: [1] }));
});
