import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';

const source = readFileSync(new URL('./service-worker.js', import.meta.url), 'utf8');

function fixture() {
  const injections = [];
  const queries = [];
  const removed = [];
  const ports = [];
  const timers = [];
  const calls = { bodyReads: 0 };
  const text = value => ({ nodeType: 3, textContent: value });
  const paragraph = { nodeType: 1, tagName: 'P', childNodes: [text('Selected text')], outerHTML: '<p>Selected text</p>', innerText: 'Selected text' };
  const article = { nodeType: 1, tagName: 'ARTICLE', childNodes: [text('Other text')], outerHTML: '<article>Other text</article>', innerText: 'Other text' };
  const body = { nodeType: 1, tagName: 'BODY', childNodes: [article, paragraph], innerText: 'Other text Selected text' };
  const document = {
    documentElement: { nodeType: 1, tagName: 'HTML', childNodes: [body], outerHTML: '<html>Page</html>' },
    get body() { calls.bodyReads++; return body; },
    querySelector(selector) {
      if (selector === '[') throw new SyntaxError('invalid selector');
      if (selector === '.selected') return paragraph;
      if (selector === 'article, main, [role="main"]') return article;
      return null;
    },
  };
  let context;
  const chrome = {
    runtime: { connectNative: () => {
      const port = {
        messages: [],
        onMessage: { addListener(listener) { port.message = listener; } },
        onDisconnect: { addListener(listener) { port.disconnect = listener; } },
        postMessage(message) { port.messages.push(message); },
      };
      ports.push(port);
      return port;
    } },
    tabs: {
      query: async options => { queries.push(options); return [{ id: queries.length === 1 ? 7 : 8 }]; },
      get: async id => ({ id }),
      remove: async id => { removed.push(id); },
    },
    scripting: { executeScript: async options => {
      injections.push(options);
      const injected = vm.runInContext(`(${options.func.toString()})`, context);
      return [{ result: injected(...options.args) }];
    } },
  };
  context = vm.createContext({ chrome, document, Node: { TEXT_NODE: 3, ELEMENT_NODE: 1 }, TextEncoder, setTimeout: callback => timers.push(callback) });
  vm.runInContext(source, context);
  return { context, injections, queries, removed, ports, timers, calls };
}

test('single content extraction keeps its default and uses serializable arguments', async () => {
  const f = fixture();
  const result = await vm.runInContext('getContent({ format: "markdown" })', f.context);
  assert.equal(result, 'Other text');
  assert.deepEqual(JSON.parse(JSON.stringify(f.injections[0].args)), [[{ cssSelector: null, format: 'markdown' }], null]);
  assert.equal(await vm.runInContext('getContent({ tabId: 10 })', f.context), '<html>Page</html>');
  assert.equal(f.injections[1].target.tabId, 10);
});

test('batch uses one active tab and extracts selected Markdown, text and HTML in order', async () => {
  const f = fixture();
  const result = await vm.runInContext(`getContentBatch({ requests: [
    { format: 'markdown', cssSelector: '.selected' },
    { format: 'text', cssSelector: '.selected' },
    { format: 'html' },
  ] })`, f.context);
  assert.deepEqual(Array.from(result), ['Selected text', 'Selected text', '<html>Page</html>']);
  assert.equal(f.queries.length, 1);
  assert.deepEqual(JSON.parse(JSON.stringify(f.queries[0])), { active: true, lastFocusedWindow: true });
  assert.equal(f.injections.length, 1);
  assert.equal(f.injections[0].target.tabId, 7);
});

test('batch validates every request before browser access and every selector before extraction', async () => {
  const f = fixture();
  for (const requests of [
    '[{format:"text"}, {format:"xml"}]',
    '[{format:"text"}, {cssSelector:5}]',
    '[{format:"text"}, {tabId:1}]',
    '[]',
    'Array.from({length:129}, () => ({format:"text"}))',
  ]) {
    await assert.rejects(vm.runInContext(`getContentBatch({requests: ${requests}})`, f.context));
  }
  assert.equal(f.queries.length, 0);
  assert.equal(f.injections.length, 0);
  await assert.rejects(vm.runInContext(`getContentBatch({ requests: [
    {format: 'text'}, {format: 'html', cssSelector: '['}
  ] })`, f.context), /invalid selector/);
  assert.equal(f.calls.bodyReads, 0);
});

test('batch rejects oversized UTF-8 content and reports errors through the port', async () => {
  const f = fixture();
  vm.runInContext('document.documentElement.outerHTML = "é".repeat(20001)', f.context);
  await f.ports[0].message({ id: 'large', method: 'get_content_batch', options: { requests: [{format: 'html'}] } });
  assert.equal(f.ports[0].messages[0].ok, false);
  assert.match(f.ports[0].messages[0].error, /40000 bytes/);
});

test('a response from a disconnected port cannot be sent to its replacement', async () => {
  const f = fixture();
  let finish;
  f.context.chrome.tabs.query = () => new Promise(resolve => { finish = resolve; });
  const pending = f.ports[0].message({ id: 'old', method: 'get_tabs' });
  f.ports[0].disconnect();
  f.timers[0]();
  finish([{ id: 7, url: 'https://example.test/' }]);
  await pending;
  assert.equal(f.ports[0].messages.length, 0);
  assert.equal(f.ports[1].messages.length, 0);
});

test('close_tab removes valid tabId and rejects invalid inputs', async () => {
  const f = fixture();
  await f.ports[0].message({ id: 'close-ok', method: 'close_tab', options: { tabId: 7 } });
  assert.deepEqual(f.removed, [7]);
  assert.equal(f.ports[0].messages[0].ok, true);
  assert.deepEqual(JSON.parse(JSON.stringify(f.ports[0].messages[0].value)), { closed: true, tabId: 7 });

  for (const [idx, bad] of [{}, { tabId: -1 }, { tabId: '7' }, { tabId: null }].entries()) {
    await f.ports[0].message({ id: `close-bad-${idx}`, method: 'close_tab', options: bad });
    const msg = f.ports[0].messages[idx + 1];
    assert.equal(msg.ok, false);
    assert.match(msg.error, /tabId|invalid close_tab/);
  }
});

test('open_tab, focus_tab, search_history, and search_bookmarks validate permissions and URLs', async () => {
  const f = fixture();
  const created = [];
  const updated = [];
  const focusedWindows = [];
  f.context.URL = URL;
  f.context.chrome.tabs.create = async opts => {
    created.push(opts);
    return { id: 42, url: opts.url, title: 'New Tab' };
  };
  f.context.chrome.tabs.get = async id => ({ id, windowId: 9 });
  f.context.chrome.tabs.update = async (id, opts) => {
    updated.push({ id, opts });
    return { id };
  };
  f.context.chrome.windows = {
    update: async (id, opts) => { focusedWindows.push({ id, opts }); },
  };

  await f.ports[0].message({ id: 'open-bad', method: 'open_tab', options: { url: 'javascript:alert(1)' } });
  assert.equal(f.ports[0].messages[0].ok, false);
  await f.ports[0].message({ id: 'open-ok', method: 'open_tab', options: { url: 'https://example.org/docs', active: false } });
  assert.equal(f.ports[0].messages[1].ok, true);
  assert.equal(created[0].url, 'https://example.org/docs');
  assert.equal(created[0].active, false);

  await f.ports[0].message({ id: 'focus-ok', method: 'focus_tab', options: { tabId: 42 } });
  assert.equal(f.ports[0].messages[2].ok, true);
  assert.deepEqual(JSON.parse(JSON.stringify(updated[0])), { id: 42, opts: { active: true } });
  assert.deepEqual(JSON.parse(JSON.stringify(focusedWindows[0])), { id: 9, opts: { focused: true } });

  // History / bookmarks unavailable without optional permission
  await f.ports[0].message({ id: 'hist-denied', method: 'search_history', options: { text: 'rust' } });
  assert.equal(f.ports[0].messages[3].ok, false);
  await f.ports[0].message({ id: 'bm-denied', method: 'search_bookmarks', options: { query: 'rust' } });
  assert.equal(f.ports[0].messages[4].ok, false);

  // Grant mocks and query bounded results
  f.context.chrome.permissions = { contains: async () => true };
  f.context.chrome.history = {
    search: async () => [{ url: 'https://rust-lang.org', title: 'Rust', lastVisitTime: 1000, visitCount: 3 }],
  };
  f.context.chrome.bookmarks = {
    search: async () => [{ id: 'b1', title: 'Book', url: 'https://doc.rust-lang.org', dateAdded: 500 }],
  };
  await f.ports[0].message({ id: 'hist-ok', method: 'search_history', options: { text: 'rust', maxResults: 5 } });
  assert.equal(f.ports[0].messages[5].ok, true);
  assert.equal(f.ports[0].messages[5].value[0].url, 'https://rust-lang.org');
  await f.ports[0].message({ id: 'bm-ok', method: 'search_bookmarks', options: { query: 'rust', maxResults: 5 } });
  assert.equal(f.ports[0].messages[6].ok, true);
  assert.equal(f.ports[0].messages[6].value[0].title, 'Book');
});
