import assert from 'node:assert/strict';
import test from 'node:test';
import { AI, configureRuntime, handleHostResult } from './sdk.mjs';

function respond(value) {
  const calls = [];
  configureRuntime({ send: message => calls.push(message) });
  const promise = AI.experimental_decide(value);
  handleHostResult({ type: 'host_result', call_id: calls[0].call_id, ok: true,
    value: JSON.stringify({ severity: {
      type: 'score', score: 1.5, confidence: 0.8,
      legend: { '0': 'low', '1': 'medium', '2': 'high' },
      probabilities: { '0': 0.1, '1': 0.8, '2': 0.1 },
    } }) });
  return promise;
}

test('experimental_decide accepts the official score answer shape', async () => {
  assert.deepEqual(await respond({ state: 'test', questions: {
    severity: { type: 'score', instructions: 'How severe?', criteria: ['low', 'medium', 'high'] },
  }}), { severity: {
    type: 'score', score: 1.5, confidence: 0.8,
    legend: { '0': 'low', '1': 'medium', '2': 'high' },
    probabilities: { '0': 0.1, '1': 0.8, '2': 0.1 },
  }});
});

test('experimental_decide rejects malformed score and choice answers', async () => {
  const calls = [];
  configureRuntime({ send: message => calls.push(message) });
  const score = AI.experimental_decide({ state: {}, questions: {
    severity: { type: 'score', instructions: 'How severe?', criteria: ['low', 'high'] },
  }});
  handleHostResult({ type: 'host_result', call_id: calls[0].call_id, ok: true,
    value: JSON.stringify({ severity: { type: 'score', score: 1, confidence: 0.5 } }) });
  await assert.rejects(score, /invalid answer/);
  await assert.rejects(AI.experimental_decide({ state: {}, questions: {
    category: { type: 'choice', instructions: 'Pick', criteria: { bug: 42 } },
  }}), /criteria/);
});
