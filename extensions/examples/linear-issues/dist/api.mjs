const MAX_BYTES = 512 * 1024;
const ISSUE_QUERY = `query IssueSearch($filter: IssueFilter) {
  issues(filter: $filter, first: 20) {
    nodes {
      id
      identifier
      title
      url
      state { name }
    }
  }
}`;

function sanitizeError(message, secret) {
  let clean = String(message ?? 'Linear request failed');
  if (secret) clean = clean.split(secret).join('[REDACTED]');
  return clean;
}

export async function searchLinearIssues(query, apiKey, signal, request = fetch) {
  const key = String(apiKey ?? '').trim();
  if (!key) {
    throw new Error('Configure Linear Personal API Key in extension preferences.');
  }
  const q = String(query ?? '').trim();
  if (!q) return [];
  if (q.length > 256) throw new Error('Use a search query of at most 256 characters.');

  try {
    const response = await request('https://api.linear.app/graphql', {
      method: 'POST',
      headers: {
        'content-type': 'application/json',
        authorization: key,
      },
      body: JSON.stringify({
        query: ISSUE_QUERY,
        variables: { filter: { title: { containsIgnoreCase: q } } },
      }),
      signal,
    });
    if (!response.ok) {
      throw new Error(
        response.status === 401 || response.status === 403
          ? 'Linear rejected the API key. Check extension preferences.'
          : response.status === 429
            ? 'Linear rate limit reached. Wait and retry.'
            : `Linear request failed (${response.status}).`,
      );
    }
    if (Number(response.headers.get('content-length')) > MAX_BYTES) {
      throw new Error('Linear response is too large.');
    }
    let size = 0;
    const chunks = [];
    const reader = response.body.getReader();
    try {
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        size += value.byteLength;
        if (size > MAX_BYTES) throw new Error('Linear response is too large.');
        chunks.push(Buffer.from(value));
      }
    } finally {
      await reader.cancel().catch(() => {});
      reader.releaseLock();
    }
    const data = JSON.parse(Buffer.concat(chunks).toString('utf8'));
    if (Array.isArray(data.errors) && data.errors.length > 0) {
      throw new Error(data.errors[0]?.message || 'Linear GraphQL error');
    }
    const nodes = data?.data?.issues?.nodes;
    if (!Array.isArray(nodes)) throw new Error('Linear returned an unexpected response.');
    return nodes
      .slice(0, 20)
      .filter(
        (n) =>
          n &&
          typeof n.identifier === 'string' &&
          /^[A-Z0-9]{1,16}-\d{1,10}$/.test(n.identifier) &&
          typeof n.title === 'string' &&
          typeof n.url === 'string' &&
          n.url.startsWith('https://linear.app/'),
      )
      .map((n) => ({
        id: String(n.id ?? n.identifier),
        identifier: n.identifier,
        title: n.title.slice(0, 300),
        state: typeof n.state?.name === 'string' ? n.state.name.slice(0, 64) : '',
        url: n.url,
      }));
  } catch (err) {
    throw new Error(sanitizeError(err?.message, key));
  }
}

export async function runSearchIssues(input, apiKey, request = fetch) {
  const query = typeof input?.query === 'string' ? input.query.trim() : '';
  if (!query) throw new Error('query is required');
  const items = await searchLinearIssues(query, apiKey, AbortSignal.timeout(10000), request);
  if (!items.length) return `No Linear issues found matching "${query}".`;
  return items
    .map(
      (issue) =>
        `- ${issue.identifier} [${issue.state || 'Open'}] ${issue.title} — ${issue.url}`,
    )
    .join('\n')
    .slice(0, 32 * 1024);
}
