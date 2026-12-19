#!/usr/bin/env node
/**
 * Compare the runtime names declared by the pinned @raycast/api declaration
 * file with the names emitted by XCast's bridge. Type-only namespaces are
 * ignored, while value-bearing namespaces (such as Widget) are included.
 */
import { readFile } from 'node:fs/promises';

const args = process.argv.slice(2);
const strict = args.includes('--strict');
const positional = args.filter(arg => arg !== '--strict');
const declarationPath = positional[0] ?? '/tmp/raycast-api-2.18.1.d.ts';
const sourcePaths = positional.slice(1).length
  ? positional.slice(1)
  : ['extensions/bridge/sdk.mjs', 'extensions/bridge/utils.mjs'];

const declaration = await readFile(declarationPath, 'utf8');
const source = (await Promise.all(sourcePaths.map(path => readFile(path, 'utf8')))).join('\n');

function exportedNamespaces(text) {
  const namespaces = [];
  const re = /^\s*export declare namespace ([A-Za-z_$][\w$]*)\s*\{/gm;
  for (const match of text.matchAll(re)) {
    let depth = 1;
    let index = match.index + match[0].length;
    const start = index;
    while (index < text.length && depth > 0) {
      if (text[index] === '{') depth += 1;
      else if (text[index] === '}') depth -= 1;
      index += 1;
    }
    namespaces.push({ name: match[1], body: text.slice(start, Math.max(start, index - 1)) });
  }
  return namespaces;
}

function depthOneBody(body) {
  let depth = 0;
  let out = '';
  for (const ch of body) {
    if (ch === '{') {
      depth += 1;
      continue;
    }
    if (ch === '}') {
      depth = Math.max(0, depth - 1);
      continue;
    }
    if (depth === 0) out += ch;
  }
  return out;
}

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
// Include exported namespaces only when they directly declare runtime values.
for (const ns of exportedNamespaces(declaration)) {
  if (/^\s*(?:export\s+)?(?:declare\s+)?(?:const|function|class|enum)\s+[A-Za-z_$][\w$]*/m.test(depthOneBody(ns.body))) {
    official.add(ns.name);
  }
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
