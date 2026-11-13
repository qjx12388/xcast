import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { createExtension } from './create-extension.mjs';

test('creates a permission-free SDK extension and never overwrites existing work', async () => {
  const root = await mkdtemp(path.join(os.tmpdir(), 'xcast-scaffold-'));
  try {
    const directory = await createExtension(root, 'my-tools');
    const manifest = JSON.parse(await readFile(path.join(directory, 'package.json')));
    assert.equal(manifest.commands[0].name, 'hello');
    assert.deepEqual(manifest.xcastPermissions, []);
    const source = await readFile(path.join(directory, 'dist/hello.js'), 'utf8');
    assert.match(source, /@xcast\/sdk/);
    await assert.rejects(createExtension(root, 'my-tools'), /EEXIST/);
    assert.equal(await readFile(path.join(directory, 'dist/hello.js'), 'utf8'), source);
    for (const name of ['../escape', '', '/absolute', 'UPPER', 'a/b']) await assert.rejects(createExtension(root, name), /lowercase/);
  } finally { await rm(root, { recursive: true, force: true }); }
});

test('rejects registries outside loopback or with embedded credentials', async () => {
  const root = await mkdtemp(path.join(os.tmpdir(), 'xcast-scaffold-'));
  try {
    for (const registry of ['https://registry.npmjs.org', 'http://example.invalid', 'http://user:key@localhost:4873', 'http://localhost:4873/path', 'http://localhost:4873/?key=x', 'http://localhost:4873/#x']) {
      await assert.rejects(createExtension(root, 'invalid', registry), /loopback/);
    }
    // Validation must happen before creating an extension directory.
    await createExtension(root, 'invalid');
  } finally { await rm(root, { recursive: true, force: true }); }
});
