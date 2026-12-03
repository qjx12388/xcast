const MAX_BYTES = 512 * 1024;
const PACKAGE_NAME = /^(?:@[a-z0-9._-]+\/)?[a-z0-9][a-z0-9._-]*$/;

export async function searchPackages(query, signal, request = fetch) {
  query = String(query ?? '').trim();
  if (!query) return [];
  if (query.length > 256) throw new Error('Use a search query of at most 256 characters.');
  const url = new URL('https://registry.npmjs.org/-/v1/search');
  url.searchParams.set('text', query);
  url.searchParams.set('size', '20');
  const response = await request(url, { headers: { Accept: 'application/json' }, signal });
  if (!response.ok) {
    throw new Error(
      response.status === 429
        ? 'npm registry rate limit reached. Wait a moment and retry.'
        : `npm registry request failed (${response.status}). Retry when connected.`,
    );
  }
  if (Number(response.headers.get('content-length')) > MAX_BYTES) {
    throw new Error('npm registry response is too large.');
  }
  let size = 0;
  const chunks = [];
  const reader = response.body.getReader();
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      size += value.byteLength;
      if (size > MAX_BYTES) throw new Error('npm registry response is too large.');
      chunks.push(Buffer.from(value));
    }
  } finally {
    await reader.cancel().catch(() => {});
    reader.releaseLock();
  }
  const data = JSON.parse(Buffer.concat(chunks).toString('utf8'));
  if (!Array.isArray(data.objects)) throw new Error('npm registry returned an unexpected response.');
  return data.objects
    .slice(0, 20)
    .map((entry) => entry?.package)
    .filter(
      (pkg) =>
        pkg &&
        typeof pkg.name === 'string' &&
        pkg.name.length <= 214 &&
        !pkg.name.includes('..') &&
        PACKAGE_NAME.test(pkg.name),
    )
    .map((pkg) => {
      const encodedName = pkg.name
        .split('/')
        .map((segment) => encodeURIComponent(segment))
        .join('/');
      return {
        id: pkg.name,
        title: pkg.name,
        version: typeof pkg.version === 'string' ? pkg.version.slice(0, 64) : '',
        subtitle: String(pkg.description ?? '').slice(0, 300),
        url: `https://www.npmjs.com/package/${encodedName}`,
      };
    });
}
