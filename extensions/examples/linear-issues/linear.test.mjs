import test from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { readManifest } from '../../bridge/manifest.mjs';
import { searchLinearIssues, runSearchIssues } from './dist/api.mjs';

test('linear-issues manifest validates preferences, command, and AI tool', async () => {
  const manifest = await readManifest(fileURLToPath(new URL('./', import.meta.url)));
  assert.equal(manifest.name, 'linear-issues');
  assert.equal(manifest.preferences[0].type, 'password');
  assert.equal(manifest.tools[0].name, 'search-issues');
});

test('searchLinearIssues validates key, response URLs, limits, and redacts credentials in errors', async () => {
  await assert.rejects(searchLinearIssues('bug', ''), /API Key/);
  assert.deepEqual(
    await searchLinearIssues('   ', 'lin_api_secret_123', undefined, () => {
      throw new Error('must not fetch');
    }),
    [],
  );

  const issues = await searchLinearIssues('crash', 'lin_api_secret_123', undefined, async (url, init) => {
    assert.equal(url, 'https://api.linear.app/graphql');
    assert.equal(init.headers.authorization, 'lin_api_secret_123');
    return Response.json({
      data: {
        issues: {
          nodes: [
            {
              id: '1',
              identifier: 'ENG-42',
              title: 'Fix crash',
              url: 'https://linear.app/xcast/issue/ENG-42',
              state: { name: 'In Progress' },
            },
            {
              id: '2',
              identifier: 'BAD/ID',
              title: 'Injected',
              url: 'https://linear.app/xcast/issue/BAD-1',
            },
            {
              id: '3',
              identifier: 'ENG-99',
              title: 'Phishing URL',
              url: 'https://evil.example/ENG-99',
            },
          ],
        },
      },
    });
  });
  assert.deepEqual(issues, [
    {
      id: '1',
      identifier: 'ENG-42',
      title: 'Fix crash',
      state: 'In Progress',
      url: 'https://linear.app/xcast/issue/ENG-42',
    },
  ]);

  await assert.rejects(
    searchLinearIssues('bug', 'lin_api_supersecret', undefined, async () => {
      throw new Error('Failed using lin_api_supersecret on wire');
    }),
    (err) => !err.message.includes('lin_api_supersecret') && err.message.includes('[REDACTED]'),
  );
  await assert.rejects(
    searchLinearIssues('x', 'key', undefined, async () => new Response('a'.repeat(512 * 1024 + 1))),
    /too large/,
  );
});

test('search-issues AI tool formats issues safely', async () => {
  const out = await runSearchIssues({ query: 'sync' }, 'lin_api_key', async () =>
    Response.json({
      data: {
        issues: {
          nodes: [
            {
              id: '10',
              identifier: 'SYNC-7',
              title: 'Add E2EE check',
              url: 'https://linear.app/xcast/issue/SYNC-7',
              state: { name: 'Todo' },
            },
          ],
        },
      },
    }),
  );
  assert.match(out, /SYNC-7 \[Todo\] Add E2EE check/);
});
