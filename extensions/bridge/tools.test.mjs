import test from 'node:test';
import assert from 'node:assert/strict';
import { normalizeConfirmation, normalizeMentionItems, normalizeToolInput, normalizeToolResult, resolveConfirmation, toolModuleName } from './tools.mjs';

test('tool contracts validate confirmation, input and result', () => {
  assert.deepEqual(normalizeToolInput(undefined), {});
  assert.deepEqual(normalizeConfirmation({ style: 'destructive', message: 'Delete', info: [{ name: 'item', value: 'x' }] }),
    { style: 'destructive', message: 'Delete', info: [{ name: 'item', value: 'x' }] });
  assert.deepEqual(normalizeConfirmation({ image: { fileIcon: '/tmp/item.txt' } }),
    { image: { fileIcon: '/tmp/item.txt' } });
  assert.deepEqual(normalizeConfirmation({ image: 'https://example.com/item.png' }),
    { image: 'https://example.com/item.png' });
  assert.equal(normalizeConfirmation(undefined), undefined);
  assert.throws(() => normalizeToolInput([]), /object/);
  assert.throws(() => normalizeConfirmation({ style: 'bad' }), /style/);
  assert.throws(() => normalizeConfirmation({ image: { url: 'https://example.com/item.png' } }), /image/);
  assert.throws(() => normalizeConfirmation({ info: [{ name: 'item', value: 1 }] }), /info/);
  assert.throws(() => normalizeConfirmation({ image: { fileIcon: 1 } }), /image/);
  assert.deepEqual(normalizeToolResult({ text: 'ok', mimeType: 'text/markdown' }), { text: 'ok', mimeType: 'text/markdown' });
  assert.throws(() => normalizeToolResult({ text: 1 }), /tool result/);
});

test('mention results are bounded and require a resource', () => {
  assert.deepEqual(normalizeMentionItems([{ title: 'One', uri: 'x' }]), [{ title: 'One', uri: 'x' }]);
  assert.deepEqual(normalizeMentionItems({ items: [{ title: 'Wrapped', uri: 'x://1', description: 'desc', icon: 'icon.png' }] }),
    [{ title: 'Wrapped', uri: 'x://1', description: 'desc', icon: 'icon.png' }]);
  assert.deepEqual(normalizeMentionItems({ items: [] }), []);
  assert.deepEqual(normalizeMentionItems([{ title: 'One', content: 'x', description: 'desc', icon: 'icon.png' }]),
    [{ title: 'One', content: 'x', description: 'desc', icon: 'icon.png' }]);
  assert.throws(() => normalizeMentionItems({ items: 'bad' }), /50/);
  assert.throws(() => normalizeMentionItems({}), /50/);
  assert.throws(() => normalizeMentionItems({ items: [{ title: 'Missing' }] }), /uri or content/);
  assert.throws(() => normalizeMentionItems([{ title: 'Missing' }]), /uri or content/);
  assert.throws(() => normalizeMentionItems([{ title: 'One', uri: 'x', description: 1 }]), /description/);
  assert.throws(() => normalizeMentionItems([{ title: 'One', uri: 'x', icon: { fileIcon: '/tmp/x' } }]), /icon/);
  assert.throws(() => normalizeMentionItems(Array.from({ length: 51 }, (_, i) => ({ title: String(i), content: 'x' }))), /50/);
  assert.throws(() => normalizeMentionItems({ items: Array.from({ length: 51 }, (_, i) => ({ title: String(i), content: 'x' })) }), /50/);
});

test('toolModuleName allows safe non-traversal dotted names and rejects traversal', () => {
  assert.equal(toolModuleName('search-issues'), 'search-issues');
  assert.equal(toolModuleName('search.v2'), 'search.v2');
  assert.equal(toolModuleName('read_item.1'), 'read_item.1');
  for (const bad of ['', '.', '..', '.hidden', 'trailing.', 'a..b', '../escape', 'a/b', 'a\\b']) {
    assert.throws(() => toolModuleName(bad), /invalid tool name/);
  }
});

test('confirmation approval is request-id scoped and cancellation rejects', async () => {
  const pending = new Map();
  let approved = false;
  const completion = new Promise((resolve, reject) => pending.set('ok', { resolve: () => { approved = true; resolve(); }, reject }));
  assert.throws(() => resolveConfirmation('missing', pending, true), /unknown/);
  resolveConfirmation('ok', pending, true);
  await completion;
  assert.equal(approved, true);
  await assert.rejects(new Promise((resolve, reject) => { pending.set('cancel', { resolve, reject }); resolveConfirmation('cancel', pending, false); }), /cancelled/);
});

