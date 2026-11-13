import { cp, mkdir, readFile, rm, writeFile } from 'node:fs/promises';

// Copy the dependency closure, never worker code, tests, or checkout-relative imports.
const root = new URL('./', import.meta.url);
const bridge = new URL('../bridge/', root);
const output = new URL('dist/', root);
await rm(output, { recursive: true, force: true });
await mkdir(output);
const pending = ['sdk.mjs', 'utils.mjs'];
const copied = new Set();
while (pending.length) {
  const name = pending.pop();
  if (copied.has(name)) continue;
  if (!/^[a-z-]+\.mjs$/.test(name)) throw new Error(`Invalid SDK module: ${name}`);
  copied.add(name);
  let source = await readFile(new URL(name, bridge), 'utf8');
  source = source.replaceAll("'./node_modules/react/index.js'", "'react'")
    .replaceAll("'./node_modules/react-dom/server.node.js'", "'react-dom/server'")
    .replaceAll("'./node_modules/react-test-renderer/index.js'", "'react-test-renderer'");
  for (const match of source.matchAll(/from ['"]\.\/([^'"]+\.mjs)['"]/g)) pending.push(match[1]);
  await writeFile(new URL(name, output), source);
}
await cp(new URL('../../LICENSE', root), new URL('LICENSE', root));
