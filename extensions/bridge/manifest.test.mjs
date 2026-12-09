import assert from 'node:assert/strict';
import { mkdtemp, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { parseInterval, readManifest } from './manifest.mjs';

test('accepts a no-view command and rejects duplicate names', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-extension-'));
  try {
    const manifest = { name: 'sample', commands: [{ name: 'hello', mode: 'no-view' }] };
    await writeFile(join(root, 'package.json'), JSON.stringify(manifest));
    assert.deepEqual((await readManifest(root)).commands[0], { name: 'hello', title: 'hello', mode: 'no-view' });
    manifest.commands.push({ name: 'hello', mode: 'no-view' });
    await writeFile(join(root, 'package.json'), JSON.stringify(manifest));
    await assert.rejects(readManifest(root), /duplicate/);
  } finally {
    await rm(root, { recursive: true });
  }
});

test('preserves extension and command preference declarations', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-preferences-'));
  try {
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'sample', author: { name: 'Ada' },
      preferences: [{ name: 'region', type: 'textfield', default: 'west' }],
      commands: [{ name: 'search', mode: 'view', preferences: [{ name: 'count', type: 'textfield', default: '5' }] }] }));
    const manifest = await readManifest(root);
    assert.equal(manifest.author, 'Ada');
    assert.equal(manifest.preferences[0].default, 'west');
    assert.equal(manifest.commands[0].preferences[0].default, '5');
  } finally { await rm(root, { recursive: true }); }
});

test('preserves Raycast command metadata and parses background intervals', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-interval-'));
  try {
    await writeFile(join(root, 'package.json'), JSON.stringify({
      name: 'sample', title: 'Sample', description: 'desc', icon: 'icon.png', author: 'ada',
      platforms: ['macOS'], categories: ['Productivity'], keywords: ['notes'], owner: 'team', license: 'MIT', external: ['sharp'],
      commands: [{ name: 'sync', title: 'Sync', subtitle: 'Cloud', description: 'Sync data',
        icon: 'sync.png', keywords: ['pull'], mode: 'no-view', interval: '5m', disabledByDefault: true }],
    }));
    const manifest = await readManifest(root);
    assert.equal(manifest.description, 'desc');
    assert.deepEqual(manifest.platforms, ['macOS']);
    assert.equal(manifest.license, 'MIT');
    assert.deepEqual(manifest.external, ['sharp']);
    assert.deepEqual(manifest.commands[0], {
      name: 'sync', title: 'Sync', subtitle: 'Cloud', description: 'Sync data', icon: 'sync.png',
      mode: 'no-view', interval: '5m', intervalSeconds: 300, disabledByDefault: true,
      keywords: ['pull'],
    });
  } finally { await rm(root, { recursive: true }); }
});

test('enforces the documented one-minute interval floor and command modes', () => {
  assert.deepEqual(parseInterval('1m'), { value: '1m', seconds: 60 });
  assert.deepEqual(parseInterval('2h'), { value: '2h', seconds: 7200 });
  assert.throws(() => parseInterval('59s'), /at least 1m/);
  assert.throws(() => parseInterval('0m'), /at least 1m/);
  assert.throws(() => parseInterval('1w'), /number followed/);
});

test('rejects intervals on view commands', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-interval-view-'));
  try {
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'sample', commands: [
      { name: 'view', mode: 'view', interval: '1m' },
    ] }));
    await assert.rejects(readManifest(root), /requires no-view or menu-bar/);
  } finally { await rm(root, { recursive: true }); }
});

test('normalizes extension AI model provider entrypoints', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-ai-provider-manifest-'));
  try {
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'sample', ai: { modelProvider: 'local_models' }, commands: [] }));
    assert.deepEqual((await readManifest(root)).ai, { modelProvider: 'local_models' });
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'sample', ai: { modelProvider: '../escape' }, commands: [] }));
    await assert.rejects(readManifest(root), /modelProvider/);
  } finally { await rm(root, { recursive: true }); }
});

test('normalizes official tool metadata and resource provider entrypoint', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-tools-manifest-'));
  try {
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'sample', resourceProvider: 'read_item', tools: [
      { name: 'search', title: 'Search', description: 'Find items', icon: 'magnifying-glass.png',
        keywords: ['lookup', 'find'],
        functionalities: ['AI mention search', 'AI tool'],
        preferences: [{ name: 'api.key', type: 'password', title: 'API Key', required: true }],
        inputSchema: { type: 'object' } },
    ], commands: [] }));
    const manifest = await readManifest(root);
    assert.equal(manifest.resourceProvider, 'read_item');
    assert.deepEqual(manifest.tools, [{
      name: 'search', title: 'Search', description: 'Find items', icon: 'magnifying-glass.png',
      keywords: ['lookup', 'find'],
      functionalities: ['AI mention search', 'AI tool'],
      preferences: [{ name: 'api.key', type: 'password', title: 'API Key', required: true }],
    }]);
    // inputSchema is not a Raycast manifest Tool property; schemas are inferred from entrypoint analysis.
    assert.equal(manifest.tools[0].inputSchema, undefined);
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'sample', resourceProvider: 'read.item', commands: [] }));
    assert.equal((await readManifest(root)).resourceProvider, 'read.item');
    for (const bad of ['../escape', 'read..item', '.hidden', 'read.', 'a/b', 'a\\b']) {
      await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'sample', resourceProvider: bad, commands: [] }));
      await assert.rejects(readManifest(root), /resourceProvider/);
    }
  } finally { await rm(root, { recursive: true }); }
});

test('validates argument and preference schemas without dropping declarations', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-schema-'));
  try {
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'sample', commands: [{ name: 'run', mode: 'view',
      arguments: [{ name: 'kind', type: 'dropdown', placeholder: 'Choose', data: [{ title: 'One', value: 'one' }] }],
      preferences: [{ name: 'enabled', type: 'checkbox', label: 'Enabled', required: false }] }] }));
    const command = (await readManifest(root)).commands[0];
    assert.equal(command.arguments[0].data[0].value, 'one');
    assert.equal(command.preferences[0].required, false);
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'sample', commands: [{ name: 'run', mode: 'view',
      arguments: [{ name: 'kind', type: 'dropdown', data: [{ title: 'Missing value' }] }] }] }));
    await assert.rejects(readManifest(root), /dropdown data/);
  } finally { await rm(root, { recursive: true }); }
});

test('rejects malformed platform, tool metadata, and command flags', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-schema-invalid-'));
  try {
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'sample', platforms: ['Linux'], commands: [] }));
    await assert.rejects(readManifest(root), /platforms/);
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'sample', commands: [{ name: 'run', mode: 'view', disabledByDefault: 'yes' }] }));
    await assert.rejects(readManifest(root), /disabledByDefault/);
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'sample', tools: [{ name: 'tool', functionalities: ['unknown'] }], commands: [] }));
    await assert.rejects(readManifest(root), /functionalities/);
  } finally { await rm(root, { recursive: true }); }
});

test('validates official access, title, and platform-specific preference defaults', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-defaults-'));
  try {
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'sample', title: 'Sample', access: 'private',
      preferences: [
        { name: 'enabled', type: 'checkbox', default: { macOS: true, Windows: false } },
        { name: 'region', type: 'dropdown', data: [{ title: 'West', value: 'west' }], default: { macOS: 'west' } },
      ], commands: [] }));
    const manifest = await readManifest(root);
    assert.equal(manifest.access, 'private');
    assert.deepEqual(manifest.preferences[0].default, { macOS: true, Windows: false });
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'sample', title: 42, commands: [] }));
    await assert.rejects(readManifest(root), /title/);
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'sample', access: 'team', commands: [] }));
    await assert.rejects(readManifest(root), /access/);
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'sample', preferences: [
      { name: 'enabled', type: 'checkbox', default: 'yes' },
    ], commands: [] }));
    await assert.rejects(readManifest(root), /default/);
  } finally { await rm(root, { recursive: true }); }
});

test('rejects malformed optional metadata and argument defaults', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-manifest-optionals-'));
  try {
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'sample', description: 42, commands: [] }));
    await assert.rejects(readManifest(root), /description/);
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'sample', author: {}, commands: [] }));
    await assert.rejects(readManifest(root), /author/);
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'sample', commands: [{ name: 'run', mode: 'view',
      arguments: [{ name: 'kind', type: 'dropdown', data: [{ title: 'One', value: 'one' }], default: 'missing' }] }] }));
    await assert.rejects(readManifest(root), /default/);
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'sample', commands: [{ name: 'run', mode: 'view',
      arguments: [{ name: 'first', type: 'text' }, { name: 'first', type: 'text' }] }] }));
    await assert.rejects(readManifest(root), /duplicate/);
  } finally { await rm(root, { recursive: true }); }
});

test('allows command-less manifests when tools, resourceProvider, or ai are present and tolerates widgets', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-commandless-'));
  try {
    await writeFile(join(root, 'package.json'), JSON.stringify({
      name: 'ai-only',
      ai: { mcp: { url: 'https://example.com/mcp', type: 'http' }, modelProvider: 'models.v2' },
    }));
    const aiManifest = await readManifest(root);
    assert.deepEqual(aiManifest.commands, []);
    assert.equal(aiManifest.ai.modelProvider, 'models.v2');

    await writeFile(join(root, 'package.json'), JSON.stringify({
      name: 'tools-only',
      tools: [{ name: 'search.v2', functionalities: ['AI tool'], keywords: ['find'] }],
    }));
    const toolsManifest = await readManifest(root);
    assert.deepEqual(toolsManifest.commands, []);
    assert.equal(toolsManifest.tools[0].name, 'search.v2');
    assert.deepEqual(toolsManifest.tools[0].functionalities, ['AI tool']);

    await writeFile(join(root, 'package.json'), JSON.stringify({
      name: 'resource-only',
      resourceProvider: 'read.resource',
    }));
    const resourceManifest = await readManifest(root);
    assert.deepEqual(resourceManifest.commands, []);
    assert.equal(resourceManifest.resourceProvider, 'read.resource');

    await writeFile(join(root, 'package.json'), JSON.stringify({
      name: 'with-widgets',
      commands: [{ name: 'main.v1', mode: 'view',
        arguments: [{ name: 'query.text', type: 'text' }],
        preferences: [{ name: 'host.url', type: 'textfield', default: 'https://example.com' }] }],
      widgets: [
        { name: 'status.widget', title: 'Status', description: 'Shows status', interval: '5m', experimentalProp: true },
        { name: '../evil', title: 'Ignored traversal' },
      ],
    }));
    const widgetManifest = await readManifest(root);
    assert.equal(widgetManifest.commands[0].name, 'main.v1');
    assert.equal(widgetManifest.commands[0].arguments[0].name, 'query.text');
    assert.equal(widgetManifest.commands[0].preferences[0].name, 'host.url');
    assert.deepEqual(widgetManifest.widgets, [{
      name: 'status.widget', title: 'Status', description: 'Shows status', interval: '5m',
    }]);

    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'empty' }));
    await assert.rejects(readManifest(root), /commands/);

    for (const bad of ['..', 'a..b', '.hidden', 'trailing.', 'a/b', 'a\\b']) {
      await writeFile(join(root, 'package.json'), JSON.stringify({
        name: 'bad-names', commands: [{ name: bad, mode: 'view' }],
      }));
      await assert.rejects(readManifest(root), /invalid command name/);
      await writeFile(join(root, 'package.json'), JSON.stringify({
        name: 'bad-names', tools: [{ name: bad }],
      }));
      await assert.rejects(readManifest(root), /invalid tool declaration/);
      await writeFile(join(root, 'package.json'), JSON.stringify({
        name: 'bad-names', commands: [], preferences: [{ name: bad, type: 'textfield' }],
      }));
      await assert.rejects(readManifest(root), /entrypoint name/);
      await writeFile(join(root, 'package.json'), JSON.stringify({
        name: 'bad-names', commands: [{ name: 'ok', mode: 'view', arguments: [{ name: bad, type: 'text' }] }],
      }));
      await assert.rejects(readManifest(root), /entrypoint name/);
      await writeFile(join(root, 'package.json'), JSON.stringify({
        name: 'bad-names', ai: { modelProvider: bad },
      }));
      await assert.rejects(readManifest(root), /modelProvider/);
    }
  } finally { await rm(root, { recursive: true }); }
});
