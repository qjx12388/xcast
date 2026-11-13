import { readFile, access } from 'node:fs/promises';
import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';

const directory = resolve(process.argv[2] ?? '.');
const manifest = JSON.parse(await readFile(resolve(directory, 'package.json'), 'utf8'));
const hasDependencies = ['dependencies', 'devDependencies', 'optionalDependencies', 'peerDependencies']
  .some(key => Object.keys(manifest[key] ?? {}).length > 0);
let hasLock = true;
try { await access(resolve(directory, 'package-lock.json')); } catch (error) {
  if (error.code !== 'ENOENT') throw error;
  hasLock = false;
}
if (!hasLock && hasDependencies) throw new Error('Extension declares dependencies but has no package-lock.json; generate and commit a lockfile');
if (hasLock) {
  const result = spawnSync('npm', ['ci', '--omit=dev', '--ignore-scripts'], { cwd: directory, stdio: 'inherit' });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
}
