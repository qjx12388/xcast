import assert from 'node:assert/strict';
import { mkdtemp, mkdir, writeFile, rm } from 'node:fs/promises';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import test from 'node:test';
import { AI, configureRuntime, handleHostResult } from './sdk.mjs';

test('AI.Model includes the Raycast 2.18.1 model additions and deprecated remaps', () => {
  assert.equal(Object.isFrozen(AI.Model), true);
  assert.equal(Object.keys(AI.Model).length, 193);
  assert.equal(AI.Model['OpenAI_GPT-6.1_Terra'], 'openai-gpt-6.1-terra');
  assert.equal(AI.Model['Vercel_Kimi_K3.1_Pro'], 'gateway-moonshotai/kimi-k3.1-pro');
  assert.equal(AI.Model['OpenAI_GPT-6.2_Astra'], 'openai-gpt-6.2-astra');
  assert.equal(AI.Model['OpenAI_GPT-6.3_Astra'], 'openai-gpt-6.3-astra');
  assert.equal(AI.Model['OpenAI_GPT-6.2_Sol'], 'openai-gpt-6.2-sol');
  assert.equal(AI.Model['Anthropic_Claude_Fable_5.2'], 'anthropic-claude-fable-5-2');
  assert.equal(AI.Model['Vercel_Muse_Ember'], 'gateway-meta/muse-ember');
  assert.equal(AI.Model['Vercel_Muse_Ember_1.1'], 'gateway-meta/muse-ember');
  assert.equal(AI.Model['Vercel_GLM-5.4'], 'gateway-zai/glm-5.4');
  assert.equal(AI.Model['Mistral_Codestral'], 'mistral-codestral-latest');
  assert.equal(AI.Model['OpenAI_GPT-6_Astra'], 'openai-gpt-6-astra');
  assert.equal(AI.Model['Google_Gemini_4_Carbon'], 'google-gemini-4-carbon');
  assert.equal(AI.Model['Google_Gemini_4_Hydrogen'], 'google-gemini-4-hydrogen');
  assert.equal(AI.Model['Google_Gemini_4_Neon'], 'google-gemini-4-neon');
  assert.equal(AI.Model['Vercel_Inkling_2_Small'], 'gateway-thinkingmachines/inkling-2-small');
  assert.equal(AI.Model['Vercel_Inkling_Small'], 'gateway-thinkingmachines/inkling');
});

test('AI modelProvider discovers models and streams extension completions', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-ai-provider-'));
  await mkdir(join(root, 'dist'));
  await writeFile(join(root, 'dist', 'local-provider.js'), `
    export function getModels() { return [{ id: 'fixture', title: 'Fixture', capabilities: { streaming: { supported: true } } }, { id: 'slow', title: 'Slow' }]; }
    export async function streamCompletion(model, request) {
      if (model.id === 'slow') return new Promise(resolve => setTimeout(() => resolve((async function* () { yield 'late'; })()), 100));
      if (model.id !== 'fixture' || request.messages[0].content[0].text !== 'hello') throw new Error('bad provider request');
      return (async function* () { yield { type: 'text-delta', textDelta: 'hello ' }; yield 'world'; })();
    }
  `);
  const calls = [];
  try {
    configureRuntime({ root, manifest: { name: 'fixture', ai: { modelProvider: 'local-provider' } },
      command: { name: 'test', mode: 'view' }, send: message => calls.push(message) });
    await AI.refreshModels();
    const chunks = [];
    const result = AI.ask('hello', { model: { id: 'fixture' } });
    result.on('data', chunk => chunks.push(chunk));
    assert.equal(await result, 'hello world');
    assert.deepEqual(chunks, ['hello ', 'world']);
    assert.equal(calls.length, 0, 'extension providers stay inside the sandbox');
    await assert.rejects(AI.ask('hello', { model: { id: 'missing' } }), /does not provide model/);
    const controller = new AbortController();
    const aborted = AI.ask('hello', { model: { id: 'slow' }, signal: controller.signal });
    controller.abort(new Error('cancelled'));
    await assert.rejects(aborted, /cancelled/);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test('AI refreshModels remains host-backed without an extension provider', async () => {
  const calls = [];
  configureRuntime({ root: process.cwd(), manifest: { name: 'fixture' }, command: { name: 'test', mode: 'view' },
    send: message => { calls.push(message); queueMicrotask(() => handleHostResult({ type: 'host_result', call_id: message.call_id, ok: true, value: null })); } });
  await AI.refreshModels();
  assert.equal(calls[0].method, 'ai_refresh_models');
});

test('AI model providers accept the official textStream and ReadableStream forms', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-ai-stream-'));
  await mkdir(join(root, 'dist'));
  await writeFile(join(root, 'dist', 'streams.js'), `
    export function getModels() { return [{ id: 'text', title: 'Text' }, { id: 'readable', title: 'Readable' }]; }
    export function streamCompletion(model) {
      if (model.id === 'text') return { textStream: (async function* () { yield 'a'; yield 'b'; })() };
      return new ReadableStream({ start(controller) { controller.enqueue('c'); controller.enqueue('d'); controller.close(); } });
    }
  `);
  try {
    configureRuntime({ root, manifest: { name: 'fixture', ai: { modelProvider: 'streams' } },
      command: { name: 'test', mode: 'view' }, send: () => {} });
    const text = AI.ask('hello', { model: { id: 'text' } });
    assert.equal(await text, 'ab');
    const readable = AI.ask('hello', { model: { id: 'readable' } });
    assert.equal(await readable, 'cd');
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test('AI rejects malformed extension model registrations', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-ai-invalid-'));
  await mkdir(join(root, 'dist'));
  await writeFile(join(root, 'dist', 'invalid.js'), `
    export function getModels() { return [{ id: 'duplicate', title: 'One' }, { id: 'duplicate', title: 'Two' }]; }
  `);
  try {
    configureRuntime({ root, manifest: { name: 'fixture', ai: { modelProvider: 'invalid' } },
      command: { name: 'test', mode: 'view' }, send: () => {} });
    await assert.rejects(AI.refreshModels(), /invalid model/);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test('AI modelProvider accepts dotted entrypoint names and ignores traversal names', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-ai-dotted-'));
  await mkdir(join(root, 'dist'));
  await writeFile(join(root, 'dist', 'models.v2.js'), `
    export function getModels() { return [{ id: 'dotted', title: 'Dotted' }]; }
    export function streamCompletion() { return (async function* () { yield 'ok'; })(); }
  `);
  const hostCalls = [];
  try {
    configureRuntime({ root, manifest: { name: 'fixture', ai: { modelProvider: 'models.v2' } },
      command: { name: 'test', mode: 'view' }, send: () => {} });
    assert.equal(await AI.ask('hi', { model: { id: 'dotted' } }), 'ok');

    configureRuntime({ root, manifest: { name: 'fixture', ai: { modelProvider: '../escape' } },
      command: { name: 'test', mode: 'view' },
      send: message => { hostCalls.push(message); queueMicrotask(() => handleHostResult({ type: 'host_result', call_id: message.call_id, ok: true, value: null })); } });
    await AI.refreshModels();
    assert.equal(hostCalls[0].method, 'ai_refresh_models');
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});
