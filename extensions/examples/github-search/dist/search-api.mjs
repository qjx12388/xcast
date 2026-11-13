const MAX_BYTES = 512 * 1024;
export async function searchRepositories(query, signal, request = fetch) {
  query = query.trim();
  if (!query) return [];
  if (query.length > 256) throw new Error('Use a search query of at most 256 characters.');
  const url = new URL('https://api.github.com/search/repositories');
  url.searchParams.set('q', query);
  url.searchParams.set('per_page', '20');
  const response = await request(url, { headers: { Accept: 'application/vnd.github+json' }, signal });
  if (!response.ok) throw new Error(response.status === 403 || response.status === 429
    ? 'GitHub rate limit reached. Wait a minute and retry.' : `GitHub request failed (${response.status}). Retry when connected.`);
  if (Number(response.headers.get('content-length')) > MAX_BYTES) throw new Error('GitHub response is too large.');
  let size = 0; const chunks = [];
  const reader = response.body.getReader();
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      size += value.byteLength;
      if (size > MAX_BYTES) throw new Error('GitHub response is too large.');
      chunks.push(Buffer.from(value));
    }
  } finally { await reader.cancel().catch(() => {}); reader.releaseLock(); }
  const data = JSON.parse(Buffer.concat(chunks).toString('utf8'));
  if (!Array.isArray(data.items)) throw new Error('GitHub returned an unexpected response.');
  return data.items.slice(0,20).filter(item => typeof item.full_name === 'string' && /^[a-zA-Z0-9][a-zA-Z0-9-]*\/[a-zA-Z0-9_][\w.-]*$/.test(item.full_name))
    .map(item => ({ id:item.full_name, title:item.full_name,
      subtitle:String(item.description ?? '').slice(0,300), url:`https://github.com/${item.full_name}` }));
}
