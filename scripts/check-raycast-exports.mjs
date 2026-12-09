#!/usr/bin/env node
/**
 * Compare the runtime names declared by the pinned @raycast/api declaration
 * file with the names emitted by XCast's bridge. This intentionally ignores
 * interfaces, types and namespaces: Tool and the other namespaces in the d.ts
 * are TypeScript-only unless a value declaration accompanies them.
 */
import { readFile } from 'node:fs/promises';

const args = process.argv.slice(2);
const strict = args.includes('--strict');
const positional = args.filter(arg => arg !== '--strict');
const declarationPath = positional[0] ?? '/tmp/raycast-api-2.15.1.d.ts';
const sourcePaths = positional.slice(1).length
  ? positional.slice(1)
  : ['extensions/bridge/sdk.mjs', 'extensions/bridge/utils.mjs'];

const declaration = await readFile(declarationPath, 'utf8');
const source = (await Promise.all(sourcePaths.map(path => readFile(path, 'utf8')))).join('\n');

// Keep this list to value declarations. `export declare namespace Tool` is a
// type namespace and does not imply `Tool` exists at runtime.
const official = new Set();
for (const match of declaration.matchAll(/^\s*export declare (?:const|function|class)\s+([A-Za-z_$][\w$]*)/gm)) {
  official.add(match[1]);
}
// Enums are emitted JavaScript objects too, even though they are not covered
// by the const/function/class declaration matcher above.
for (const match of declaration.matchAll(/^\s*export declare enum\s+([A-Za-z_$][\w$]*)/gm)) {
  official.add(match[1]);
}
// `export { Foo }` and aliases in a declaration file are runtime values too.
for (const block of declaration.matchAll(/export\s*\{([\s\S]*?)\}/g)) {
  for (const part of block[1].split(',')) {
    const name = part.trim().split(/\s+as\s+/)[1] ?? part.trim();
    if (/^[A-Za-z_$][\w$]*$/.test(name)) official.add(name);
  }
}

const runtime = new Set();
for (const match of source.matchAll(/^export (?:async )?function\s+([A-Za-z_$][\w$]*)/gm)) runtime.add(match[1]);
for (const match of source.matchAll(/^export (?:class|const)\s+([A-Za-z_$][\w$]*)/gm)) runtime.add(match[1]);
for (const block of source.matchAll(/export\s*\{([\s\S]*?)\}/g)) {
  for (const part of block[1].split(',')) {
    const name = part.trim().split(/\s+as\s+/)[1] ?? part.trim();
    if (/^[A-Za-z_$][\w$]*$/.test(name)) runtime.add(name);
  }
}

const missing = [...official].filter(name => !runtime.has(name)).sort();
const extra = [...runtime].filter(name => !official.has(name)).sort();
const result = { declarationPath, sourcePaths, officialCount: official.size, runtimeCount: runtime.size, missing, extra };
console.log(JSON.stringify(result, null, 2));
if (strict && missing.length) process.exitCode = 1;
