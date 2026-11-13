#!/usr/bin/env node
import { mkdir, writeFile, rm } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { execFileSync } from 'node:child_process';

export async function createExtension(root, name, registry) {
  if (!/^[a-z][a-z0-9-]{0,63}$/.test(name)) throw new Error('Use a lowercase extension name, such as my-tools');
  if (registry) {
    const url = new URL(registry);
    if (url.protocol !== 'http:' || !['localhost', '127.0.0.1', '[::1]'].includes(url.hostname) || url.username || url.password || url.pathname !== '/' || url.search || url.hash) throw new Error('Use a loopback npm registry origin');
  }
  const directory = path.join(root, name);
  await mkdir(directory); // Refuse to overwrite an existing extension.
  try {
    await mkdir(path.join(directory, 'dist'));
    await writeFile(path.join(directory, 'package.json'), JSON.stringify({
      name, title: name, type: 'module', commands: [{ name: 'hello', title: `Hello from ${name}`, mode: 'view' }],
      xcastPermissions: [],
      ...(registry ? {dependencies: {'@xcast/sdk': '0.1.0'}} : {}),
    }, null, 2) + '\n');
    await writeFile(path.join(directory, 'dist/hello.js'), `import React from 'react';
import { List } from '@xcast/sdk';
export default function Hello() {
  return React.createElement(List, null,
    React.createElement(List.Item, { title: 'Your extension is ready', subtitle: 'Edit dist/hello.js to get started' }));
}
`);
    if (registry) execFileSync('npm', ['install', '--package-lock-only', '--ignore-scripts', '--registry', registry], {cwd: directory, stdio: 'pipe'});
    await writeFile(path.join(directory, 'README.md'), `# ${name}\n\nBuild from the repository with extensions/runtime/Dockerfile, passing XCAST_EXTENSION=${name}. Declare host capabilities in xcastPermissions. Host calls require approval; container network/filesystem access is not an OS API sandbox.\n\n${registry ? 'This extension pins @xcast/sdk 0.1.0 from the local npm registry; commit package-lock.json. For Docker builds use --network=host --build-arg npm_config_registry=http://127.0.0.1:4873 --build-arg npm_config_replace_registry_host=always (adjust the port if needed).' : 'The runtime supplies its bundled SDK. Add --registry http://127.0.0.1:4873 when scaffolding to use the independent local npm package.'}\n`);
    return directory;
  } catch (error) {
    await rm(directory, { recursive: true, force: true });
    throw error;
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    if (process.argv.length !== 3 && !(process.argv.length === 5 && process.argv[3] === '--registry')) throw new Error('Usage: node scripts/create-extension.mjs my-tools [--registry http://127.0.0.1:4873]');
    console.log(await createExtension(fileURLToPath(new URL('../extensions/', import.meta.url)), process.argv[2], process.argv[4]));
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
