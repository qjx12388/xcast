import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import React from './node_modules/react/index.js';
import { Color, Icon, Image, List, ViewSession, configureRuntime } from './sdk.mjs';
import { withCache, getProgressIcon, getAvatarIcon, getFavicon } from './utils.mjs';

async function isolated(run) {
  const directory = await mkdtemp(join(tmpdir(), 'xcast-helper-test-'));
  const previous = process.env.XCAST_DATA_DIR;
  process.env.XCAST_DATA_DIR = directory;
  configureRuntime({ root: directory, command: { name: 'helpers' }, manifest: { name: 'helpers' } });
  try { await run(directory); }
  finally {
    if (previous === undefined) delete process.env.XCAST_DATA_DIR;
    else process.env.XCAST_DATA_DIR = previous;
    await rm(directory, { recursive: true, force: true });
  }
}

test('withCache retains Date/Buffer, caches falsy/undefined results, clears the function namespace', async () => isolated(async () => {
  let calls = 0;
  const fn = async kind => { calls++; return kind === 'typed' ? { date: new Date('2026-01-01'), bytes: Buffer.from([0, 255]), nested: [new Date('2025-01-01')] } : kind; };
  const cached = withCache(fn);
  const first = await cached('typed');
  const second = await cached('typed');
  assert.deepEqual(second, first);
  assert.ok(second.date instanceof Date);
  assert.ok(Buffer.isBuffer(second.bytes));
  for (const value of [undefined, null, false, 0, '']) {
    assert.equal(await cached(value), value);
    assert.equal(await cached(value), value);
  }
  assert.equal(calls, 6);
  const sameFunction = withCache(fn);
  assert.deepEqual(await sameFunction('typed'), first);
  assert.equal(calls, 6);
  sameFunction.clearCache();
  await cached('typed');
  assert.equal(calls, 7);
}));

test('withCache expires, validates, isolates suffixes and never caches rejection', async () => isolated(async () => {
  let calls = 0, valid = true, fail = false;
  const fn = async () => { calls++; if (fail) throw new Error('provider failed'); return calls; };
  const originalNow = Date.now;
  let now = 1_000;
  Date.now = () => now;
  try {
    const cached = withCache(fn, { maxAge: 100, validate: () => valid });
    assert.equal(await cached(), 1);
    now += 100;
    assert.equal(await cached(), 1);
    now++;
    assert.equal(await cached(), 2);
    valid = false;
    assert.equal(await cached(), 3);
    valid = true;
    assert.equal(await withCache(fn, { internal_cacheKeySuffix: 'separate' })(), 4);
    assert.equal(await cached(), 3);
    cached.clearCache();
    fail = true;
    await assert.rejects(cached(), /provider failed/);
    fail = false;
    assert.equal(await cached(), 6);
    now += 10_000;
    assert.equal(await withCache(fn, { maxAge: 0 })(), 6);
  } finally { Date.now = originalNow; }
}));

test('withCache keys distinguish argument types, preserve object order independence and accept cycles', async () => isolated(async () => {
  let calls = 0;
  const cached = withCache(async () => ++calls);
  for (const args of [[], [null], [undefined], [NaN], ['NaN'], [0], [-0], [1n], [1],
    [new Date('2026-01-01')], ['2026-01-01T00:00:00.000Z'], [Buffer.from('x')], ['x'],
    [new Map([['a', 1]])], [new Set([1])], [{}], [[undefined]], [Array(1)]]) await cached(...args);
  assert.equal(calls, 18);
  const first = await cached({ a: 1, b: 2 });
  assert.equal(await cached({ b: 2, a: 1 }), first);
  const a = {}, b = {}; a.self = a; b.self = b;
  assert.equal(await cached(a), await cached(b));
}));

test('withCache survives a fresh worker process', async () => isolated(async directory => {
  const script = `import {configureRuntime} from './sdk.mjs';
import {withCache} from './utils.mjs';
configureRuntime({root:process.env.XCAST_DATA_DIR,command:{name:'helpers'},manifest:{name:'helpers'}});
const cached=withCache(async ()=>process.env.TEST_RESULT);
console.log(await cached());`;
  for (const [value, expected] of [['first', 'first'], ['second', 'first']]) {
    const result = spawnSync(process.execPath, ['--input-type=module', '-e', script], {
      cwd: new URL('.', import.meta.url), encoding: 'utf8', env: { ...process.env, XCAST_DATA_DIR: directory, TEST_RESULT: value },
    });
    assert.equal(result.status, 0, result.stderr);
    assert.equal(result.stdout.trim(), expected);
  }
}));

const svg = icon => decodeURIComponent(icon.slice('data:image/svg+xml,'.length));
test('progress icons represent empty, partial and full rings with semantic colors and escaped attributes', () => {
  assert.doesNotMatch(svg(getProgressIcon(0)), /<path/);
  assert.match(svg(getProgressIcon(0.25, Color.Blue)), /stroke="#4a9fff"/);
  assert.match(svg(getProgressIcon(0.25)), /A 40 40 0 0 0 50 10/);
  assert.match(svg(getProgressIcon(0.75)), /A 40 40 0 1 0 50 10/);
  const full = svg(getProgressIcon(1));
  assert.match(full, /stroke="#f36b6b" opacity="1"/);
  assert.doesNotMatch(full, /<path/);
  const escaped = svg(getProgressIcon(0.5, 'red"/><script>bad</script>', { backgroundOpacity: 0.2 }));
  assert.doesNotMatch(escaped, /<script>/);
  assert.match(escaped, /opacity="0.2"/);
});

test('avatar icons preserve Unicode initials, stable colors, gradient options and XML escaping', () => {
  assert.match(svg(getAvatarIcon('  Ada Lovelace  ')), />AL<\/text>/);
  assert.match(svg(getAvatarIcon('李 小龙')), />李小<\/text>/);
  assert.match(svg(getAvatarIcon('😀 User')), />😀U<\/text>/);
  assert.equal(getAvatarIcon('Ada Lovelace'), getAvatarIcon('Ada Lovelace'));
  assert.match(svg(getAvatarIcon('A')), /linearGradient/);
  const flat = svg(getAvatarIcon('< &', { gradient: false, background: '#123456' }));
  assert.match(flat, /fill="#123456"/);
  assert.match(flat, /&lt;&amp;/);
  assert.doesNotMatch(flat, /linearGradient/);
  assert.doesNotMatch(svg(getAvatarIcon('')), /<text/);
});

test('favicons expose host-only public URLs and preserve fallback/mask across providers', () => {
  const previous = process.env.FAVICON_PROVIDER;
  try {
    delete process.env.FAVICON_PROVIDER;
    const options = { fallback: Icon.Globe, mask: Image.Mask.Circle, size: 32 };
    const fallback = getFavicon('https://user:secret@example.com/private?token=secret', options);
    assert.deepEqual(fallback, { source: 'https://icons.duckduckgo.com/ip3/example.com.ico', fallback: Icon.Globe, mask: Image.Mask.Circle });
    assert.equal(getFavicon('example.com').source, fallback.source);
    for (const provider of ['google', 'raycast', 'legacy']) {
      process.env.FAVICON_PROVIDER = provider;
      const icon = getFavicon(new URL('https://example.com/path'), options);
      assert.match(icon.source, /example.com/);
      assert.match(icon.source, /(?:size|sz)=32/);
      assert.equal(icon.fallback, options.fallback);
    }
    process.env.FAVICON_PROVIDER = 'duckDuckGo';
    assert.equal(getFavicon('example.com', options).source, fallback.source);
    for (const provider of ['none', 'apple']) {
      process.env.FAVICON_PROVIDER = provider;
      assert.deepEqual(getFavicon('example.com', options), { source: Icon.Globe, mask: Image.Mask.Circle });
    }
    assert.equal(getFavicon('http://['), Icon.Link);
  } finally {
    if (previous === undefined) delete process.env.FAVICON_PROVIDER;
    else process.env.FAVICON_PROVIDER = previous;
  }
});

test('helper icons travel through real React List image normalization', async () => {
  const icons = [getProgressIcon(.7), getAvatarIcon('Test User'), getFavicon('example.com', { mask: Image.Mask.Circle })];
  function Screen() { return React.createElement(List, null,
    icons.map((icon, index) => React.createElement(List.Item, { key: index, title: String(index), icon }))); }
  const session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    const items = session.snapshot().items;
    assert.equal(items[0].icon, icons[0]);
    assert.equal(items[1].icon, icons[1]);
    assert.equal(items[2].icon, icons[2].source);
    assert.equal(items[2].icon_fallback, Icon.Link);
    assert.equal(items[2].icon_mask, Image.Mask.Circle);
  } finally { session.stop(); }
});
