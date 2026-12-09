#!/usr/bin/env node
/**
 * Check runtime members of the public Raycast component values.
 *
 * The declaration file also contains type-only namespaces. We only follow
 * member interfaces referenced by value declarations (`const Action: ... &
 * ConvenienceActions`) and direct `typeof` properties. This deliberately
 * does not treat a namespace or an interface by itself as a runtime value.
 */
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const IDENT = '[A-Za-z_$][\\w$]*';

function declarationBlocks(declaration) {
  const blocks = new Map();
  const re = new RegExp(`^\\s*(?:export\\s+)?declare\\s+const\\s+(${IDENT})\\s*:\\s*([\\s\\S]*?);`, 'gm');
  for (const match of declaration.matchAll(re)) blocks.set(match[1], match[2]);
  return blocks;
}

function interfaceBody(declaration, name) {
  const start = new RegExp(`^\\s*(?:export\\s+)?declare\\s+interface\\s+${name}\\s*\\{`, 'm').exec(declaration);
  if (!start) return '';
  const rest = declaration.slice(start.index + start[0].length);
  const end = /\n(?=\s*(?:export\s+)?(?:declare\s+)?(?:interface|type|const|function|class)\b)/.exec(rest);
  return end ? rest.slice(0, end.index) : rest;
}

function directMembers(body) {
  const members = new Map();
  for (const match of body.matchAll(new RegExp(`^\\s{4,8}(${IDENT})\\s*:\\s*typeof\\s+(${IDENT})\\b`, 'gm'))) {
    members.set(match[1], match[2]);
  }
  return members;
}

function memberTypes(typeText) {
  return [...typeText.matchAll(new RegExp(`&\\s*(${IDENT})\\b`, 'g'))].map(match => match[1]);
}

/** Return value paths such as Action.InstallMCPServer and Form.Dropdown.Item. */
export function expectedMemberPaths(declaration) {
  const blocks = declarationBlocks(declaration);
  const exported = new Set([...declaration.matchAll(new RegExp(`^\\s*export\\s+declare\\s+const\\s+(${IDENT})\\b`, 'gm'))].map(match => match[1]));
  const paths = new Set();
  const queue = [];
  for (const [name, typeText] of blocks) {
    if (exported.has(name)) queue.push([name, typeText, new Set([name])]);
  }
  const seen = new Set();
  while (queue.length) {
    const [prefix, typeText, ancestry] = queue.shift();
    if (seen.has(prefix)) continue;
    seen.add(prefix);
    const names = new Map();
    for (const memberType of memberTypes(typeText)) {
      for (const [name, target] of directMembers(interfaceBody(declaration, memberType))) names.set(name, target);
    }
    // Inline intersections, e.g. `& { Style: typeof ActionStyle; }`.
    for (const [name, target] of directMembers(typeText.replace(/\n/g, '\n    '))) names.set(name, target);
    for (const [name, target] of names) {
      const path = `${prefix}.${name}`;
      paths.add(path);
      const child = blocks.get(target);
      if (child && !ancestry.has(target)) queue.push([path, child, new Set([...ancestry, target])]);
    }
  }
  return paths;
}

export function missingRuntimeMembers(declaration, runtime) {
  return [...expectedMemberPaths(declaration)].filter(path => {
    let value = runtime;
    for (const part of path.split('.')) value = value?.[part];
    return value === undefined;
  }).sort();
}

async function main() {
  const args = process.argv.slice(2);
  const declarationPath = args[0] ?? '/tmp/raycast-api-2.15.1.d.ts';
  const sourcePaths = args.slice(1).length ? args.slice(1) : ['extensions/bridge/sdk.mjs', 'extensions/bridge/utils.mjs'];
  const declaration = await readFile(declarationPath, 'utf8');
  const runtime = {};
  for (const sourcePath of sourcePaths) Object.assign(runtime, await import(pathToFileURL(resolve(sourcePath)).href));
  const expected = [...expectedMemberPaths(declaration)].sort();
  const missing = missingRuntimeMembers(declaration, runtime);
  console.log(JSON.stringify({ declarationPath, sourcePaths, expectedMemberCount: expected.length, missing }, null, 2));
  if (missing.length) process.exitCode = 1;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) await main();
