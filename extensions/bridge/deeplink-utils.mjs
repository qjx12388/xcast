import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { environment, LaunchType } from './sdk.mjs';

export const DeeplinkType = Object.freeze({ ScriptCommand: 'script-command', Extension: 'extension' });

function segment(value) {
  if (typeof value !== 'string' || !value || /[/\\\0]/.test(value) || value === '.' || value === '..') {
    throw new TypeError('deeplink identity must be a non-empty path segment');
  }
  return encodeURIComponent(value);
}

export function createScriptCommandDeeplink(options) {
  const url = new URL(`xcast://script-commands/${segment(options.command)}`);
  if (options.arguments !== undefined) {
    if (!Array.isArray(options.arguments) || options.arguments.some(value => typeof value !== 'string')) {
      throw new TypeError('script arguments must be strings');
    }
    for (const value of options.arguments) url.searchParams.append('arguments', value);
  }
  return url.href;
}

export function createExtensionDeeplink(options) {
  const external = options.ownerOrAuthorName !== undefined || options.extensionName !== undefined;
  const manifest = external ? null : JSON.parse(readFileSync(join(environment.assetsPath, '..', 'package.json'), 'utf8'));
  const owner = external ? options.ownerOrAuthorName
    : manifest.owner || (typeof manifest.author === 'string' ? manifest.author : manifest.author?.name) || 'local';
  const extension = external ? options.extensionName : environment.extensionName;
  const url = new URL(`xcast://extensions/${segment(owner)}/${segment(extension)}/${segment(options.command)}`);
  if (options.launchType !== undefined) {
    if (!Object.values(LaunchType).includes(options.launchType)) throw new TypeError('invalid launch type');
    url.searchParams.set('launchType', options.launchType);
  }
  for (const key of ['arguments', 'context']) {
    if (options[key] === undefined) continue;
    const value = options[key];
    if (!value || typeof value !== 'object' || Array.isArray(value)
      || key === 'arguments' && Object.values(value).some(item => typeof item !== 'string')) {
      throw new TypeError(`invalid deeplink ${key}`);
    }
    url.searchParams.set(key, JSON.stringify(value));
  }
  if (options.fallbackText !== undefined) {
    if (typeof options.fallbackText !== 'string') throw new TypeError('fallbackText must be a string');
    url.searchParams.set('fallbackText', options.fallbackText);
  }
  if (url.href.length > 65536) throw new RangeError('deeplink exceeds 64 KiB');
  return url.href;
}

export function createDeeplink(options) {
  if (options?.type === DeeplinkType.ScriptCommand) return createScriptCommandDeeplink(options);
  if (options?.type !== undefined && options.type !== DeeplinkType.Extension) throw new TypeError('invalid deeplink type');
  return createExtensionDeeplink(options);
}
