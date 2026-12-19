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

function inlineNamespaceMembers(typeText) {
  const members = new Map();
  const normalized = typeText.replace(/\n/g, '\n    ');
  for (const match of normalized.matchAll(new RegExp(`(?:^|[{;])\\s*(${IDENT})\\s*:\\s*(?:typeof\\s+(${IDENT})|(?:FunctionComponent|ForwardRefExoticComponent|ComponentType)\\b)`, 'gm'))) {
    members.set(match[1], match[2] ?? null);
  }
  return members;
}

function exportedNamespaces(declaration) {
  const namespaces = [];
  const re = new RegExp(`^\\s*export\\s+declare\\s+namespace\\s+(${IDENT})\\s*\\{`, 'gm');
  for (const match of declaration.matchAll(re)) {
    let depth = 1;
    let index = match.index + match[0].length;
    const start = index;
    while (index < declaration.length && depth > 0) {
      if (declaration[index] === '{') depth += 1;
      else if (declaration[index] === '}') depth -= 1;
      index += 1;
    }
    namespaces.push({ name: match[1], body: declaration.slice(start, Math.max(start, index - 1)) });
  }
  return namespaces;
}

function namespaceValueDecls(body) {
  const decls = [];
  let i = 0;
  let depth = 0;
  while (i < body.length) {
    const ch = body[i];
    if (depth === 0) {
      const rest = body.slice(i);
      const lineStart = i === 0 || body[i - 1] === '\n';
      if (lineStart) {
        const m = new RegExp(`^\\s*(?:export\\s+)?(?:declare\\s+)?(?:const|function|class|enum)\\s+(${IDENT})\\b([\\s\\S]*?)(?=;|$)`).exec(rest);
        if (m) {
          let end = i;
          let innerDepth = 0;
          while (end < body.length) {
            if (body[end] === '{') innerDepth += 1;
            else if (body[end] === '}') {
              if (innerDepth === 0) break;
              innerDepth -= 1;
            } else if (body[end] === ';' && innerDepth === 0) {
              break;
            }
            end += 1;
          }
          const stmt = body.slice(i, end);
          const typeStart = stmt.indexOf(':');
          decls.push({ name: m[1], typeText: typeStart >= 0 ? stmt.slice(typeStart + 1) : '' });
          i = end + 1;
          continue;
        }
      }
    }
    if (ch === '{') depth += 1;
    else if (ch === '}') depth = Math.max(0, depth - 1);
    i += 1;
  }
  return decls;
}

function memberTypes(typeText) {
  return [...typeText.matchAll(new RegExp(`&\\s*(${IDENT})\\b`, 'g'))].map(match => match[1]);
}

/** Return value paths such as Action.InstallMCPServer, Form.Dropdown.Item, and Widget.Charts.Item. */
export function expectedMemberPaths(declaration) {
  const blocks = declarationBlocks(declaration);
  const exported = new Set([...declaration.matchAll(new RegExp(`^\\s*export\\s+declare\\s+const\\s+(${IDENT})\\b`, 'gm'))].map(match => match[1]));
  const paths = new Set();
  const queue = [];
  for (const [name, typeText] of blocks) {
    if (exported.has(name)) queue.push([name, typeText, new Set([name])]);
  }
  for (const ns of exportedNamespaces(declaration)) {
    for (const decl of namespaceValueDecls(ns.body)) {
      const path = `${ns.name}.${decl.name}`;
      paths.add(path);
      if (decl.typeText) {
        for (const [subName, target] of inlineNamespaceMembers(decl.typeText)) {
          const subPath = `${path}.${subName}`;
          paths.add(subPath);
          if (target && blocks.has(target)) queue.push([subPath, blocks.get(target), new Set([ns.name, decl.name, target])]);
        }
      }
    }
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
    for (const part of path.split('.')) {
      if (value == null || (typeof value !== 'object' && typeof value !== 'function') || !(part in value)) {
        return true;
      }
      value = value[part];
    }
    return false;
  }).sort();
}

async function main() {
  const args = process.argv.slice(2);
  const declarationPath = args[0] ?? '/tmp/raycast-api-2.18.1.d.ts';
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
