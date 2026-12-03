import test from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { readManifest } from '../../bridge/manifest.mjs';
import { searchPackages } from './dist/api.mjs';
import { lookupPackageText } from './dist/lookup-package.js';

test('npm-registry manifest declares view, menu-bar interval, and AI tool', async () => {
  const manifest = await readManifest(fileURLToPath(new URL('./', import.meta.url)));
  assert.equal(manifest.name, 'npm-registry');
  assert.equal(manifest.commands.length, 2);
  assert.equal(manifest.commands[1].mode, 'menu-bar');
  assert.equal(manifest.commands[1].intervalSeconds, 300);
  assert.equal(manifest.tools[0].name, 'lookup-package');
});

test('searchPackages validates names, URLs, limits, and rate limits without account', async () => {
  assert.deepEqual(await searchPackages('   ', undefined, () => { throw new Error('unexpected fetch'); }), []);
  const items = await searchPackages('@xcast/sdk', undefined, async (url) => {
    assert.equal(url.origin, 'https://registry.npmjs.org');
    assert.equal(url.searchParams.get('text'), '@xcast/sdk');
    return Response.json({
      objects: [
        { package: { name: '@xcast/sdk', version: '0.1.0', description: 'XCast SDK' } },
        { package: { name: '../escape', version: '1.0.0' } },
        { package: { name: 'BADCAPS', version: '1.0.0' } },
      ],
    });
  });
  assert.deepEqual(items, [{
    id: '@xcast/sdk',
    title: '@xcast/sdk',
    version: '0.1.0',
    subtitle: 'XCast SDK',
    url: 'https://www.npmjs.com/package/%40xcast/sdk',
  }]);
  await assert.rejects(searchPackages('x', undefined, async () => new Response('', { status: 429 })), /rate limit/);
  await assert.rejects(searchPackages('x', undefined, async () => new Response('a'.repeat(512 * 1024 + 1))), /too large/);
  await assert.rejects(searchPackages('x'.repeat(257)), /256/);
});

test('lookup-package tool formats bounded output', async () => {
  await assert.rejects(lookupPackageText({ query: '' }), /query is required/);
  const text = await lookupPackageText({ query: 'react' }, async () =>
    Response.json({ objects: [{ package: { name: 'react', version: '19.0.0', description: 'UI library' } }] }),
  );
  assert.match(text, /react@19\.0\.0/);
  assert.match(text, /https:\/\/www\.npmjs\.com\/package\/react/);
});
