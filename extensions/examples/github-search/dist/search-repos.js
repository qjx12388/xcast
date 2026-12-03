import { searchRepositories } from './search-api.mjs';

export async function runSearchRepos(input, request = fetch) {
  const query = typeof input?.query === 'string' ? input.query.trim() : '';
  if (!query) throw new Error('query is required');
  const items = await searchRepositories(query, AbortSignal.timeout(10000), request);
  if (!items.length) return `No public GitHub repositories found for "${query}".`;
  return items
    .map((item, i) => `${i + 1}. ${item.title} — ${item.url}${item.subtitle ? `\n   ${item.subtitle}` : ''}`)
    .join('\n')
    .slice(0, 32 * 1024);
}

export default async function searchRepos(input) {
  return runSearchRepos(input);
}
