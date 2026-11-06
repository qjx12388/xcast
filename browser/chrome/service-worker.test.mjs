import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';

test('content injection passes serializable arguments for an omitted selector', async () => {
  let injection;
  const chrome = {
    runtime: { connectNative: () => ({
      onMessage: { addListener() {} },
      onDisconnect: { addListener() {} },
    }) },
    tabs: { query: async () => [{ id: 7 }] },
    scripting: { executeScript: async options => {
      injection = options;
      return [{ result: 'page content' }];
    } },
  };
  const source = readFileSync(new URL('./service-worker.js', import.meta.url), 'utf8');
  const context = vm.createContext({ chrome, setTimeout });
  vm.runInContext(source, context);

  const result = await vm.runInContext('getContent({ format: "markdown" })', context);
  assert.equal(result, 'page content');
  assert.deepEqual(JSON.parse(JSON.stringify(injection.args)), [null, 'markdown']);
});
