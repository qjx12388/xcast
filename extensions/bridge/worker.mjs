import { createInterface } from 'node:readline';
import { pathToFileURL } from 'node:url';
import { resolve } from 'node:path';
import { registerHooks, createRequire } from 'node:module';
import { readManifest } from './manifest.mjs';
import { configureRuntime, handleHostResult, handleToastAction, open, takeLegacyRenderedElement, ViewSession } from './sdk.mjs';
import { normalizeConfirmation, normalizeMentionItems, normalizeToolInput, normalizeToolResult, resolveConfirmation, toolModuleName } from './tools.mjs';

const root = process.argv[2] && resolve(process.argv[2]);
if (!root) throw new Error('usage: node worker.mjs EXTENSION_DIRECTORY');
const manifest = await readManifest(root);
const send = (message) => process.stdout.write(`${JSON.stringify(message)}\n`);
const sdkUrl = new URL('./sdk.mjs', import.meta.url).href;
const fileAccessUrl = new URL('./file-access.mjs', import.meta.url).href;
const utilsUrl = new URL('./utils.mjs', import.meta.url).href;
// The installed SDK and extension must use the same React dispatcher.
const sdkDirectory = new URL('./', import.meta.resolve('./sdk.mjs')).href;
const requireSDK = createRequire(import.meta.resolve('./sdk.mjs'));
const reactUrl = pathToFileURL(requireSDK.resolve('react')).href;
const jsxUrl = pathToFileURL(requireSDK.resolve('react/jsx-runtime')).href;
const jsxDevUrl = pathToFileURL(requireSDK.resolve('react/jsx-dev-runtime')).href;
registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === '@raycast/api') return { url: sdkUrl, shortCircuit: true };
    if (specifier === '@raycast/utils') return { url: utilsUrl, shortCircuit: true };
    if (specifier === 'react') return { url: reactUrl, shortCircuit: true };
    if (specifier === 'react/jsx-runtime') return { url: jsxUrl, shortCircuit: true };
    if (specifier === 'react/jsx-dev-runtime') return { url: jsxDevUrl, shortCircuit: true };
    if ((specifier === 'node:fs' || specifier === 'fs' || specifier === 'node:fs/promises' || specifier === 'fs/promises')
      && context.parentURL?.startsWith(pathToFileURL(`${root}/`).href)
      && !context.parentURL.startsWith(sdkDirectory)) {
      return { url: fileAccessUrl, shortCircuit: true };
    }
    return nextResolve(specifier, context);
  },
});
// Keep stdout reserved for the JSON-lines protocol when an extension logs.
console.log = (...args) => console.error(...args);
console.info = (...args) => console.error(...args);
console.debug = (...args) => console.error(...args);
send({ type: 'ready', protocol: 1, manifest });

let active = false;
let session;
let running;
let generation = 0;
const pendingControls = [];
const pendingConfirmations = new Map();
function waitForToolConfirmation(requestId, tool, confirmation) {
  return new Promise((resolve, reject) => {
    pendingConfirmations.set(requestId, { resolve, reject });
    send({ type: 'tool_confirmation', request_id: requestId, tool, confirmation });
  });
}
async function executeTool(request, epoch) {
  const name = toolModuleName(request.tool ?? request.command);
  const declaration = (manifest.tools ?? []).find(item => item.name === name);
  if (!declaration) throw new Error('unknown tool');
  const input = normalizeToolInput(request.input ?? request.arguments);
  const command = { name, mode: 'no-view', ...(declaration.preferences ? { preferences: declaration.preferences } : {}) };
  configureRuntime({ root, manifest, command, send, preferences: request.preferences, entryPointType: 'tool', launchType: request.launchType ?? 'userInitiated',
    raycastVersion: request.raycastVersion, appearance: request.appearance, textSize: request.textSize, isDevelopment: request.isDevelopment });
  const module = await import(pathToFileURL(resolve(root, 'dist', `${name}.js`)).href);
  if (epoch !== generation) return;
  if (typeof module.default !== 'function') throw new Error('tool must export default function');
  if (typeof module.confirmation === 'function') {
    const confirmation = normalizeConfirmation(await module.confirmation(input));
    if (confirmation) await waitForToolConfirmation(request.request_id, name, confirmation);
  }
  if (epoch !== generation) return;
  const result = await module.default(input);
  const isMentionSearch = declaration.functionalities?.includes('AI mention search');
  const isAiTool = declaration.functionalities?.includes('AI tool');
  if (isMentionSearch && (!isAiTool || Array.isArray(result) || (result && typeof result === 'object' && Array.isArray(result.items)))) {
    return normalizeMentionItems(result);
  }
  return normalizeToolResult(result);
}
async function executeResource(request, epoch) {
  const provider = manifest.resourceProvider;
  if (!provider) throw new Error('extension has no resourceProvider');
  if (typeof request.uri !== 'string' || !request.uri || request.uri.length > 8192) throw new TypeError('invalid resource URI');
  configureRuntime({ root, manifest, command: { name: provider, mode: 'no-view', preferences: [] }, send, preferences: request.preferences, entryPointType: 'tool', launchType: request.launchType ?? 'userInitiated',
    raycastVersion: request.raycastVersion, appearance: request.appearance, textSize: request.textSize, isDevelopment: request.isDevelopment });
  const module = await import(pathToFileURL(resolve(root, 'dist', `${provider}.js`)).href);
  if (epoch !== generation) return;
  if (typeof module.default !== 'function') throw new Error('resourceProvider must export default function');
  return normalizeToolResult(await module.default({ uri: request.uri }));
}
function drainControls() {
  if (!active && pendingControls.length && (session || pendingControls[0].type === 'toast_action')) {
    runControl(pendingControls.shift());
  }
}
function runControl(request) {
  const view = session;
  const epoch = generation;
  active = true;
  running = Promise.resolve().then(async () => {
    if (epoch !== generation) return;
    if (request.type === 'toast_action') await handleToastAction(request.toast_id, request.slot);
    else if (request.type === 'link') await view.openLinkAccessory();
    else if (request.type === 'metadata_link') {
      const target = String(request.target ?? '');
      if (!target || target.length > 4096) throw new Error('invalid metadata link target');
      await open(target);
    }
    else if (request.type === 'action') await view.action(request.action_id, request.event_type, request.date);
    else if (request.type === 'pop') await view.pop();
    else if (request.type === 'search') {
      if (Number.isSafeInteger(request.search_revision) && request.search_revision >= 0) {
        view.searchRevision = Math.max(view.searchRevision, request.search_revision);
      }
      await view.search(request.text ?? '');
    }
    else if (request.type === 'selection') {
      await view.selectItem(request.item_id ?? null, request.selection_revision);
    }
    else if (request.type === 'load_more') await view.loadMore();
    else if (request.type === 'dropdown') await view.selectDropdown(request.value);
    else if (request.type === 'focus') await view.focus(request.field_id);
    else await view.field(request.field_id, request.value ?? '');
    if (epoch === generation) send({ type: 'result', request_id: request.request_id, ok: true });
  }).catch(error => { if (epoch === generation) send({ type: 'result', request_id: request.request_id, ok: false, error: String(error.message ?? error) }); })
    .finally(() => { active = false; drainControls(); });
}
const legacyViews = new Map();
for await (const line of createInterface({ input: process.stdin })) {
  let request;
  try {
    request = JSON.parse(line);
    if (request.type === 'host_result' || request.type === 'host_chunk') {
      handleHostResult(request);
      continue;
    }
    if (request.type === 'close') {
      const epoch = ++generation;
      pendingControls.length = 0;
      for (const { reject } of pendingConfirmations.values()) reject(new Error('tool confirmation cancelled'));
      pendingConfirmations.clear();
      const closing = session;
      session = undefined;
      const finish = () => {
        try {
          closing?.stop();
          if (generation === epoch && session) { session.stop(); session = undefined; }
          send({ type: 'closed', request_id: request.request_id, ok: true });
        } catch (error) {
          send({ type: 'closed', request_id: request.request_id, ok: false, error: String(error.message ?? error) });
        }
      };
      if (active) void running.then(finish, finish);
      else finish();
      continue;
    }
    if (request.type === 'tool_confirmation_result') {
      resolveConfirmation(request.request_id, pendingConfirmations, request.approved === true);
      continue;
    }
    if (request.type === 'action' || request.type === 'toast_action' || request.type === 'link' || request.type === 'metadata_link' || request.type === 'pop' || request.type === 'search' || request.type === 'selection' || request.type === 'load_more' || request.type === 'dropdown' || request.type === 'field' || request.type === 'focus') {
      if (!session && request.type !== 'toast_action') throw new Error('no active view');
      if (active) pendingControls.push(request);
      else runControl(request);
      continue;
    }
    if (request.type === 'invoke_tool' || request.type === 'tool' || request.type === 'resource') {
      if (active) throw new Error('command already running');
      const epoch = generation;
      active = true;
      running = Promise.resolve().then(async () => {
        const value = request.type === 'resource' ? await executeResource(request, epoch) : await executeTool(request, epoch);
        if (epoch === generation) send({ type: 'result', request_id: request.request_id, ok: true, value });
      }).catch(error => {
        if (epoch === generation) send({ type: 'result', request_id: request.request_id, ok: false, error: String(error.message ?? error) });
      }).finally(() => { active = false; drainControls(); });
      continue;
    }
    if (request.type === 'invoke_widget') {
      if (active) throw new Error('command already running');
      const widgetName = request.widget ?? request.command;
      const declaration = (manifest.widgets ?? []).find(item => item.name === widgetName);
      if (!declaration) throw new Error('unknown widget');
      session?.stop();
      session = undefined;
      configureRuntime({
        root,
        manifest,
        command: {
          name: declaration.name,
          mode: 'widget',
          ...(declaration.preferences ? { preferences: declaration.preferences } : {}),
        },
        send,
        preferences: request.preferences,
        entryPointType: 'widget',
        launchType: 'background',
        raycastVersion: request.raycastVersion,
        appearance: request.appearance,
        textSize: request.textSize,
        isDevelopment: request.isDevelopment,
      });
      const epoch = generation;
      active = true;
      running = Promise.resolve().then(async () => {
        const module = await import(pathToFileURL(resolve(root, 'dist', `${declaration.name}.js`)).href);
        if (epoch !== generation) return;
        if (typeof module.default !== 'function') throw new Error('widget must export default function');
        session = new ViewSession(module.default, { launchType: 'background' }, message => {
          if (epoch === generation) send({ ...message, request_id: request.request_id });
        });
        await session.start();
        if (epoch === generation) send({ type: 'result', request_id: request.request_id, ok: true });
      }).catch(error => {
        if (epoch === generation) send({ type: 'result', request_id: request.request_id, ok: false, error: String(error.message ?? error) });
      }).finally(() => { active = false; drainControls(); });
      continue;
    }
    if (request.type !== 'invoke') throw new Error('unknown request');
    if (active) throw new Error('command already running');
    session?.stop();
    session = undefined;
    const command = manifest.commands.find((item) => item.name === request.command);
    if (!command) throw new Error('unknown command');
    if (!['no-view', 'view', 'menu-bar'].includes(command.mode)) throw new Error('unsupported command mode');
    configureRuntime({ root, manifest, command, send, preferences: request.preferences, launchType: request.launchType ?? 'userInitiated', launchContext: request.launchContext,
      raycastVersion: request.raycastVersion, appearance: request.appearance, textSize: request.textSize, isDevelopment: request.isDevelopment });
    const epoch = generation;
    active = true;
    running = Promise.resolve().then(async () => {
      const module = await import(pathToFileURL(resolve(root, 'dist', `${command.name}.js`)).href);
      if (epoch !== generation) return;
      const renderedElement = takeLegacyRenderedElement();
      if (renderedElement) legacyViews.set(command.name, renderedElement);
      const legacyElement = legacyViews.get(command.name);
      if (typeof module.default !== 'function' && !(legacyElement && command.mode === 'view')) {
        throw new Error('command must export default function or render a view');
      }
      const props = { launchType: request.launchType ?? 'userInitiated', arguments: request.arguments ?? {},
        ...(request.draftValues ? { draftValues: request.draftValues } : {}),
        ...(request.launchContext ? { launchContext: request.launchContext } : {}) };
      if (command.mode === 'view' || command.mode === 'menu-bar') {
        const component = legacyElement ? () => legacyElement : module.default;
        session = new ViewSession(component, props, message => {
          if (epoch === generation) send({ ...message, request_id: request.request_id });
        });
        await session.start();
      } else {
        await module.default(props);
      }
      if (epoch === generation) send({ type: 'result', request_id: request.request_id, ok: true });
    }).catch(error => {
      if (epoch === generation) send({ type: 'result', request_id: request.request_id, ok: false, error: String(error.message ?? error) });
    }).finally(() => { active = false; drainControls(); });
  } catch (error) {
    send({ type: 'result', request_id: request?.request_id, ok: false, error: String(error.message ?? error) });
  }
}
await running;
session?.stop();
