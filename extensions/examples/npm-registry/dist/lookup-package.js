import { searchPackages } from './api.mjs';

export async function lookupPackageText(input, request = fetch) {
  const query = typeof input?.query === 'string' ? input.query.trim() : '';
  if (!query) throw new Error('query is required');
  const items = await searchPackages(query, AbortSignal.timeout(10000), request);
  if (!items.length) return `No npm packages found for "${query}".`;
  return items
    .map(
      (pkg, i) =>
        `${i + 1}. ${pkg.title}${pkg.version ? `@${pkg.version}` : ''} — ${pkg.url}${
          pkg.subtitle ? `\n   ${pkg.subtitle}` : ''
        }`,
    )
    .join('\n')
    .slice(0, 32 * 1024);
}

export default async function lookupPackage(input) {
  return lookupPackageText(input);
}
