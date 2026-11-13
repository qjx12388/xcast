import { registerHooks } from 'node:module';
import { createRequire } from 'node:module';
import { readFileSync } from 'node:fs';
import { resolve, dirname } from 'node:path';
import { pathToFileURL } from 'node:url';
const root = resolve(process.argv[2] ?? '.');
const requireExtension = createRequire(pathToFileURL(resolve(root, 'package.json')));
const manifest = JSON.parse(readFileSync(resolve(root, 'package.json'), 'utf8'));
let sdk = new URL('../sdk/index.mjs', import.meta.url).href;
let utils = new URL('../bridge/utils.mjs', import.meta.url).href;
if (manifest.dependencies?.['@xcast/sdk']) {
  const installed = requireExtension.resolve('@xcast/sdk/package.json');
  const version = JSON.parse(readFileSync(installed, 'utf8')).version;
  if (version !== '0.1.0') throw new Error(`Unsupported @xcast/sdk ${version}; this runtime supports 0.1.0`);
  sdk = pathToFileURL(resolve(dirname(installed), 'dist/sdk.mjs')).href;
  utils = pathToFileURL(resolve(dirname(installed), 'dist/utils.mjs')).href;
}
const bridgeSDK = new URL('../bridge/sdk.mjs', import.meta.url).href;
const bridgeUtils = new URL('../bridge/utils.mjs', import.meta.url).href;
registerHooks({ resolve(specifier, context, next) {
  if (specifier === '@xcast/sdk') return { url: sdk, shortCircuit: true };
  if (specifier === '@xcast/sdk/utils') return { url: utils, shortCircuit: true };
  const result = next(specifier, context);
  if (result.url === bridgeSDK && sdk !== new URL('../sdk/index.mjs', import.meta.url).href) return { url: sdk, shortCircuit: true };
  if (result.url === bridgeUtils) return { url: utils, shortCircuit: true };
  return result;
} });
await import('../bridge/worker.mjs');
