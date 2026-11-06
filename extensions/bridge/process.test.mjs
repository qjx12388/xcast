import test from 'node:test';
import assert from 'node:assert/strict';
import { configureProcess, runAppleScript, runProcess } from './process.mjs';

test('runProcess forwards argv and parses output', async () => {
  configureProcess(async (method, payload) => {
    assert.equal(method, 'process_exec'); assert.deepEqual(payload.arguments, ['hello world']);
    return { stdout: 'ok\n', stderr: '', exitCode: 0, signal: null, timedOut: false };
  });
  const result = await runProcess('/bin/echo', ['hello world'], {});
  assert.equal(result.stdout, 'ok\n');
});

test('runAppleScript supports parser and abort', async () => {
  configureProcess(async (method) => { assert.equal(method, 'apple_script'); return { stdout: '42\n', stderr: '', exitCode: 0, signal: null, timedOut: false }; });
  assert.equal(await runAppleScript('return 42', { parseOutput: ({ stdout }) => Number(stdout.trim()) }), 42);
  const controller = new AbortController(); controller.abort();
  await assert.rejects(runAppleScript('return 1', { signal: controller.signal }), /aborted|AbortError/);
});

test('runProcess preserves nonzero process result for hook parser', async () => {
  configureProcess(async () => ({ stdout: '', stderr: 'bad', exitCode: 2, signal: null, timedOut: false }));
  assert.equal((await runProcess('/bin/false', [], {})).exitCode, 2);
});
