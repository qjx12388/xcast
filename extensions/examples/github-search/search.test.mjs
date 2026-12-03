import test from 'node:test';
import assert from 'node:assert/strict';
import { searchRepositories } from './dist/search-api.mjs';
import { runSearchRepos } from './dist/search-repos.js';
test('public search encodes input, validates result URLs, bounds content and reports rate limits',async()=>{
  assert.deepEqual(await searchRepositories(' ',undefined,()=>{throw Error('must not fetch');}),[]);
  const items=await searchRepositories('rust & launcher',undefined,async url=>{
    assert.equal(url.searchParams.get('q'),'rust & launcher');
    assert.equal(url.origin,'https://api.github.com');
    return Response.json({items:[{full_name:'xcast/launcher',description:'Launcher'},{full_name:'../escape'},{full_name:'evil/repo?x'}]});
  });
  assert.deepEqual(items,[{id:'xcast/launcher',title:'xcast/launcher',subtitle:'Launcher',url:'https://github.com/xcast/launcher'}]);
  await assert.rejects(searchRepositories('x',undefined,async()=>new Response('',{status:429})),/rate limit/);
  await assert.rejects(searchRepositories('x',undefined,async()=>new Response('x'.repeat(512*1024+1))),/too large/);
  await assert.rejects(searchRepositories('x',undefined,async()=>Response.json({})),/unexpected/);
  await assert.rejects(searchRepositories('x'.repeat(257)),/256/);
});

test('search-repos AI tool formats bounded results and validates query', async () => {
  await assert.rejects(runSearchRepos({ query: '   ' }), /query is required/);
  const out = await runSearchRepos({ query: 'xcast' }, async () =>
    Response.json({ items: [{ full_name: 'xcast/core', description: 'Core library' }] }),
  );
  assert.match(out, /xcast\/core/);
  assert.match(out, /https:\/\/github\.com\/xcast\/core/);
});
