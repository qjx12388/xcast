import { createHash, randomBytes, randomUUID } from 'node:crypto';
import { mkdir, readFile, rename, writeFile } from 'node:fs/promises';
import { lstatSync, mkdirSync, readFileSync, realpathSync, renameSync, writeFileSync } from 'node:fs';
import { dirname, isAbsolute, join, relative, resolve, sep } from 'node:path';
import { homedir } from 'node:os';
import { fileURLToPath, pathToFileURL } from 'node:url';
import React from './node_modules/react/index.js';
import { renderToStaticMarkup } from './node_modules/react-dom/server.node.js';
import { create, act } from './node_modules/react-test-renderer/index.js';
import { Model as AIModel } from './ai-models.mjs';
import { configureHTTP } from './http.mjs';
import { isSafeEntryName } from './manifest.mjs';
import { configureSQL } from './sql.mjs';
import { configureProcess } from './process.mjs';
export { Color, Icon } from './constants.mjs';

const KEY_MODIFIERS = new Set(['cmd', 'ctrl', 'opt', 'alt', 'shift', 'windows']);

function normalizeShortcut(shortcut) {
  if (!shortcut || typeof shortcut !== 'object') return undefined;
  const platformShortcut = process.platform === 'win32'
    ? (shortcut.Windows ?? shortcut.windows ?? shortcut.macOS ?? shortcut)
    : (shortcut.macOS ?? shortcut.Windows ?? shortcut.windows ?? shortcut);
  if (!platformShortcut || !Array.isArray(platformShortcut.modifiers) || typeof platformShortcut.key !== 'string') {
    return undefined;
  }
  if (!platformShortcut.modifiers.every(value => KEY_MODIFIERS.has(value))) return undefined;
  return { modifiers: [...platformShortcut.modifiers], key: platformShortcut.key };
}

globalThis.IS_REACT_ACT_ENVIRONMENT = true;

let runtime;

export function configureRuntime(value) {
  const appearance = value?.appearance ?? process.env.XCAST_APPEARANCE;
  const textSize = value?.textSize ?? process.env.XCAST_TEXT_SIZE;
  runtime = { ...value,
    launchType: value?.launchType ?? 'userInitiated', entryPointType: value?.entryPointType ?? 'command',
    inWidgetAction: false,
    raycastVersion: value?.raycastVersion ?? process.env.XCAST_RAYCAST_VERSION ?? '0.1.6',
    isDevelopment: value?.isDevelopment ?? process.env.XCAST_DEVELOPMENT !== '0',
    appearance: appearance === 'light' ? 'light' : 'dark',
    textSize: textSize === 'large' ? 'large' : 'medium' };
  configureHTTP(hostCall); configureSQL(hostCall); configureProcess(hostCall);
  globalThis.__xcastReadSelectedFile = async (path, encoding) => {
    const result = await hostCall('file_read', { path: pathLike(path) });
    const buffer = Buffer.from(String(result?.data ?? ''), 'base64');
    return encoding && encoding !== 'buffer' ? buffer.toString(encoding) : buffer;
  };
}

function current() {
  if (!runtime) throw new Error('XCast extension runtime is not initialized');
  return runtime;
}

function assertWidgetInteractiveAllowed(api) {
  const ctx = current();
  if (ctx.entryPointType === 'widget' && !ctx.inWidgetAction) {
    throw new Error(`${api} requires an explicit widget action`);
  }
}

let extensionModelCache;
let extensionModelCacheKey;

function modelProviderName() {
  const provider = current().manifest?.ai?.modelProvider;
  return isSafeEntryName(provider) ? provider : undefined;
}

async function modelProviderModule() {
  const provider = modelProviderName();
  if (!provider || !current().root) return undefined;
  return import(pathToFileURL(resolve(current().root, 'dist', `${provider}.js`)).href);
}

async function extensionModels(force = false) {
  const provider = modelProviderName();
  if (!provider) return [];
  const key = `${current().root}:${provider}`;
  if (!force && extensionModelCache && extensionModelCacheKey === key) return extensionModelCache;
  const module = await modelProviderModule();
  if (typeof module?.getModels !== 'function') throw new Error('AI model provider must export getModels');
  const models = await module.getModels();
  if (!Array.isArray(models) || models.length > 256) throw new Error('AI model provider returned an invalid model list');
  const ids = new Set();
  for (const model of models) {
    if (!model || typeof model !== 'object' || typeof model.id !== 'string' || !model.id || model.id.length > 256
      || typeof model.title !== 'string' || !model.title || model.title.length > 512 || ids.has(model.id)) {
      throw new Error('AI model provider returned an invalid model');
    }
    ids.add(model.id);
  }
  extensionModelCache = models;
  extensionModelCacheKey = key;
  return models;
}

async function readModelStream(stream, emit) {
  const value = await stream;
  if (typeof value === 'string') { emit(value); return value; }
  const source = value?.textStream ?? value?.fullStream ?? value;
  let answer = '';
  if (source?.getReader) {
    const reader = source.getReader();
    try {
      while (true) {
        const next = await reader.read();
        if (next.done) break;
        const part = typeof next.value === 'string' ? next.value : next.value?.textDelta ?? next.value?.text;
        if (typeof part === 'string') { answer += part; emit(part); }
      }
    } finally { reader.releaseLock?.(); }
    return answer;
  }
  if (!source || typeof source[Symbol.asyncIterator] !== 'function') {
    throw new Error('AI model provider returned an unsupported stream');
  }
  for await (const chunk of source) {
    const part = typeof chunk === 'string' ? chunk : chunk?.textDelta ?? chunk?.text;
    if (typeof part === 'string') { answer += part; emit(part); }
  }
  return answer;
}

async function askExtensionModel(id, prompt, creativity, emit) {
  const models = await extensionModels();
  const model = models.find(item => item.id === id);
  if (!model) throw new Error(`AI model provider does not provide model: ${id}`);
  const module = await modelProviderModule();
  if (typeof module?.streamCompletion !== 'function') throw new Error('AI model provider must export streamCompletion');
  const sessionId = randomUUID();
  const request = {
    messages: [{ role: 'user', content: [{ type: 'text', text: prompt }] }],
    providerOptions: { raycast: { locale: 'en-US', currentDate: new Date().toISOString(), sessionId } },
    ...(creativity === undefined ? {} : { temperature: creativity }),
  };
  return readModelStream(module.streamCompletion(model, request), emit);
}

let nextCall = 0;
const pendingCalls = new Map();
function hostCall(method, payload, onChunk) {
  const callId = String(++nextCall);
  return new Promise((resolve, reject) => {
    pendingCalls.set(callId, { resolve, reject, onChunk });
    current().send({ type: 'host_call', call_id: callId, method, payload });
  });
}

function pathLike(value) {
  if (typeof value === 'string') return value;
  if (value instanceof URL) {
    try { return fileURLToPath(value); } catch (error) {
      if (value.protocol !== 'file:' || (value.hostname && value.hostname !== 'localhost') || /%2f/i.test(value.pathname) || /%(?![0-9a-f]{2})/i.test(value.pathname)) throw error;
      const parts = value.pathname.match(/%[0-9a-f]{2}|[^%]+|%/gi) ?? [];
      value = Buffer.concat(parts.map(part => /^%[0-9a-f]{2}$/i.test(part)
        ? Buffer.from([parseInt(part.slice(1), 16)]) : Buffer.from(part)));
    }
  }
  if (Buffer.isBuffer(value)) {
    try { return new TextDecoder('utf-8', { fatal: true }).decode(value); }
    catch { return { base64: value.toString('base64') }; }
  }
  throw new TypeError('path must be a string, Buffer, or file URL');
}

function pathFromWire(value) {
  if (typeof value === 'string') return value;
  if (!value || typeof value !== 'object' || Object.keys(value).length !== 1 || typeof value.base64 !== 'string' || value.base64.length > 5464) throw new TypeError('invalid encoded path');
  const bytes = Buffer.from(value.base64, 'base64');
  if (!bytes.length || bytes.length > 4096 || bytes.includes(0) || bytes.toString('base64') !== value.base64) throw new TypeError('invalid encoded path');
  return bytes;
}

function pathKey(value) { return JSON.stringify(pathLike(value)); }

// Raycast Quicklink.application accepts either an application name/path or an
// Application object returned by getApplications(). The host creation protocol
// stores this field as a string, so preserve the most specific executable
// identifier rather than serializing the object and silently dropping it.
function applicationLike(value) {
  if (typeof value === 'string') return value;
  if (!value || typeof value !== 'object') return undefined;
  for (const key of ['path', 'bundleId', 'windowsAppId', 'name']) {
    if (typeof value[key] === 'string' && value[key]) return value[key];
  }
  return undefined;
}

function clipboardContent(content) {
  if (typeof content === 'number' || typeof content === 'string') return { text: String(content) };
  if (content?.file !== undefined) return { file: pathLike(content.file) };
  if (typeof content?.html === 'string') return { html: content.html, ...(typeof content.text === 'string' ? { text: content.text } : {}) };
  if (typeof content?.text === 'string') return { text: content.text };
  throw new TypeError('clipboard content requires text, file, or html');
}

export function handleHostResult(message) {
  const pending = pendingCalls.get(message.call_id);
  if (!pending) return;
  if (message.type === 'host_chunk') {
    pending.onChunk?.(message.value);
    return;
  }
  pendingCalls.delete(message.call_id);
  if (message.ok) pending.resolve(message.value);
  else pending.reject(new Error(message.error ?? 'host operation failed'));
}

export const Clipboard = Object.freeze({
  async copy(content, options = {}) {
    await hostCall('clipboard_copy', { ...clipboardContent(content),
      ...(options.concealed === true ? { concealed: true } : {}),
      ...(options.transient === true ? { transient: true } : {}) });
  },
  async paste(content, options = {}) {
    await hostCall('clipboard_paste', { ...clipboardContent(content), closeMainWindow: options.closeMainWindow !== false });
  },
  async readText(options = {}) { return (await Clipboard.read(options)).text; },
  async read(options = {}) {
    const offset = options.offset === undefined ? 0 : options.offset;
    if (!Number.isInteger(offset) || offset < 0 || offset > 5) throw new RangeError('clipboard offset must be an integer from 0 to 5');
    const content = await hostCall('clipboard_read', { offset });
    if (content.file !== undefined) content.file = pathFromWire(content.file);
    return content;
  },
  async clear() { await hostCall('clipboard_clear', {}); },
});

export const AI = Object.freeze({
  Model: AIModel,
  async experimental_decide(input, options = {}) {
    if (!input || typeof input !== 'object' || Array.isArray(input)) throw new TypeError('AI decision input is required');
    if (!input.questions || typeof input.questions !== 'object' || Array.isArray(input.questions)) {
      throw new TypeError('AI decision questions are required');
    }
    const questions = input.questions;
    for (const [key, question] of Object.entries(questions)) {
      if (!key || !question || typeof question !== 'object' || !['noul', 'score', 'choice'].includes(question.type)
        || typeof question.instructions !== 'string' || !question.instructions.trim()) {
        throw new TypeError(`invalid AI decision question: ${key}`);
      }
      if (question.type === 'score' && (!Array.isArray(question.criteria) || question.criteria.length === 0
        || question.criteria.some(value => typeof value !== 'string'))) {
        throw new TypeError(`invalid AI decision score criteria: ${key}`);
      }
      if (question.type === 'choice' && (!question.criteria || typeof question.criteria !== 'object'
        || Array.isArray(question.criteria) || Object.keys(question.criteria).length === 0
        || Object.values(question.criteria).some(value => value !== null && typeof value !== 'string'))) {
        throw new TypeError(`invalid AI decision choice criteria: ${key}`);
      }
    }
    const state = typeof input.state === 'string' ? input.state : JSON.stringify(input.state);
    if (state === undefined) throw new TypeError('AI decision state must be JSON serializable');
    const prompt = [
      'Evaluate the state against the questions and return JSON only.',
      'The JSON must be an object keyed by question name.',
      'For noul return {"type":"noul","noul":number} with noul in [0,1].',
      'For score return {"type":"score","score":number,"confidence":number,"legend":object,"probabilities":object}; score is between 0 and the last criteria index.',
      'For choice return {"type":"choice","choice":one of the criteria keys,"confidence":number,"probabilities":object}.',
      `State:\n${state}`,
      `Questions:\n${JSON.stringify(questions)}`,
    ].join('\n');
    const answer = await AI.ask(prompt, { ...(options.signal ? { signal: options.signal } : {}) });
    let parsed;
    try { parsed = JSON.parse(answer.replace(/^```(?:json)?\s*|\s*```$/g, '')); }
    catch { throw new Error('AI decision returned invalid JSON'); }
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) throw new Error('AI decision returned invalid JSON');
    for (const [key, question] of Object.entries(questions)) {
      const result = parsed[key];
      if (!result || result.type !== question.type) throw new Error(`AI decision missing answer: ${key}`);
      if (question.type === 'noul') {
        if (typeof result.noul !== 'number' || result.noul < 0 || result.noul > 1) throw new Error(`AI decision invalid answer: ${key}`);
      } else if (question.type === 'score') {
        if (typeof result.score !== 'number' || result.score < 0 || result.score > question.criteria.length - 1
          || typeof result.confidence !== 'number' || result.confidence < 0 || result.confidence > 1
          || !result.legend || typeof result.legend !== 'object' || Array.isArray(result.legend)
          || Object.values(result.legend).some(value => typeof value !== 'string')
          || !result.probabilities || typeof result.probabilities !== 'object' || Array.isArray(result.probabilities)
          || Object.values(result.probabilities).some(value => typeof value !== 'number' || value < 0 || value > 1)) {
          throw new Error(`AI decision invalid answer: ${key}`);
        }
      } else {
        if (typeof result.choice !== 'string' || !Object.hasOwn(question.criteria, result.choice)
          || typeof result.confidence !== 'number' || result.confidence < 0 || result.confidence > 1
          || !result.probabilities || typeof result.probabilities !== 'object') throw new Error(`AI decision invalid answer: ${key}`);
      }
    }
    return parsed;
  },
  ask(prompt, options = {}) {
    if (typeof prompt !== 'string' || !prompt.trim()) throw new TypeError('AI prompt is required');
    if (options.signal !== undefined && !(options.signal instanceof AbortSignal)) {
      throw new TypeError('AI signal must be an AbortSignal');
    }
    const listeners = new Set();
    const model = typeof options.model === 'string' ? options.model : options.model?.id;
    let creativity;
    if (typeof options.creativity === 'number') creativity = Math.max(0, Math.min(2, options.creativity));
    else if (options.creativity !== undefined) {
      const levels = { none: 0, low: 0.3, medium: 0.7, high: 1.2, maximum: 2 };
      if (!Object.hasOwn(levels, options.creativity)) throw new TypeError('invalid AI creativity');
      creativity = levels[options.creativity];
    }
    const localModel = typeof options.model === 'object' && options.model !== null && typeof options.model.id === 'string'
      && modelProviderName();
    const payload = { prompt, ...(model ? { model } : {}), ...(creativity === undefined ? {} : { creativity }) };
    const request = localModel
      ? askExtensionModel(model, prompt, creativity, chunk => {
        if (!options.signal?.aborted) for (const listener of listeners) listener(chunk);
      })
      : hostCall('ai_ask', payload, chunk => {
        if (!options.signal?.aborted) for (const listener of listeners) listener(chunk);
      });
    const aborted = new Promise((_, reject) => {
      if (options.signal) {
        const rejectAbort = () => reject(options.signal.reason ?? new Error('AI request aborted'));
        if (options.signal.aborted) rejectAbort();
        else options.signal.addEventListener('abort', rejectAbort, { once: true });
      }
    });
    const pending = options.signal ? Promise.race([request, aborted]) : request;
    const result = pending.then(text => {
      if (options.signal?.aborted) throw options.signal.reason ?? new Error('AI request aborted');
      return text;
    });
    result.on = (event, listener) => {
      if (event !== 'data' || typeof listener !== 'function') throw new TypeError('AI.ask supports data listeners');
      listeners.add(listener);
    };
    return result;
  },
  async refreshModels() {
    if (modelProviderName()) {
      await extensionModels(true);
      return;
    }
    await hostCall('ai_refresh_models', {});
  },
});
export const unstable_AI = AI;

const oauthRedirectURIs = Object.freeze({
  web: undefined, // Configured host-owned HTTPS relay, never Raycast's relay.
  app: 'xcast://oauth',
  appURI: 'dev.xcast.xcast:/oauth',
  clientIdMetadataDocument: 'dev.xcast.xcast:/oauth',
  // XCast-specific transport for providers that register a local callback.
  loopback: 'http://127.0.0.1:18443/callback',
});

function oauthURL(value, purpose, redirect = false) {
  const url = new URL(value);
  const loopback = url.protocol === 'http:' && ['127.0.0.1', 'localhost'].includes(url.hostname);
  const app = redirect && ((url.protocol === 'dev.xcast.xcast:' && !url.host && url.pathname === '/oauth')
    || (url.protocol === 'xcast:' && url.host === 'oauth' && url.pathname === ''));
  if ((!app && url.protocol !== 'https:' && !loopback) || url.username || url.password || url.hash) {
    throw new TypeError(`OAuth ${purpose} must use HTTPS, loopback, or a supported callback scheme without credentials or fragment`);
  }
  if (redirect) {
    if (loopback && (url.hostname !== '127.0.0.1' || !url.port || url.port === '0' || url.pathname !== '/callback' || url.search)) throw new TypeError('OAuth loopback redirect must use http://127.0.0.1:<port>/callback');
    for (const key of ['state', 'code', 'error', 'packageName', 'package_name']) {
      const values = url.searchParams.getAll(key);
      if (values.length > (key.startsWith('package') ? 1 : 0)) throw new TypeError(`invalid OAuth redirect parameter: ${key}`);
    }
  }
  return url;
}

export const OAuth = Object.freeze({
  // CIMD is the client's identity; deployments must publish their own document.
  get clientIdMetadataDocument() {
    return process.env.XCAST_OAUTH_CLIENT_METADATA_URL?.trim() || undefined;
  },
  RedirectMethod: Object.freeze({ Web: 'web', App: 'app', AppURI: 'appURI', ClientIdMetadataDocument: 'clientIdMetadataDocument', Loopback: 'loopback' }),
  // Host-mediated Docker OAuth. No bearer or refresh token crosses the bridge.
  HostClient: class HostClient {
    constructor({ providerId }) {
      if (typeof providerId !== 'string' || !providerId || providerId.length > 128) throw new TypeError('OAuth provider ID required');
      this.providerId = providerId;
    }
    async connect() { assertWidgetInteractiveAllowed('OAuth.HostClient.connect'); return await hostCall('oauth_connect', { providerId: this.providerId }); }
    async status() { return await hostCall('oauth_status', { providerId: this.providerId }); }
    async request({ url, method = 'GET', body } = {}) {
      if (typeof url !== 'string' || typeof method !== 'string' || (body !== undefined && typeof body !== 'string')) throw new TypeError('OAuth request requires a URL, method and optional string body');
      return await hostCall('oauth_request', { providerId: this.providerId, url, method, ...(body === undefined ? {} : { body }) });
    }
    async disconnect() { return await hostCall('oauth_remove_tokens', { providerId: this.providerId }); }
  },
  PKCEClient: class PKCEClient {
    constructor(options) {
      if (!options?.providerName || !options?.redirectMethod) throw new TypeError('OAuth provider name and redirect method are required');
      if (!Object.hasOwn(oauthRedirectURIs, options.redirectMethod)) throw new TypeError('unsupported OAuth redirect method');
      this.providerName = options.providerName;
      this.providerId = options.providerId;
      this.redirectMethod = options.redirectMethod;
      this.providerIcon = options.providerIcon;
      this.description = options.description;
      this.revocationEndpoint = options.revocationEndpoint;
    }
    async authorizationRequest(options) {
      if (this.authorizing) throw new Error('OAuth authorization is already in progress');
      const endpoint = oauthURL(options.endpoint, 'endpoint');
      const clientId = options.clientId ?? (this.redirectMethod === 'clientIdMetadataDocument' ? OAuth.clientIdMetadataDocument : undefined);
      if (typeof clientId !== 'string' || !clientId) throw new TypeError('OAuth client ID is required; CIMD needs XCAST_OAUTH_CLIENT_METADATA_URL or an explicit clientId');
      if (this.redirectMethod === 'clientIdMetadataDocument' && oauthURL(clientId, 'client metadata URL').protocol !== 'https:') {
        throw new TypeError('OAuth client metadata URL must use HTTPS');
      }
      const codeVerifier = randomBytes(32).toString('base64url');
      const codeChallenge = createHash('sha256').update(codeVerifier).digest('base64url');
      const state = randomBytes(24).toString('base64url');
      const configuredRedirect = options.extraParameters?.redirect_uri
        ?? (this.redirectMethod === 'web' ? process.env.XCAST_OAUTH_WEB_REDIRECT : oauthRedirectURIs[this.redirectMethod]);
      if (!configuredRedirect) throw new TypeError('OAuth Web requires an XCast-owned HTTPS relay: configure XCAST_OAUTH_WEB_REDIRECT or extraParameters.redirect_uri; use App/AppURI for native callbacks');
      let redirect = oauthURL(configuredRedirect, 'redirect URI', true);
      if (!options.extraParameters?.redirect_uri && ['app', 'appURI'].includes(this.redirectMethod)) {
        redirect.searchParams.set('package_name', runtime?.manifest?.name ?? 'Extension');
      }
      let redirectURI = redirect.toString();
      if (this.redirectMethod === 'web' && !redirectURI.startsWith('https://')) throw new TypeError('OAuth Web redirect must use HTTPS');
      const url = new URL(endpoint);
      for (const [key, value] of Object.entries(options.extraParameters ?? {})) {
        if (typeof value !== 'string') throw new TypeError('OAuth extra parameters must be strings');
        if (['state', 'client_id', 'response_type', 'code_challenge', 'code_challenge_method'].includes(key)) throw new TypeError(`OAuth ${key} cannot be overridden`);
        url.searchParams.set(key, value);
      }
      const loopbackPrepared = redirect.protocol === 'http:';
      if (loopbackPrepared) {
        const prepared = await hostCall('oauth_prepare_loopback', { providerName: this.providerName, providerId: this.providerId, clientId, state,
          ...(options.extraParameters?.redirect_uri ? { redirectURI } : {}) });
        redirect = oauthURL(prepared.redirectURI, 'prepared redirect URI', true);
        redirectURI = redirect.toString();
      }
      this.loopbackPrepared = loopbackPrepared;
      for (const [key, value] of Object.entries({ response_type: 'code', client_id: clientId, redirect_uri: redirectURI,
        scope: options.scope ?? '', state, code_challenge: codeChallenge, code_challenge_method: 'S256' })) url.searchParams.set(key, value);
      this.clientId = clientId;
      this.state = state;
      this.codeVerifier = codeVerifier;
      this.redirectURI = redirectURI;
      this.codeChallenge = codeChallenge;
      this.authorizationCode = undefined;
      return { clientId, codeVerifier, codeChallenge, state, redirectURI, toURL: () => url.toString() };
    }
    async authorize(options) {
      assertWidgetInteractiveAllowed('OAuth.PKCEClient.authorize');
      const url = typeof options?.toURL === 'function' ? options.toURL() : options?.url;
      if (typeof url !== 'string' || !this.state) throw new TypeError('create an OAuth authorization request first');
      if (this.authorizing) throw new Error('OAuth authorization is already in progress');
      const parsed = oauthURL(url, 'authorization URL');
      const expected = { state: this.state, client_id: this.clientId, redirect_uri: this.redirectURI,
        response_type: 'code', code_challenge: this.codeChallenge, code_challenge_method: 'S256' };
      for (const [key, value] of Object.entries(expected)) {
        const values = parsed.searchParams.getAll(key);
        if (values.length !== 1 || values[0] !== value) throw new TypeError(`OAuth ${key} mismatch`);
      }
      this.authorizing = true;
      try {
        const response = await hostCall('oauth_authorize', { providerName: this.providerName, providerId: this.providerId, loopbackPrepared: this.loopbackPrepared, url: parsed.toString(), clientId: this.clientId,
          codeChallenge: this.codeChallenge, state: this.state, redirectURI: this.redirectURI });
        this.authorizationCode = response.authorizationCode;
        return response;
      } finally { this.authorizing = false; }
    }
    async exchangeCode({ endpoint, authorizationCode, extraParameters = {}, bodyEncoding = 'url-encoded', rawResponse = false }) {
      if (!this.clientId || !this.codeVerifier || !authorizationCode || authorizationCode !== this.authorizationCode) throw new TypeError('OAuth authorization code and matching request are required');
      return await hostCall('oauth_exchange_code', { providerName: this.providerName, providerId: this.providerId, endpoint, authorizationCode,
        clientId: this.clientId, codeVerifier: this.codeVerifier, redirectURI: this.redirectURI, extraParameters, bodyEncoding, rawResponse });
    }
    // XCast host transport for OAuthService; does not grant worker networking.
    async refreshTokens({ endpoint, clientId, refreshToken, bodyEncoding = 'url-encoded', rawResponse = false }) {
      return await hostCall('oauth_refresh_tokens', { providerName: this.providerName, providerId: this.providerId, endpoint, clientId, refreshToken, bodyEncoding, rawResponse });
    }
    async setTokens(options) {
      const accessToken = options?.accessToken ?? options?.access_token;
      if (typeof accessToken !== 'string' || !accessToken) throw new TypeError('OAuth access token required');
      const tokens = { accessToken, refreshToken: options.refreshToken ?? options.refresh_token,
        idToken: options.idToken ?? options.id_token, expiresIn: options.expiresIn ?? options.expires_in,
        scope: Array.isArray(options.scope) ? options.scope.join(' ') : options.scope };
      await hostCall('oauth_set_tokens', { providerName: this.providerName, providerId: this.providerId, clientId: this.clientId, tokens,
        revocationEndpoint: this.revocationEndpoint });
    }
    async getTokens() {
      const value = await hostCall('oauth_get_tokens', { providerName: this.providerName, providerId: this.providerId });
      if (!value) return undefined;
      return { ...value, updatedAt: new Date(value.updatedAt),
        isExpired() { return typeof this.expiresIn === 'number' && Date.now() >= this.updatedAt.getTime() + this.expiresIn * 1000 - 5000; } };
    }
    async removeTokens() { await hostCall('oauth_remove_tokens', { providerName: this.providerName, providerId: this.providerId }); }
  },
});

export const LaunchType = Object.freeze({ UserInitiated: 'userInitiated', Background: 'background' });

export async function launchCommand(options) {
  if (!options || typeof options.name !== 'string' || !options.name) throw new TypeError('command name is required');
  if (!Object.values(LaunchType).includes(options.type)) throw new TypeError('invalid launch type');
  if (options.context !== undefined && options.context !== null
    && (typeof options.context !== 'object' || Array.isArray(options.context))) throw new TypeError('launch context must be an object');
  if (options.extensionName !== undefined && (typeof options.extensionName !== 'string' || !options.extensionName
    || typeof options.ownerOrAuthorName !== 'string' || !options.ownerOrAuthorName)) throw new TypeError('cross-extension launch requires extensionName and ownerOrAuthorName');
  if (options.fallbackText !== undefined && typeof options.fallbackText !== 'string') throw new TypeError('fallbackText must be a string');
  const payload = { name: options.name, type: options.type, context: options.context ?? {},
    extensionName: options.extensionName, ownerOrAuthorName: options.ownerOrAuthorName,
    fallbackText: options.fallbackText, arguments: options.arguments ?? {}, draftValues: options.draftValues };
  await hostCall('launch_command', payload);
  if (options.type === LaunchType.UserInitiated) current().send({ type: 'launch_command', launch: payload });
}

export async function updateCommandMetadata(metadata) {
  if (!metadata || typeof metadata !== 'object' || Array.isArray(metadata)) throw new TypeError('command metadata must be an object');
  if (metadata.subtitle !== undefined && metadata.subtitle !== null && typeof metadata.subtitle !== 'string') {
    throw new TypeError('command subtitle must be a string or null');
  }
  if (metadata.subtitle !== undefined) await hostCall('update_command_metadata', { subtitle: metadata.subtitle });
}

function storagePath() {
  const { root } = current();
  const base = process.env.XCAST_DATA_DIR ?? join(homedir(), 'Library', 'Application Support', 'XCast');
  const id = createHash('sha256').update(root).digest('hex');
  return join(base, 'extensions', id, 'storage.json');
}

async function readStorage() {
  try { return JSON.parse(await readFile(storagePath(), 'utf8')); }
  catch (error) {
    if (error.code === 'ENOENT') return {};
    throw error;
  }
}

async function writeStorage(data) {
  const path = storagePath();
  await mkdir(dirname(path), { recursive: true, mode: 0o700 });
  const temporary = `${path}.${randomUUID()}.tmp`;
  await writeFile(temporary, JSON.stringify(data), { mode: 0o600 });
  await rename(temporary, path);
}

let storageQueue = Promise.resolve();
function updateStorage(update) {
  const next = storageQueue.then(async () => {
    const data = await readStorage();
    await writeStorage(update(data));
  });
  storageQueue = next.catch(() => {});
  return next;
}

export const LocalStorage = Object.freeze({
  async allItems() { await storageQueue; return await readStorage(); },
  async getItem(key) { await storageQueue; return (await readStorage())[String(key)]; },
  async setItem(key, value) {
    if (!['string', 'number', 'boolean'].includes(typeof value)) throw new TypeError('unsupported storage value');
    await updateStorage(data => { data[String(key)] = value; return data; });
  },
  async removeItem(key) { await updateStorage(data => { delete data[String(key)]; return data; }); },
  async clear() { await updateStorage(() => ({})); },
});

export class Cache {
  static STORAGE_DIRECTORY_NAME = 'cache';
  static DEFAULT_CAPACITY = 10 * 1024 * 1024;

  constructor(options = {}) {
    const capacity = options.capacity ?? Cache.DEFAULT_CAPACITY;
    if (!Number.isSafeInteger(capacity) || capacity < 0) throw new TypeError('cache capacity must be a non-negative integer');
    this.capacity = capacity;
    this.subscribers = new Set();
    const support = dirname(storagePath());
    const base = options.directory === undefined ? join(support, Cache.STORAGE_DIRECTORY_NAME)
      : resolve(support, String(options.directory));
    const pathFromSupport = relative(support, base);
    if (isAbsolute(pathFromSupport) || pathFromSupport === '..' || pathFromSupport.startsWith(`..${sep}`)) {
      throw new Error('cache directory must be inside the extension support directory');
    }
    mkdirSync(support, { recursive: true, mode: 0o700 });
    const realSupport = realpathSync(support);
    let realBase = realSupport;
    for (const part of pathFromSupport.split(sep).filter(Boolean)) {
      realBase = join(realBase, part);
      try {
        if (lstatSync(realBase).isSymbolicLink()) throw new Error('cache directory cannot contain symbolic links');
      } catch (error) {
        if (error.code !== 'ENOENT') throw error;
        mkdirSync(realBase, { mode: 0o700 });
      }
    }
    const namespace = options.namespace === undefined ? 'default'
      : createHash('sha256').update(String(options.namespace)).digest('hex');
    this.storageDirectory = join(realBase, namespace);
    this.file = join(this.storageDirectory, 'entries.json');
    mkdirSync(this.storageDirectory, { recursive: true, mode: 0o700 });
    if (lstatSync(this.storageDirectory).isSymbolicLink()) throw new Error('cache namespace cannot be a symbolic link');
  }

  read() {
    try { return new Map(JSON.parse(readFileSync(this.file, 'utf8'))); }
    catch (error) {
      if (error.code === 'ENOENT') return new Map();
      throw error;
    }
  }

  write(entries) {
    const temporary = `${this.file}.${randomUUID()}.tmp`;
    writeFileSync(temporary, JSON.stringify([...entries]), { mode: 0o600 });
    renameSync(temporary, this.file);
  }

  notify(key, data) {
    for (const subscriber of this.subscribers) subscriber(key, data);
  }

  key(value) {
    if (typeof value !== 'string') throw new TypeError('cache key must be a string');
    return value;
  }

  get(key) {
    key = this.key(key);
    const entries = this.read();
    const value = entries.get(key);
    if (value === undefined) return undefined;
    entries.delete(key);
    entries.set(key, value);
    this.write(entries);
    return value;
  }

  has(key) { return this.read().has(this.key(key)); }
  get isEmpty() { return this.read().size === 0; }

  set(key, data) {
    if (typeof key !== 'string' || typeof data !== 'string') throw new TypeError('cache key and data must be strings');
    const entries = this.read();
    entries.delete(key);
    entries.set(key, data);
    let size = [...entries.values()].reduce((total, value) => total + Buffer.byteLength(value), 0);
    while (size > this.capacity) {
      const oldest = entries.keys().next().value;
      size -= Buffer.byteLength(entries.get(oldest));
      entries.delete(oldest);
    }
    this.write(entries);
    this.notify(key, data);
  }

  remove(key) {
    key = this.key(key);
    const entries = this.read();
    if (!entries.has(key)) return false;
    entries.delete(key);
    this.write(entries);
    this.notify(key, undefined);
    return true;
  }

  clear(options = {}) {
    if (options === null || typeof options !== 'object' || Array.isArray(options)) {
      throw new TypeError('cache clear options must be an object');
    }
    this.write(new Map());
    if (options.notifySubscribers !== false) this.notify(undefined, undefined);
  }

  subscribe(subscriber) {
    if (typeof subscriber !== 'function') throw new TypeError('cache subscriber must be a function');
    this.subscribers.add(subscriber);
    return () => { this.subscribers.delete(subscriber); };
  }
}
export const allLocalStorageItems = LocalStorage.allItems;
export const getLocalStorageItem = LocalStorage.getItem;
export const setLocalStorageItem = LocalStorage.setItem;
export const removeLocalStorageItem = LocalStorage.removeItem;
export const clearLocalStorage = LocalStorage.clear;
export const copyTextToClipboard = Clipboard.copy;
export const pasteText = Clipboard.paste;
export const clearClipboard = Clipboard.clear;

export function captureException(exception) {
  const detail = String(exception instanceof Error ? exception.stack ?? exception.message : exception);
  console.error('[XCast extension exception]', detail);
  runtime?.send?.({ type: 'diagnostic', kind: 'exception', detail });
}

export function captureMemorySnapshot(label) {
  if (typeof label !== 'string') throw new TypeError('memory snapshot label must be a string');
  if (process.env.XCAST_MEMORY_REPORTING !== '1') return;
  const detail = JSON.stringify({ label, ...process.memoryUsage() });
  console.error('[XCast extension memory]', detail);
  runtime?.send?.({ type: 'diagnostic', kind: 'memory', detail });
}

export class Toast {
  static Style = Object.freeze({ Success: 'SUCCESS', Failure: 'FAILURE', Animated: 'ANIMATED' });

  constructor(options) {
    if (!options?.title) throw new TypeError('toast title is required');
    this.options = { ...options, style: options.style ?? Toast.Style.Success };
    this.visible = false;
    this.shownDisplay = undefined;
    this.id = randomUUID();
  }

  get style() { return this.options.style; }
  set style(value) { this.options.style = value; this.update(); }
  get title() { return this.options.title; }
  set title(value) { this.options.title = value; this.update(); }
  get message() { return this.options.message; }
  set message(value) { this.options.message = value; this.update(); }
  get primaryAction() { return this.options.primaryAction; }
  set primaryAction(value) { this.options.primaryAction = value; this.update(); }
  get secondaryAction() { return this.options.secondaryAction; }
  set secondaryAction(value) { this.options.secondaryAction = value; this.update(); }

  update() { if (this.visible) void this.show(); }

  async show() {
    assertWidgetInteractiveAllowed('showToast');
    const display = this.message ? `${this.title} — ${this.message}` : this.title;
    const action = value => value && typeof value.onAction === 'function'
      ? { title: String(value.title ?? ''), shortcut: normalizeShortcut(value.shortcut) } : undefined;
    current().send({ type: 'toast', id: this.id, style: this.style, title: this.title,
      message: this.message, display,
      ...(action(this.primaryAction) && { primaryAction: action(this.primaryAction) }),
      ...(action(this.secondaryAction) && { secondaryAction: action(this.secondaryAction) }) });
    visibleToasts.set(this.id, this);
    this.shownDisplay = display;
    this.visible = true;
  }

  async hide() {
    if (!this.visible) return;
    current().send({ type: 'toast_hide', id: this.id, display: this.shownDisplay });
    this.visible = false;
    this.shownDisplay = undefined;
    visibleToasts.delete(this.id);
  }
}
export const ToastStyle = Toast.Style;

const visibleToasts = new Map();
const MAX_VISIBLE_HUDS = 16;
export async function handleToastAction(id, slot) {
  const toast = visibleToasts.get(String(id));
  if (!toast?.visible) throw new Error('toast is no longer visible');
  const action = slot === 'primary' ? toast.primaryAction : slot === 'secondary' ? toast.secondaryAction : undefined;
  if (typeof action?.onAction !== 'function') throw new Error('unknown toast action');
  if (toast.kind === 'hud') {
    toast.visible = false;
    visibleToasts.delete(toast.id);
    await action.onAction();
    return;
  }
  await action.onAction(toast);
}

export async function showToast(options, title, message) {
  const value = typeof options === 'object' ? options : { style: options, title, message };
  const toast = new Toast(value);
  await toast.show();
  return toast;
}

export const PopToRootType = Object.freeze({ Default: 'default', Immediate: 'immediate', Suspended: 'suspended' });

function windowCloseOptions(options = {}) {
  if (options === null || typeof options !== 'object') throw new TypeError('window options must be an object');
  const { clearRootSearch = false, popToRootType = PopToRootType.Default } = options;
  if (typeof clearRootSearch !== 'boolean') throw new TypeError('clearRootSearch must be a boolean');
  if (!Object.values(PopToRootType).includes(popToRootType)) throw new TypeError('invalid popToRootType');
  return { clearRootSearch, popToRootType };
}

function normalizeHudAction(action, label) {
  if (action === undefined) return undefined;
  if (!action || typeof action !== 'object' || typeof action.title !== 'string' || !action.title || typeof action.onAction !== 'function') {
    throw new TypeError(`${label} must have a non-empty title and onAction function`);
  }
  return { title: action.title, onAction: action.onAction };
}

export async function showHUD(title, options = {}) {
  assertWidgetInteractiveAllowed('showHUD');
  const closeOptions = windowCloseOptions(options);
  const primaryAction = normalizeHudAction(options.primaryAction, 'primaryAction');
  const secondaryAction = normalizeHudAction(options.secondaryAction, 'secondaryAction');
  const id = randomUUID();
  if (primaryAction || secondaryAction) {
    const hudIds = [...visibleToasts.values()].filter(entry => entry.kind === 'hud').map(entry => entry.id);
    while (hudIds.length >= MAX_VISIBLE_HUDS) visibleToasts.delete(hudIds.shift());
    visibleToasts.set(id, { id, visible: true, kind: 'hud', primaryAction, secondaryAction });
  }
  await hostCall('close_main_window', {});
  current().send({
    type: 'hud',
    id,
    title: String(title),
    ...closeOptions,
    ...(primaryAction ? { primaryAction: { title: primaryAction.title } } : {}),
    ...(secondaryAction ? { secondaryAction: { title: secondaryAction.title } } : {}),
  });
}

export const Alert = Object.freeze({ ActionStyle: Object.freeze({
  Default: 'default', Cancel: 'cancel', Destructive: 'destructive',
}) });
export const AlertActionStyle = Alert.ActionStyle;

export async function confirmAlert(options) {
  assertWidgetInteractiveAllowed('confirmAlert');
  if (!options || typeof options.title !== 'string' || !options.title) {
    throw new TypeError('alert title is required');
  }
  const confirmed = await hostCall('confirm_alert', {
    title: options.title,
    message: String(options.message ?? ''),
    ...(iconSource(options.icon) ? { icon: iconSource(options.icon) } : {}),
    ...(iconFallback(options.icon) ? { iconFallback: iconFallback(options.icon) } : {}),
    ...(iconTint(options.icon) ? { iconTint: iconTint(options.icon) } : {}),
    primaryTitle: String(options.primaryAction?.title ?? 'Confirm'),
    dismissTitle: String(options.dismissAction?.title ?? 'Cancel'),
    rememberUserChoice: options.rememberUserChoice === true,
    primaryStyle: options.primaryAction?.style ?? Alert.ActionStyle.Default,
    dismissStyle: options.dismissAction?.style ?? Alert.ActionStyle.Cancel,
  });
  if (confirmed) await options.primaryAction?.onAction?.();
  else await options.dismissAction?.onAction?.();
  return confirmed;
}

export async function open(target, application) {
  const app = typeof application === 'string' ? application : application?.path ?? application?.name;
  await hostCall('open', { target: Buffer.isBuffer(target) || (target instanceof URL && target.protocol === 'file:') ? pathLike(target) : String(target), ...(app ? { application: app } : {}) });
}

export async function showInFinder(path) {
  await hostCall('show_in_finder', { path: pathLike(path) });
}

export async function getApplications(path) {
  return await hostCall('get_applications', path === undefined ? {} : { path: pathLike(path) });
}

export async function getDefaultApplication(path) {
  return await hostCall('get_default_application', { path: pathLike(path) });
}

export async function getFrontmostApplication() {
  return await hostCall('get_frontmost_application', {});
}

export const WindowManagement = Object.freeze({
  DesktopType: Object.freeze({ User: 'user', FullScreen: 'fullscreen' }),
  async getActiveWindow() { return await hostCall('window_get_active', {}); },
  async getWindowsOnActiveDesktop() { return await hostCall('window_get_windows', {}); },
  async getDesktops() { return await hostCall('window_get_desktops', {}); },
  async setWindowBounds(options) {
    if (!options || typeof options.id !== 'string' || !options.id) throw new TypeError('window id required');
    if (!options.bounds && (typeof options.desktopId !== 'string' || !options.desktopId)) {
      throw new TypeError('window bounds or desktop id required');
    }
    await hostCall('window_set_bounds', options);
  },
});

export const BrowserExtension = Object.freeze({
  async getTabs() { return await hostCall('browser_get_tabs', {}); },
  async getContent(options = {}) {
    if (!options || typeof options !== 'object' || Array.isArray(options)) throw new TypeError('content options must be an object');
    const { format = 'html', cssSelector, tabId } = options;
    if (!['html', 'text', 'markdown'].includes(format)) throw new TypeError('invalid content format');
    if (cssSelector !== undefined && (typeof cssSelector !== 'string' || format === 'markdown')) {
      throw new TypeError('cssSelector must be a string and is unavailable for markdown');
    }
    if (tabId !== undefined && (!Number.isSafeInteger(tabId) || tabId < 0)) throw new TypeError('invalid tabId');
    return await hostCall('browser_get_content', { format, cssSelector, tabId });
  },
});

export async function getSelectedFinderItems() {
  return (await hostCall('get_selected_finder_items', {})).map(item => ({ ...item, path: pathFromWire(item.path) }));
}

export async function getSelectedText() {
  return await hostCall('get_selected_text', {});
}

export async function trash(path) {
  const paths = Array.isArray(path) ? path : [path];
  await hostCall('trash', { paths: paths.map(pathLike) });
}

export async function closeMainWindow(options = {}) {
  const closeOptions = windowCloseOptions(options);
  await hostCall('close_main_window', {});
  current().send({ type: 'window_closed', ...closeOptions });
}

export async function clearSearchBar(options = {}) {
  if (!currentSession) throw new Error('search bar is available only in a view');
  if (options === null || typeof options !== 'object' || Array.isArray(options)) {
    throw new TypeError('clearSearchBar options must be an object');
  }
  const { forceScrollToTop = true } = options;
  if (typeof forceScrollToTop !== 'boolean') throw new TypeError('forceScrollToTop must be a boolean');
  await currentSession.search('');
  current().send({ type: 'search_clear_request', forceScrollToTop });
}

export async function popToRoot(options = {}) {
  if (!currentSession) throw new Error('navigation is available only in a view');
  await currentSession.popToRoot();
  if (options.clearSearchBar) await clearSearchBar();
}

function resolvePlatformDefault(value) {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return value;
  const keys = Object.keys(value);
  if (keys.length === 0 || keys.every(key => key === 'macOS' || key === 'Windows')) {
    const platformKey = process.platform === 'win32' ? 'Windows' : 'macOS';
    return Object.prototype.hasOwnProperty.call(value, platformKey) ? value[platformKey] : undefined;
  }
  return value;
}

function entryPointPreferences() {
  const ctx = current();
  if (Array.isArray(ctx.command?.preferences)) return ctx.command.preferences;
  if (ctx.entryPointType === 'tool' && Array.isArray(ctx.manifest?.tools)) {
    const tool = ctx.manifest.tools.find(item => item?.name === ctx.command?.name);
    if (Array.isArray(tool?.preferences)) return tool.preferences;
  }
  if (ctx.entryPointType === 'widget' && Array.isArray(ctx.manifest?.widgets)) {
    const widget = ctx.manifest.widgets.find(item => item?.name === ctx.command?.name);
    if (Array.isArray(widget?.preferences)) return widget.preferences;
  }
  return [];
}

export function getPreferenceValues() {
  const defaults = {};
  for (const preference of [...(current().manifest?.preferences ?? []), ...entryPointPreferences()]) {
    if (typeof preference?.name !== 'string' || preference.default === undefined) continue;
    const resolved = resolvePlatformDefault(preference.default);
    if (resolved !== undefined) defaults[preference.name] = resolved;
  }
  const raw = current().preferences ?? process.env.XCAST_EXTENSION_PREFERENCES;
  if (raw === undefined || raw === '') return defaults;
  const preferences = typeof raw === 'string' ? JSON.parse(raw) : raw;
  if (!preferences || Array.isArray(preferences) || typeof preferences !== 'object') {
    throw new TypeError('extension preferences must be an object');
  }
  return { ...defaults, ...preferences };
}
export async function openCommandPreferences() {
  assertWidgetInteractiveAllowed('openCommandPreferences');
  await hostCall('open_preferences', { scope: 'command' });
}

export async function openExtensionPreferences() {
  assertWidgetInteractiveAllowed('openExtensionPreferences');
  await hostCall('open_preferences', { scope: 'extension' });
}
// The deprecated object reads the same values as getPreferenceValues at access time.
export const preferences = new Proxy({}, {
  get(_target, key) { return getPreferenceValues()[key]; },
  has(_target, key) { return key in getPreferenceValues(); },
  ownKeys() { return Reflect.ownKeys(getPreferenceValues()); },
  getOwnPropertyDescriptor(_target, key) {
    const values = getPreferenceValues();
    return Object.hasOwn(values, key) ? { configurable: true, enumerable: true, value: values[key] } : undefined;
  },
});

export const environment = Object.freeze({
  get raycastVersion() { return current().raycastVersion; },
  get ownerOrAuthorName() { return current().manifest.owner || current().manifest.author || ''; },
  get commandName() { return current().command.name; },
  get commandMode() { return current().command.mode; },
  get extensionName() { return current().manifest.name; },
  get entryPointType() { return current().entryPointType ?? 'command'; },
  get entryPointName() { return current().command.name; },
  get entryPointMode() { return current().command.mode; },
  get assetsPath() { return join(current().root, 'assets'); },
  get supportPath() { return dirname(storagePath()); },
  get isDevelopment() { return current().isDevelopment; },
  get appearance() { return current().appearance; },
  get theme() { return current().appearance; },
  get textSize() { return current().textSize; },
  get launchType() { return current().launchType ?? 'userInitiated'; },
  get launchContext() { return current().launchContext; },
  canAccess(api) {
    return api === WindowManagement
      || (api === AI && process.env.XCAST_AI_AVAILABLE === '1')
      || (api === BrowserExtension && process.env.XCAST_BROWSER_AVAILABLE === '1');
  },
});

let viewCollector;
function children(props) { return React.createElement(React.Fragment, null, props.children); }
function titled(value) { return String(value && typeof value === 'object' ? value.value ?? '' : value ?? ''); }
export const Image = Object.freeze({ Mask: Object.freeze({ Circle: 'circle', RoundedRectangle: 'roundedRectangle' }) });
export const ImageMask = Image.Mask;
function imageLikeValue(value) {
  return value && typeof value === 'object' && Object.prototype.hasOwnProperty.call(value, 'value')
    ? value.value : value;
}
function iconSource(icon) {
  // Keep file icons distinguishable from image paths. The host must ask
  // NSWorkspace for the file's representative icon; it must never decode the
  // referenced file as if it were an image (PDFs and directories are common).
  icon = imageLikeValue(icon);
  if (typeof icon?.fileIcon === 'string') return `file-icon:${icon.fileIcon}`;
  const source = typeof icon === 'string' ? icon : icon?.source;
  return typeof source === 'object' ? appearanceVariant(source) : source;
}
function appearanceVariant(value) {
  if (!value || typeof value !== 'object') return value;
  const preferred = current().appearance === 'light' ? value.light : value.dark;
  return typeof preferred === 'string' ? preferred : value.dark ?? value.light;
}
function colorLike(value) {
  if (typeof value === 'string') return value;
  return value && typeof value === 'object' ? appearanceVariant(value) : undefined;
}
function iconMask(icon) {
  icon = imageLikeValue(icon);
  return Object.values(Image.Mask).includes(icon?.mask) ? icon.mask : undefined;
}
function iconTint(icon) {
  icon = imageLikeValue(icon);
  const tint = icon?.tintColor;
  if (typeof tint === 'string') return tint;
  if (tint && typeof tint === 'object') return appearanceVariant(tint);
  return undefined;
}
function iconFallback(icon) {
  icon = imageLikeValue(icon);
  if (!icon || typeof icon !== 'object') return undefined;
  const fallback = icon.fallback;
  if (typeof fallback?.fileIcon === 'string') return `file-icon:${fallback.fileIcon}`;
  const source = typeof fallback === 'object' ? appearanceVariant(fallback) : fallback;
  return typeof source === 'string' ? source : undefined;
}

function relativeDate(value) {
  const date = value instanceof Date ? value : new Date(value);
  const time = date.getTime();
  if (!Number.isFinite(time)) return undefined;
  const seconds = Math.abs(Date.now() - time) / 1000;
  if (seconds < 60) return 'now';
  if (seconds < 3600) return `${Math.round(seconds / 60)}m`;
  if (seconds < 86400) return `${Math.round(seconds / 3600)}h`;
  if (seconds < 604800) return `${Math.round(seconds / 86400)}d`;
  if (seconds < 2592000) return `${Math.round(seconds / 604800)}w`;
  if (seconds < 31536000) return `${Math.round(seconds / 2592000)}mo`;
  return `${Math.round(seconds / 31536000)}y`;
}

function metadataRows(element, rows = [], register) {
  element = jsonActionElement(element);
  React.Children.forEach(element, child => {
    if (!React.isValidElement(child)) return;
    const kind = child.type?.xcastMetadata
      ?? (child.type === 'xcast-metadata-marker' ? child.props.xcastMetadata : undefined);
    if (kind === 'separator') rows.push({ kind });
    else if (kind === 'label' || kind === 'link') {
      const text = child.props.text && typeof child.props.text === 'object'
        ? child.props.text.value : child.props.text;
      const row = { kind, title: String(child.props.title ?? ''),
        text: String(text ?? child.props.target ?? ''),
        ...(kind === 'label' && child.props.text && typeof child.props.text === 'object'
          && colorLike(child.props.text.color) ? { text_color: colorLike(child.props.text.color) } : {}),
        ...(kind === 'label' && iconSource(child.props.icon) ? { icon: iconSource(child.props.icon),
          ...(iconMask(child.props.icon) ? { icon_mask: iconMask(child.props.icon) } : {}),
          ...(iconFallback(child.props.icon) ? { icon_fallback: iconFallback(child.props.icon) } : {}),
          ...(iconTint(child.props.icon) ? { icon_tint: iconTint(child.props.icon) } : {}) } : {}),
        ...(kind === 'link' ? { target: String(child.props.target ?? '') } : {}) };
      rows.push(row);
    } else if (kind === 'tags') {
      const tags = [];
      const tagItems = [];
      React.Children.forEach(actionChildren(child), tag => {
        if (React.isValidElement(tag) && (tag.type?.xcastMetadata === 'tag'
          || (tag.type === 'xcast-metadata-marker' && tag.props.xcastMetadata === 'tag'))) {
          const text = String(tag.props.text ?? tag.props.value ?? '');
          tags.push(text);
          const item = { text };
          const source = iconSource(tag.props.icon);
          if (source) item.icon = source;
          if (iconMask(tag.props.icon)) item.icon_mask = iconMask(tag.props.icon);
          if (iconFallback(tag.props.icon)) item.icon_fallback = iconFallback(tag.props.icon);
          const tint = iconTint(tag.props.icon);
          if (tint) item.icon_tint = tint;
          const color = colorLike(tag.props.color);
          if (color) item.color = color;
          if (typeof tag.props.onAction === 'function' && register) item.action = register('Tag', tag.props.onAction).id;
          tagItems.push(item);
        }
      });
      const hasTagMetadata = tagItems.some(item => Object.keys(item).length > 1);
      rows.push({ kind, title: String(child.props.title ?? ''), tags,
        ...(hasTagMetadata ? { tag_items: tagItems } : {}) });
    } else metadataRows(actionChildren(child), rows, register);
  });
  return rows;
}

function detailValue(element, register) {
  element = jsonActionElement(element);
  if (!React.isValidElement(element)) return undefined;
  const detail = element.type?.xcastDetail === true
    || (element.type === 'xcast-detail-marker' && element.props.xcastDetail === true);
  if (!detail) return undefined;
  return { markdown: String(element.props.markdown ?? ''), metadata: metadataRows(actionChildren(element), [], register) };
}

function metadataComponents(target) {
  const Metadata = children;
  const marker = kind => {
    const component = props => React.createElement('xcast-metadata-marker', { ...props, xcastMetadata: kind }, props.children);
    component.xcastMetadata = kind;
    return component;
  };
  Metadata.Label = marker('label');
  Metadata.Link = marker('link');
  Metadata.Separator = marker('separator');
  Metadata.TagList = marker('tags');
  Metadata.TagList.Item = marker('tag');
  target.Metadata = Metadata;
}

function searchDropdown(element) {
  element = jsonActionElement(element);
  if (!React.isValidElement(element)) return undefined;
  const dropdown = element.type === List.Dropdown
    || (element.type === 'xcast-dropdown-marker' && element.props.xcastDropdown === true);
  if (!dropdown) return undefined;
  const options = [];
  const walk = children => React.Children.forEach(children, child => {
    if (!React.isValidElement(child)) return;
    const item = child.type === List.Dropdown.Item
      || (child.type === 'xcast-dropdown-option' && child.props.xcastDropdownItem === true);
    if (item) options.push(dropdownOption(child.props));
    else walk(actionChildren(child));
  });
  walk(actionChildren(element));
  const id = element.props.id == null ? undefined : String(element.props.id);
  const stored = id && element.props.storeValue === true ? storedValue(id, 'dropdown') : undefined;
  return { tooltip: String(element.props.tooltip ?? ''),
    ...(id ? { id } : {}),
    ...(element.props.placeholder !== undefined ? { placeholder: String(element.props.placeholder) } : {}),
    ...(element.props.throttle === true ? { throttle: true } : {}),
    value: String(element.props.value ?? stored ?? element.props.defaultValue ?? options[0]?.value ?? ''), options };
}
function dropdownOption(props = {}) {
  const option = { value: String(props.value ?? ''), title: String(props.title ?? props.value ?? '') };
  const icon = iconSource(props.icon);
  if (typeof icon === 'string') option.icon = icon;
  const fallback = iconFallback(props.icon);
  const iconTooltip = typeof props.icon?.tooltip === 'string' ? props.icon.tooltip : undefined;
  if (fallback) option.icon_fallback = fallback;
  const mask = iconMask(props.icon);
  if (mask) option.icon_mask = mask;
  const tint = iconTint(props.icon);
  if (tint) option.icon_tint = tint;
  if (Array.isArray(props.keywords)) {
    const keywords = props.keywords.filter(value => typeof value === 'string');
    if (keywords.length) option.keywords = keywords;
  }
  return option;
}
function findRenderedSlot(node, predicate) {
  let found;
  const walk = value => {
    if (found || !value) return;
    if (Array.isArray(value)) { value.forEach(walk); return; }
    if (predicate(value)) { found = value; return; }
    if (value.children) walk(value.children);
  };
  walk(node);
  return found;
}

export function List(props) {
  if (viewCollector) {
    if (typeof props.searchText === 'string') viewCollector.searchText = props.searchText;
    if (props.selectedItemId !== undefined) viewCollector.selectedItemId = String(props.selectedItemId);
    if (props.isLoading) viewCollector.isLoading = true;
    return children(props);
  }
  return React.createElement('xcast-list', {
    isLoading: !!props.isLoading,
    isShowingDetail: !!props.isShowingDetail,
    filtering: props.filtering ?? props.enableFiltering ?? !props.onSearchTextChange,
    onSearchTextChange: props.onSearchTextChange,
    throttle: props.throttle === true,
    onSelectionChange: props.onSelectionChange,
    searchText: props.searchText,
    selectedItemId: props.selectedItemId,
    searchBarPlaceholder: props.searchBarPlaceholder,
    searchBarAccessory: props.searchBarAccessory,
    actions: props.actions,
    pagination: props.pagination,
  }, props.searchBarAccessory,
  React.createElement('xcast-action-root', null, props.actions), props.children);
}
export function MenuBarExtra(props) {
  return React.createElement('xcast-menu-bar', { title: props.title, tooltip: props.tooltip,
    icon: props.icon, isLoading: !!props.isLoading }, props.children);
}
MenuBarExtra.Item = props => React.createElement('xcast-menu-item', {
  ...props,
  // react-test-renderer intentionally omits React elements stored in props.
  // Keep the alternate in the rendered tree as an inert marker so the live
  // snapshot can retain its presentation and callback props.
  alternate: undefined,
}, props.alternate ? React.createElement('xcast-menu-alternate', props.alternate.props) : null);
MenuBarExtra.Section = props => React.createElement('xcast-menu-section', props);
MenuBarExtra.Submenu = props => React.createElement('xcast-menu-submenu', props);
MenuBarExtra.Separator = () => React.createElement('xcast-menu-separator');
List.Dropdown = props => React.createElement('xcast-dropdown-marker', { ...props, xcastDropdown: true }, props.children);
List.Dropdown.Item = props => React.createElement('xcast-dropdown-option', { ...props, xcastDropdownItem: true });
List.Dropdown.Section = children;
function collectActions(node, actions = []) {
  React.Children.forEach(node, child => {
    if (!React.isValidElement(child)) return;
    const type = child.type?.xcastAction;
    if (type === 'open' && typeof child.props.url === 'string') {
      actions.push({ type, title: String(child.props.title ?? 'Open in Browser'), target: child.props.url });
    } else if (type === 'copy' && (typeof child.props.content === 'string' || typeof child.props.content === 'number' || typeof child.props.content?.text === 'string')) {
      actions.push({ type, title: String(child.props.title ?? 'Copy to Clipboard'), content: String(child.props.content?.text ?? child.props.content) });
    } else {
      collectActions(child.props.children, actions);
    }
  });
  return actions;
}
function accessoryData(accessory) {
  if (typeof accessory === 'string' || typeof accessory === 'number') return { text: String(accessory) };
  if (!accessory || typeof accessory !== 'object') return null;
  const data = {};
  const icon = iconSource(accessory.icon);
  if (typeof icon === 'string') data.icon = icon;
  const mask = iconMask(accessory.icon);
  if (mask) data.icon_mask = mask;
  const tint = iconTint(accessory.icon);
  if (tint) data.icon_tint = tint;
  if (accessory.text != null) {
    const text = typeof accessory.text === 'object' ? accessory.text.value : accessory.text;
    if (text != null) data.text = String(text);
    if (typeof accessory.text === 'object') {
      const color = colorLike(accessory.text.color);
      if (color) data.color = color;
    }
  }
  if (accessory.tag != null) {
    const tag = typeof accessory.tag === 'object' ? accessory.tag : { value: accessory.tag };
    if (tag.value != null) {
      const color = colorLike(tag.color);
      const tagValue = tag.value instanceof Date ? relativeDate(tag.value) : String(tag.value);
      if (tagValue !== undefined) data.tag = { value: tagValue, ...(color ? { color } : {}) };
    }
  }
  if (accessory.date != null) {
    const dateValue = accessory.date && typeof accessory.date === 'object' && !(accessory.date instanceof Date)
      && Object.prototype.hasOwnProperty.call(accessory.date, 'value') ? accessory.date.value : accessory.date;
    const formatted = relativeDate(dateValue);
    if (formatted !== undefined) data.date = formatted;
    const dateColor = accessory.date && typeof accessory.date === 'object' && !(accessory.date instanceof Date)
      ? colorLike(accessory.date.color) : undefined;
    if (dateColor) data.color = dateColor;
  }
  if (accessory.tooltip != null) data.tooltip = String(accessory.tooltip);
  const accessoryColor = colorLike(accessory.color);
  if (accessoryColor) data.color = accessoryColor;
  return Object.keys(data).length ? data : null;
}
List.Item = function Item(props) {
  const keywords = Array.isArray(props.keywords) ? props.keywords.filter(value => typeof value === 'string') : [];
  const accessories = Array.isArray(props.accessories) ? props.accessories.flatMap(accessory => {
    if (typeof accessory === 'string' || typeof accessory === 'number') return [String(accessory)];
    const value = accessory?.text ?? accessory?.tag ?? accessory?.date;
    const text = value && typeof value === 'object' && !(value instanceof Date) ? value.value : value;
    return text == null ? [] : [text instanceof Date ? (relativeDate(text) ?? '') : String(text)];
  }) : [];
  if (props.accessoryTitle != null) accessories.push(String(props.accessoryTitle));
  const accessoryDataList = Array.isArray(props.accessories)
    ? props.accessories.map(accessoryData).filter(Boolean) : [];
  if (props.accessoryTitle != null) accessoryDataList.push({ text: String(props.accessoryTitle) });
  const title = titled(props.title);
  const subtitle = titled(props.subtitle);
  const icon = iconSource(props.icon);
  const mask = iconMask(props.icon);
  const tint = iconTint(props.icon);
  const fallback = iconFallback(props.icon);
  const iconTooltip = typeof props.icon?.tooltip === 'string' ? props.icon.tooltip : undefined;
  const accessoryIcon = props.gridAccessory ?? iconSource(props.accessoryIcon);
  const accessoryTint = props.gridAccessoryTint ?? iconTint(props.accessoryIcon);
  const accessoryIconTooltip = typeof props.accessoryIcon?.tooltip === 'string' ? props.accessoryIcon.tooltip : undefined;
  const titleTooltip = typeof props.title?.tooltip === 'string' ? props.title.tooltip : undefined;
  const subtitleTooltip = typeof props.subtitle?.tooltip === 'string' ? props.subtitle.tooltip : undefined;
  if (viewCollector) {
    const item = { title, subtitle };
    if (props.id !== undefined) item.id = String(props.id);
    if (typeof icon === 'string') item.icon = icon;
    if (mask) item.icon_mask = mask;
    if (tint) item.icon_tint = tint;
    if (fallback) item.icon_fallback = fallback;
    if (iconTooltip !== undefined) item.icon_tooltip = iconTooltip;
    if (props.gridContent) item.content = props.gridContent;
    if (props.gridContentFallback) item.content_fallback = props.gridContentFallback;
    if (props.gridContentMask) item.content_mask = props.gridContentMask;
    if (props.gridContentTint) item.content_tint = props.gridContentTint;
    if (props.gridContentTooltip !== undefined) item.content_tooltip = props.gridContentTooltip;
    const contentColor = colorLike(props.gridColor);
    if (contentColor) item.content_color = contentColor;
    if (typeof accessoryIcon === 'string') item.accessory_icon = accessoryIcon;
    if (accessoryTint) item.accessory_icon_tint = accessoryTint;
    if (accessoryIconTooltip !== undefined) item.accessory_icon_tooltip = accessoryIconTooltip;
    if (titleTooltip !== undefined) item.titleTooltip = titleTooltip;
    if (subtitleTooltip !== undefined) item.subtitleTooltip = subtitleTooltip;
    if (keywords.length) item.keywords = keywords;
    if (accessories.length) item.accessories = accessories;
    if (accessoryDataList.length) item.accessory_data = accessoryDataList;
    const detail = detailValue(props.detail);
    if (detail) item.detail = detail;
    if (props.quickLook?.path != null) {
      const quickLookPath = pathLike(props.quickLook.path);
      if (typeof quickLookPath !== 'string' || quickLookPath.length > 0) {
        item.quick_look = { path: quickLookPath, ...(props.quickLook.name ? { name: String(props.quickLook.name) } : {}) };
      }
    }
    const actions = collectActions(props.actions);
    if (actions.length) item.actions = actions;
    viewCollector.items.push(item);
  }
  return React.createElement('xcast-item', { id: props.id === undefined ? undefined : String(props.id), title, subtitle,
    icon: typeof icon === 'string' ? icon : undefined,
    icon_mask: mask,
    icon_tint: tint,
    icon_fallback: fallback,
    icon_tooltip: iconTooltip,
    keywords, accessories, accessory_data: accessoryDataList, actions: props.actions, detail: detailValue(props.detail),
    content: props.gridContent, content_fallback: props.gridContentFallback,
    content_mask: props.gridContentMask, content_tint: props.gridContentTint, content_color: colorLike(props.gridColor),
    content_tooltip: props.gridContentTooltip,
    accessory_icon: accessoryIcon, accessory_icon_tint: accessoryTint,
    accessory_icon_tooltip: accessoryIconTooltip,
    titleTooltip, subtitleTooltip,
    quickLook: props.quickLook }, props.detail, props.actions);
};
List.Item.Detail = Object.assign(props => React.createElement('xcast-detail-marker', {
  ...props, xcastDetail: true,
}, props.metadata, props.children), { xcastDetail: true });
metadataComponents(List.Item.Detail);
List.Section = props => viewCollector ? children(props) : React.createElement('xcast-section', {
  title: String(props.title ?? ''), subtitle: String(props.subtitle ?? ''),
  columns: props.columns, aspectRatio: props.aspectRatio, fit: props.fit, inset: props.inset,
}, props.children);
export const ListItem = List.Item;
export const ListSection = List.Section;
List.EmptyView = function EmptyView(props) {
  if (viewCollector && viewCollector.items.length === 0) viewCollector.empty = String(props.title ?? 'No Results');
  return React.createElement('xcast-empty', {
    title: String(props.title ?? 'No Results'),
    icon: iconSource(props.icon), icon_tint: iconTint(props.icon),
    icon_mask: iconMask(props.icon), icon_fallback: iconFallback(props.icon),
    description: String(props.description ?? ''), actions: props.actions,
  }, React.createElement('xcast-action-root', null, props.actions));
};

export function Detail(props) {
  const metadata = metadataRows(props.metadata);
  if (viewCollector) {
    viewCollector.kind = 'detail'; viewCollector.markdown = String(props.markdown ?? '');
    if (props.isLoading) viewCollector.isLoading = true;
    if (metadata.length) viewCollector.metadata = metadata;
  }
  return React.createElement('xcast-detail', { markdown: String(props.markdown ?? ''), metadata, actions: props.actions,
    isLoading: !!props.isLoading }, props.metadata, props.actions);
}
metadataComponents(Detail);

export function Grid(props) {
  const itemSizeColumns = { small: 8, medium: 5, large: 3 };
  const columns = Number.isInteger(props.columns)
    ? Math.max(1, Math.min(8, props.columns))
    : itemSizeColumns[props.itemSize] ?? 5;
  if (viewCollector) {
    viewCollector.kind = 'grid';
    if (props.columns !== undefined || props.itemSize !== undefined) viewCollector.columns = columns;
    if (props.itemSize !== undefined) viewCollector.itemSize = props.itemSize;
    if (typeof props.searchText === 'string') viewCollector.searchText = props.searchText;
    if (props.selectedItemId !== undefined) viewCollector.selectedItemId = String(props.selectedItemId);
    if (props.isLoading) viewCollector.isLoading = true;
  }
  return viewCollector ? children(props) : React.createElement('xcast-grid', {
    columns,
    itemSize: props.itemSize,
    aspectRatio: props.aspectRatio, fit: props.fit, inset: props.inset,
    filtering: props.filtering ?? props.enableFiltering ?? !props.onSearchTextChange,
    onSearchTextChange: props.onSearchTextChange,
    throttle: props.throttle === true,
    onSelectionChange: props.onSelectionChange,
    searchText: props.searchText,
    selectedItemId: props.selectedItemId,
    searchBarPlaceholder: props.searchBarPlaceholder,
    searchBarAccessory: props.searchBarAccessory,
    actions: props.actions,
    pagination: props.pagination,
    isLoading: !!props.isLoading,
  }, props.searchBarAccessory,
  React.createElement('xcast-action-root', null, props.actions), props.children);
}
Grid.Item = function Item(props) {
  const contentWrapper = props.content && typeof props.content === 'object' && 'value' in props.content
    ? props.content : undefined;
  const content = imageLikeValue(props.content);
  const color = props.content && typeof props.content === 'object' && 'value' in props.content
    && props.content.color !== undefined
    ? props.content.color
    : content && typeof content === 'object' ? content.color : undefined;
  const source = color === undefined ? iconSource(content) : undefined;
  const fallback = iconFallback(content);
  const mask = iconMask(content);
  const tint = iconTint(content);
  return React.createElement(List.Item, {
    ...props,
    gridContent: typeof source === 'string' ? source : undefined,
    gridContentFallback: fallback,
    gridContentMask: mask,
    gridContentTint: tint,
    gridColor: colorLike(color),
    gridContentTooltip: typeof contentWrapper?.tooltip === 'string' ? contentWrapper.tooltip : undefined,
    gridAccessory: iconSource(props.accessory?.icon),
    gridAccessoryTint: iconTint(props.accessory?.icon),
    accessoryIcon: props.accessory?.icon,
  });
};
Grid.Dropdown = List.Dropdown;
Grid.Section = List.Section;
Grid.EmptyView = List.EmptyView;
Grid.Inset = Object.freeze({ Zero: 'zero', Small: 'sm', Medium: 'md', Large: 'lg' });
Grid.ItemSize = Object.freeze({ Small: 'small', Medium: 'medium', Large: 'large' });
Grid.Fit = Object.freeze({ Contain: 'contain', Fill: 'fill' });

export function Form(props) {
  if (viewCollector && props.isLoading) viewCollector.isLoading = true;
  return React.createElement('xcast-form', { actions: props.actions,
    searchBarAccessory: props.searchBarAccessory, isLoading: !!props.isLoading,
    enableDrafts: props.enableDrafts === true }, props.actions, props.children);
}
Form.LinkAccessory = () => null;
function formField(kind) {
  return React.forwardRef(function Field(props, ref) {
    if (typeof props.id !== 'string' || !props.id) throw new TypeError('Form field id is required');
    React.useImperativeHandle(ref, () => ({
      focus() { void currentSession?.focus(props.id, true); },
      reset() { void currentSession?.resetField(props.id); },
    }), [props.id]);
    return React.createElement('xcast-field', {
      id: props.id, kind, title: String(props.title ?? props.id),
      label: props.label, storeValue: props.storeValue === true,
      value: props.value, defaultValue: props.defaultValue,
      type: props.type, min: props.min, max: props.max,
      placeholder: props.placeholder, onChange: props.onChange,
      throttle: props.throttle === true,
      enableMarkdown: props.enableMarkdown === true,
      error: props.error, info: props.info, autoFocus: props.autoFocus,
      onFocus: props.onFocus, onBlur: props.onBlur,
      canChooseFiles: props.canChooseFiles, canChooseDirectories: props.canChooseDirectories,
      allowMultipleSelection: props.allowMultipleSelection, showHiddenFiles: props.showHiddenFiles,
    }, props.children);
  });
}
function parseDate(value, type = 'date_time') {
  const pattern = type === 'date' ? /^(\d{4})-(\d{2})-(\d{2})$/
    : /^(\d{4})-(\d{2})-(\d{2})[T ](\d{2}):(\d{2})(?::(\d{2}))?$/;
  const match = typeof value === 'string' && value.match(pattern);
  if (!match) return null;
  const [, yearText, monthText, dayText, hourText = '0', minuteText = '0', secondText = '0'] = match;
  const [year, month, day, hour, minute, second] =
    [yearText, monthText, dayText, hourText, minuteText, secondText].map(Number);
  const date = new Date(0);
  date.setFullYear(year, month - 1, day);
  date.setHours(hour, minute, second, 0);
  return date.getFullYear() === year && date.getMonth() === month - 1 && date.getDate() === day
    && date.getHours() === hour && date.getMinutes() === minute && date.getSeconds() === second
    ? date : null;
}
function formatDate(value, type = 'date_time') {
  if (value == null) return '';
  if (!(value instanceof Date) || Number.isNaN(value.getTime())) {
    throw new TypeError('Form.DatePicker value must be a valid Date');
  }
  const year = String(value.getFullYear()).padStart(4, '0');
  const month = String(value.getMonth() + 1).padStart(2, '0');
  const day = String(value.getDate()).padStart(2, '0');
  if (type === 'date') return `${year}-${month}-${day}`;
  const hour = String(value.getHours()).padStart(2, '0');
  const minute = String(value.getMinutes()).padStart(2, '0');
  const second = String(value.getSeconds()).padStart(2, '0');
  return `${year}-${month}-${day} ${hour}:${minute}:${second}`;
}
Form.TextField = formField('text');
Form.TextArea = formField('textarea');
Form.PasswordField = formField('password');
const dateField = formField('date');
Form.DatePicker = Object.assign(React.forwardRef((props, ref) => {
  const type = props.type ?? 'date_time';
  if (type !== 'date' && type !== 'date_time') throw new TypeError('invalid Form.DatePicker type');
  for (const bound of ['min', 'max']) {
    if (props[bound] !== undefined && (!(props[bound] instanceof Date) || Number.isNaN(props[bound].getTime()))) {
      throw new TypeError(`Form.DatePicker ${bound} must be a valid Date`);
    }
  }
  return React.createElement(dateField, { ...props, type, ref });
}), {
  Type: Object.freeze({ Date: 'date', DateTime: 'date_time' }),
  isFullDay: date => date instanceof Date && !Number.isNaN(date.getTime())
    && date.getHours() === 0 && date.getMinutes() === 0 && date.getSeconds() === 0
    && date.getMilliseconds() === 0,
});
Form.Checkbox = formField('checkbox');
Form.Dropdown = formField('dropdown');
Form.Dropdown.Item = props => React.createElement('xcast-option', {
  ...props, value: String(props.value ?? ''), title: String(props.title ?? props.value ?? ''),
});
Form.Dropdown.Section = children;
Form.TagPicker = formField('tagpicker');
Form.TagPicker.Item = Form.Dropdown.Item;
// Keep the deprecated nested entry points from the public Raycast API.
Form.DropdownItem = Form.Dropdown.Item;
Form.DropdownSection = Form.Dropdown.Section;
Form.TagPickerItem = Form.TagPicker.Item;
Form.FilePicker = React.forwardRef((props, ref) => {
  if (props.canChooseFiles === false && props.canChooseDirectories !== true) {
    throw new TypeError('Form.FilePicker must allow files or directories');
  }
  return React.createElement(filePickerField, { ...props, ref });
});
const filePickerField = formField('filepicker');
Form.Description = props => React.createElement('xcast-display', {
  kind: 'description', title: String(props.title ?? ''), text: String(props.text ?? ''),
});
Form.Separator = () => React.createElement('xcast-display', { kind: 'separator' });
export const FormCheckbox = Form.Checkbox;
export const FormDatePicker = Form.DatePicker;
export const FormDropdown = Form.Dropdown;
export const FormDropdownItem = Form.Dropdown.Item;
export const FormDropdownSection = Form.Dropdown.Section;
export const FormSeparator = Form.Separator;
export const FormTagPicker = Form.TagPicker;
export const FormTagPickerItem = Form.TagPicker.Item;
export const FormTextArea = Form.TextArea;
export const FormTextField = Form.TextField;

export function ActionPanel(props) {
  return React.createElement('xcast-action-panel', { title: props.title }, props.children);
}
ActionPanel.Section = props => React.createElement('xcast-action-section', props, props.children);
function actionMarker(kind) {
  const marker = props => React.createElement('xcast-action-marker', { ...props, xcastAction: kind });
  marker.xcastAction = kind;
  return marker;
}
ActionPanel.Submenu = actionMarker('submenu');
export const ActionPanelSubmenu = ActionPanel.Submenu;
export function Action(props) { return React.createElement('xcast-action-marker', { ...props, xcastAction: 'action' }); }
Action.xcastAction = 'action';
ActionPanel.Item = Action;
Action.Style = Object.freeze({ Regular: 'regular', Destructive: 'destructive' });
export const ActionPanelItem = Action;
export const ActionPanelSection = ActionPanel.Section;
Action.OpenInBrowser = actionMarker('open');
Action.CopyToClipboard = actionMarker('copy');
export const CopyToClipboardAction = Action.CopyToClipboard;
Action.Open = actionMarker('open-target');
Action.OpenWith = actionMarker('open-with');
export const OpenWithAction = Action.OpenWith;
Action.ShowInFinder = actionMarker('show-in-finder');
Action.ToggleQuickLook = actionMarker('quick-look');
Action.Paste = actionMarker('paste');
Action.Trash = actionMarker('trash');
export const TrashAction = Action.Trash;
Action.PickDate = actionMarker('pick-date');
Action.CreateQuicklink = actionMarker('create-quicklink');
Action.CreateSnippet = actionMarker('create-snippet');
Action.InstallMCPServer = actionMarker('install-mcp-server');
Action.Push = Action;
Action.SubmitForm = Action;
export const OpenAction = Action.Open;
export const OpenInBrowserAction = Action.OpenInBrowser;
export const PasteAction = Action.Paste;
export const ShowInFinderAction = Action.ShowInFinder;

const commonShortcut = (macOS, Windows) => Object.freeze({
  macOS: Object.freeze({ modifiers: Object.freeze(macOS.modifiers), key: macOS.key }),
  Windows: Object.freeze({ modifiers: Object.freeze(Windows.modifiers), key: Windows.key }),
});
export const Keyboard = Object.freeze({ Shortcut: Object.freeze({ Common: Object.freeze({
  Copy: commonShortcut({ modifiers: ['cmd', 'shift'], key: 'c' }, { modifiers: ['ctrl', 'shift'], key: 'c' }),
  CopyDeeplink: commonShortcut({ modifiers: ['cmd', 'shift'], key: 'c' }, { modifiers: ['ctrl', 'shift'], key: 'c' }),
  CopyName: commonShortcut({ modifiers: ['cmd', 'opt'], key: 'c' }, { modifiers: ['ctrl', 'alt'], key: 'c' }),
  CopyPath: commonShortcut({ modifiers: ['cmd', 'ctrl'], key: 'c' }, { modifiers: ['alt', 'shift'], key: 'c' }),
  Save: commonShortcut({ modifiers: ['cmd'], key: 's' }, { modifiers: ['ctrl'], key: 's' }),
  Duplicate: commonShortcut({ modifiers: ['cmd'], key: 'd' }, { modifiers: ['ctrl', 'shift'], key: 's' }),
  Edit: commonShortcut({ modifiers: ['cmd'], key: 'e' }, { modifiers: ['ctrl'], key: 'e' }),
  MoveDown: commonShortcut({ modifiers: ['cmd', 'opt'], key: 'arrowDown' }, { modifiers: ['ctrl', 'alt'], key: 'arrowDown' }),
  MoveUp: commonShortcut({ modifiers: ['cmd', 'opt'], key: 'arrowUp' }, { modifiers: ['ctrl', 'alt'], key: 'arrowUp' }),
  New: commonShortcut({ modifiers: ['cmd'], key: 'n' }, { modifiers: ['ctrl'], key: 'n' }),
  Open: commonShortcut({ modifiers: ['cmd'], key: 'o' }, { modifiers: ['ctrl'], key: 'o' }),
  OpenWith: commonShortcut({ modifiers: ['cmd', 'shift'], key: 'o' }, { modifiers: ['ctrl', 'shift'], key: 'o' }),
  Pin: commonShortcut({ modifiers: ['cmd'], key: '.' }, { modifiers: ['ctrl'], key: '.' }),
  Refresh: commonShortcut({ modifiers: ['cmd'], key: 'r' }, { modifiers: ['ctrl'], key: 'r' }),
  Remove: commonShortcut({ modifiers: ['ctrl'], key: 'x' }, { modifiers: ['ctrl'], key: 'd' }),
  RemoveAll: commonShortcut({ modifiers: ['ctrl', 'shift'], key: 'x' }, { modifiers: ['ctrl', 'alt'], key: 'd' }),
  ToggleQuickLook: commonShortcut({ modifiers: ['cmd'], key: 'y' }, { modifiers: ['ctrl'], key: 'y' }),
}) }) });

const NavigationContext = React.createContext(null);
const ActionPanelContext = React.createContext(null);
export function useNavigation() {
  const navigation = React.useContext(NavigationContext);
  if (!navigation) throw new Error('navigation is available only in a view');
  return navigation;
}
export const useId = React.useId;
export const randomId = () => randomUUID();
export const specialKeys = Object.freeze(Object.fromEntries([
  'return', 'delete', 'deleteForward', 'tab', 'arrowUp', 'arrowDown',
  'arrowLeft', 'arrowRight', 'pageUp', 'pageDown', 'home', 'end',
  'space', 'escape', 'enter', 'backspace',
].map(key => [key, key])));
export const useUnstableAI = () => undefined;
export function useActionPanel() {
  const panel = React.useContext(ActionPanelContext);
  if (!panel) throw new Error('action panel is available only in a view');
  return panel;
}

function jsonActionElement(value) {
  if (Array.isArray(value)) return value.map(jsonActionElement);
  if (!value || typeof value !== 'object' || typeof value.type !== 'string') return value;
  const children = Array.isArray(value.children) ? value.children.map(jsonActionElement) : [];
  return React.createElement(value.type, value.props ?? {}, ...children);
}
function actionChildren(element) {
  return jsonActionElement(element?.props?.children ?? element?.children);
}
function actionPanelTitle(node) {
  let title;
  const visit = child => {
    if (title !== undefined || child == null) return;
    if (Array.isArray(child)) { child.forEach(visit); return; }
    if (typeof child === 'object' && typeof child.type === 'string' && !React.isValidElement(child)) {
      if (child.type === 'xcast-action-panel') {
        if (child.props?.title !== undefined) title = String(child.props.title);
      } else visit(child.children);
      return;
    }
    if (!React.isValidElement(child)) return;
    if (child.type === 'xcast-action-panel') {
      if (child.props.title !== undefined) title = String(child.props.title);
      return;
    }
    visit(actionChildren(child));
  };
  visit(node);
  return title;
}

// Action panels are passed as props, so React does not normally render them.
// Render custom action components once to let hooks/context produce the same
// marker elements as the built-in Action components before walking the panel.
function materializeActionNode(node, context) {
  if (!React.isValidElement(node) || typeof node.type !== 'function'
    || node.type === ActionPanel || node.type?.xcastAction) return node;
  let output;
  act(() => {
    const renderer = create(React.createElement('xcast-action-root', null,
      React.createElement(NavigationContext.Provider, { value: context.navigation },
        React.createElement(ActionPanelContext.Provider, { value: context.panel },
          React.cloneElement(node)))));
    const markers = renderer.root.findAllByType('xcast-action-marker');
    output = markers.map(marker => {
      const { children: _children, ...props } = marker.props;
      return React.createElement('xcast-action-marker', props);
    });
    renderer.unmount();
  });
  return output;
}

function visitActions(node, register, actions = [], onSubmenu, context = {}, section) {
  node = materializeActionNode(node, context);
  React.Children.forEach(node, child => {
    child = materializeActionNode(child, context);
    if (!React.isValidElement(child)) return;
    const kind = child.type?.xcastAction ?? (child.type === 'xcast-action-marker' ? child.props.xcastAction : undefined);
    const props = child.props;
    if (child.type === 'xcast-action-section') {
      const nextSection = { title: String(props.title ?? ''), subtitle: String(props.subtitle ?? '') };
      visitActions(actionChildren(child), register, actions, onSubmenu, context, nextSection);
      return;
    }
    const registerAction = (title, run) => {
      const action = register(title, run, iconSource(props.icon), props.shortcut,
        iconMask(props.icon), iconFallback(props.icon), iconTint(props.icon), props.style, props.autoFocus);
      if (section) {
        action.section_title = section.title;
        action.section_subtitle = section.subtitle;
      }
      return action;
    };
    if (kind === 'open' && typeof props.url === 'string') {
      actions.push(registerAction(String(props.title ?? 'Open in Browser'), async () => { await open(props.url); await props.onOpen?.(props.url); }));
    } else if (kind === 'copy' && props.content != null) {
      actions.push(registerAction(String(props.title ?? 'Copy to Clipboard'), async () => { await Clipboard.copy(props.content, { concealed: props.concealed, transient: props.transient }); await props.onCopy?.(props.content); }));
    } else if (kind === 'paste' && props.content != null) {
      actions.push(registerAction(String(props.title ?? 'Paste in Active App'), async () => { await Clipboard.paste(props.content); await props.onPaste?.(props.content); }));
    } else if (kind === 'open-target' && (typeof props.target === 'string' || Buffer.isBuffer(props.target) || props.target instanceof URL)) {
      actions.push(registerAction(String(props.title ?? 'Open'), async () => { await open(props.target, props.application); await props.onOpen?.(props.target); }));
    } else if (kind === 'open-with' && props.path != null) {
      const action = registerAction(String(props.title ?? 'Open With'), async () => {
        const applications = await getApplications(props.path);
        currentSession.openWithApps.set(pathKey(props.path), applications);
        onSubmenu?.(String(props.title ?? 'Open With'));
      });
      action.submenu = true;
      actions.push(action);
    } else if (kind === 'show-in-finder' && props.path != null) {
      actions.push(registerAction(String(props.title ?? 'Show in Finder'), async () => { await showInFinder(props.path); await props.onShow?.(props.path); }));
    } else if (kind === 'quick-look' && context.quickLookPath) {
      actions.push(registerAction(String(props.title ?? 'Quick Look'), async () => {
        await hostCall('quick_look', { path: context.quickLookPath });
      }));
    } else if (kind === 'trash' && props.paths != null) {
      actions.push(registerAction(String(props.title ?? 'Move to Trash'), async () => { await trash(props.paths); await props.onTrash?.(props.paths); }));
    } else if (kind === 'pick-date' && typeof props.onChange === 'function') {
      // The native host opens the picker directly. The selected value is
      // delivered back as the action event, so PickDate does not introduce a
      // nested Form or require a second SubmitForm action.
      const action = registerAction(String(props.title ?? 'Pick Date'), async event => {
        if (event?.type !== 'pick-date') return;
        await props.onChange(event.date == null ? null : parseDate(event.date, props.type));
      });
      action.native_date_picker = {
        type: props.type ?? Form.DatePicker.Type.DateTime,
        ...(props.min ? { min: formatDate(props.min, props.type) } : {}),
        ...(props.max ? { max: formatDate(props.max, props.type) } : {}),
      };
      actions.push(action);
    } else if (kind === 'create-quicklink' && typeof props.quicklink?.link === 'string') {
      actions.push(registerAction(String(props.title ?? 'Create Quicklink'), () => {
        const application = applicationLike(props.quicklink.application);
        current().send({ type: 'create_entry', kind: 'quicklink',
          name: String(props.quicklink.name ?? ''), value: props.quicklink.link,
          ...(props.quicklink.icon !== undefined ? { icon: props.quicklink.icon } : {}),
          ...(application !== undefined ? { application } : {}) });
      }));
    } else if (kind === 'create-snippet' && typeof props.snippet?.text === 'string') {
      actions.push(registerAction(String(props.title ?? 'Create Snippet'), () => {
        current().send({ type: 'create_entry', kind: 'snippet',
          name: String(props.snippet.name ?? ''), value: props.snippet.text,
          ...(props.snippet.keyword !== undefined ? { keyword: props.snippet.keyword } : {}) });
      }));
    } else if (kind === 'install-mcp-server' && props.server && typeof props.server === 'object') {
      actions.push(registerAction(String(props.title ?? 'Install MCP Server'), async () => {
        const result = await hostCall('install_mcp_server', { server: props.server });
        if (!result?.cancelled) await showToast({ style: Toast.Style.Success, title: 'MCP server installed' });
      }));
    } else if ((child.type === Action || kind === 'action') && typeof props.onAction === 'function') {
      actions.push(registerAction(String(props.title ?? 'Action'), props.onAction));
    } else if (kind === 'push' && React.isValidElement(props.target)) {
      if (context.widget !== true) {
        actions.push(registerAction(String(props.title ?? 'Open'), async () => { currentSession.navigation.push(props.target, props.onPop); await props.onPush?.(); }));
      }
    } else if (kind === 'submit-form' && typeof props.onSubmit === 'function') {
      if (context.widget !== true) {
        actions.push(registerAction(String(props.title ?? 'Submit'), async () => {
          const values = currentSession.getFormValues();
          await currentSession.persistStoredFormValues();
          const result = await props.onSubmit(values);
          // An explicit false means the submission failed; retain drafts for retry.
          if (result !== false) await currentSession.clearDraftValues();
          return result;
        }));
      }
    } else if (kind === 'submenu') {
      const action = registerAction(String(props.title ?? 'More'), async () => {
        onSubmenu?.(String(props.title ?? ''));
        await props.onOpen?.();
      });
      action.submenu = true;
      actions.push(action);
    } else {
      visitActions(actionChildren(child), register, actions, onSubmenu, context, section);
    }
  });
  return actions;
}

function findSubmenu(node, title) {
  let found;
  React.Children.forEach(node, child => {
    if (found || !React.isValidElement(child)) return;
    const kind = child.type?.xcastAction ?? (child.type === 'xcast-action-marker' ? child.props.xcastAction : undefined);
    if (kind === 'submenu' && String(child.props.title ?? '') === title) found = child;
    else if (kind === 'open-with' && String(child.props.title ?? 'Open With') === title) {
      const path = child.props.path;
      const applications = currentSession.openWithApps.get(pathKey(path)) ?? [];
      found = { props: { children: applications.map(application => React.createElement(Action.Open, {
        key: application.path, title: application.name, target: path, application,
        onOpen: child.props.onOpen,
      })) } };
    }
    else if (kind !== 'submenu') found = findSubmenu(actionChildren(child), title);
  });
  return found;
}

Action.Push = actionMarker('push');
Action.SubmitForm = actionMarker('submit-form');
export const PushAction = Action.Push;
export const SubmitFormAction = Action.SubmitForm;
Action.PickDate.Type = Form.DatePicker.Type;
Action.PickDate.isFullDay = Form.DatePicker.isFullDay;
let currentSession;
const storedControlValues = new Map();
function commandIdentity() {
  try {
    const value = current();
    return String(value.commandName ?? value.command?.name ?? value.entryPoint ?? 'default');
  } catch { return 'default'; }
}
function storedValueKey(id, kind) {
  return `${commandIdentity()}:${kind}:${id}`;
}
function storedValue(id, kind) { return storedControlValues.get(storedValueKey(id, kind)); }
function saveStoredValue(id, kind, value) {
  storedControlValues.set(storedValueKey(id, kind), Array.isArray(value) ? [...value] : value);
}
function storedStoragePrefix() { return `@xcast/form/${commandIdentity()}/`; }
async function hydrateStoredValues() {
  try {
    const values = await LocalStorage.allItems();
    const prefix = storedStoragePrefix();
    for (const [key, encoded] of Object.entries(values)) {
      if (!key.startsWith(prefix) || typeof encoded !== 'string') continue;
      const match = key.slice(prefix.length).match(/^([^/]+)\/(.+)$/);
      if (!match) continue;
      try { saveStoredValue(match[2], match[1], JSON.parse(encoded)); } catch { /* ignore corrupt entries */ }
    }
  } catch { /* forms remain usable if storage is unavailable */ }
}
async function persistStoredValue(id, kind, value) {
  if (kind === 'filepicker' && Array.isArray(value)) value = value.map(item => Buffer.isBuffer(item) ? pathLike(item) : item);
  saveStoredValue(id, kind, value);
  try { await LocalStorage.setItem(`${storedStoragePrefix()}${kind}/${id}`, JSON.stringify(value)); }
  catch { /* persistence is best-effort and must not block submission */ }
}
async function removeStoredValue(id, kind) {
  storedControlValues.delete(storedValueKey(id, kind));
  try { await LocalStorage.removeItem(`${storedStoragePrefix()}${kind}/${id}`); }
  catch { /* persistence is best-effort */ }
}

const WIDGET_MAX_ITEMS = 12;
const WIDGET_MAX_POINTS = 120;

function widgetDevWarn(message) {
  if (runtime?.isDevelopment) console.error(`[XCast Widget] ${message}`);
}

function widgetTimestamp(value) {
  const ms = value instanceof Date ? value.getTime() : typeof value === 'number' ? value : NaN;
  return Number.isFinite(ms) ? ms : undefined;
}

function widgetText(value) {
  if (typeof value === 'string') return value;
  if (value && typeof value === 'object' && typeof value.value === 'string') {
    const color = colorLike(value.color);
    return color ? { value: value.value, color } : { value: value.value };
  }
  return undefined;
}

function widgetIconFields(icon) {
  const fields = {};
  const source = iconSource(icon);
  if (typeof source === 'string') fields.icon = source;
  const mask = iconMask(icon);
  if (mask) fields.icon_mask = mask;
  const fallback = iconFallback(icon);
  if (fallback) fields.icon_fallback = fallback;
  const tint = iconTint(icon);
  if (tint) fields.icon_tint = tint;
  if (typeof icon?.tooltip === 'string') fields.icon_tooltip = icon.tooltip;
  return fields;
}

function widgetAccessories(accessories) {
  if (!Array.isArray(accessories)) return undefined;
  const out = accessories.map(item => {
    if (!item || typeof item !== 'object') return null;
    const entry = { ...widgetIconFields(item.icon) };
    const text = widgetText(item.text);
    if (text !== undefined) entry.text = text;
    if (typeof item.tooltip === 'string') entry.tooltip = item.tooltip;
    return Object.keys(entry).length ? entry : null;
  }).filter(Boolean);
  return out.length ? out : undefined;
}

function widgetFraction(value) {
  if (typeof value !== 'number' || !Number.isFinite(value)) return undefined;
  if (value < 0 || value > 1) widgetDevWarn(`fraction ${value} clamped to [0, 1]`);
  return Math.min(1, Math.max(0, value));
}

function thinTimedPoints(points) {
  if (points.length <= WIDGET_MAX_POINTS) return points;
  widgetDevWarn(`chart timed points (${points.length}) thinned to <= ${WIDGET_MAX_POINTS}`);
  const first = points[0];
  const last = points.at(-1);
  const middle = points.slice(1, -1);
  const budget = WIDGET_MAX_POINTS - 2;
  const minT = first.time;
  const span = Math.max(1, last.time - minT);
  const buckets = Math.max(1, Math.floor(budget / 3));
  const grouped = Array.from({ length: buckets }, () => []);
  for (const pt of middle) {
    const idx = Math.min(buckets - 1, Math.floor(((pt.time - minT) / span) * buckets));
    grouped[idx].push(pt);
  }
  const picked = [first];
  for (const bucket of grouped) {
    if (!bucket.length) continue;
    const numeric = bucket.filter(pt => pt.value !== null);
    const gap = bucket.find(pt => pt.value === null);
    const keep = [];
    if (gap) keep.push(gap);
    if (numeric.length) {
      let lo = numeric[0];
      let hi = numeric[0];
      for (const pt of numeric) {
        if (pt.value < lo.value) lo = pt;
        if (pt.value > hi.value) hi = pt;
      }
      keep.push(lo);
      if (hi !== lo) keep.push(hi);
    }
    keep.sort((a, b) => a.time - b.time);
    for (const pt of keep) {
      if (picked.length < WIDGET_MAX_POINTS - 1) picked.push(pt);
    }
  }
  picked.push(last);
  return picked;
}

function normalizeChartProps(props) {
  const raw = Array.isArray(props.points) ? props.points : [];
  const isTimed = raw.some(pt => pt && typeof pt === 'object');
  const out = {};
  if (isTimed) {
    let start = widgetTimestamp(props.start);
    let end = widgetTimestamp(props.end);
    if (start !== undefined && end !== undefined && start >= end) {
      widgetDevWarn('chart start must be before end; ignoring both');
      start = undefined;
      end = undefined;
    }
    let points = raw.map(pt => {
      if (!pt || typeof pt !== 'object') return null;
      const time = widgetTimestamp(pt.time);
      if (time === undefined) return null;
      if (pt.value === null) return { time, value: null };
      if (typeof pt.value !== 'number' || !Number.isFinite(pt.value)) {
        widgetDevWarn('chart point value must be finite or null; omitted');
        return null;
      }
      return { time, value: pt.value };
    }).filter(Boolean).sort((a, b) => a.time - b.time);
    if (start !== undefined) points = points.filter(pt => pt.time >= start);
    if (end !== undefined) points = points.filter(pt => pt.time <= end);
    out.points = thinTimedPoints(points);
    if (start !== undefined) out.start = start;
    if (end !== undefined) out.end = end;
  } else {
    if (props.start !== undefined || props.end !== undefined) {
      widgetDevWarn('chart start/end ignored for plain number points');
    }
    const points = raw.filter(v => {
      if (v === null) return true;
      if (typeof v === 'number' && Number.isFinite(v)) return true;
      widgetDevWarn('chart number must be finite or null; omitted');
      return false;
    });
    if (points.length > WIDGET_MAX_POINTS) {
      widgetDevWarn(`chart points (${points.length}) truncated to last ${WIDGET_MAX_POINTS}`);
      out.points = points.slice(-WIDGET_MAX_POINTS);
    } else {
      out.points = points;
    }
  }
  let min = typeof props.min === 'number' && Number.isFinite(props.min) ? props.min : undefined;
  let max = typeof props.max === 'number' && Number.isFinite(props.max) ? props.max : undefined;
  if (min !== undefined && max !== undefined && min >= max) {
    widgetDevWarn('chart min must be below max; ignoring both');
    min = undefined;
    max = undefined;
  }
  if (min !== undefined) out.min = min;
  if (max !== undefined) out.max = max;
  if (typeof props.referenceLine === 'number' && Number.isFinite(props.referenceLine)) {
    const aboveMin = min === undefined || props.referenceLine >= min;
    const belowMax = max === undefined || props.referenceLine <= max;
    if (aboveMin && belowMax) out.referenceLine = props.referenceLine;
    else widgetDevWarn('chart referenceLine outside [min, max]; omitted');
  }
  return out;
}

function widgetContainer(template, props) {
  return React.createElement(
    'xcast-widget-root',
    { ...props, template },
    React.createElement('xcast-action-root', null, props.actions),
    props.children,
  );
}

function widgetItem(props) {
  return React.createElement(
    'xcast-widget-item',
    props,
    React.createElement('xcast-action-root', null, props.actions),
  );
}

const WidgetEmptyState = props => React.createElement('xcast-widget-empty-state', {
  title: props.title,
  subtitle: props.subtitle,
});
const WidgetCharts = props => widgetContainer('charts', props);
WidgetCharts.Item = widgetItem;
const WidgetGauges = props => widgetContainer('gauges', props);
WidgetGauges.Item = widgetItem;
WidgetGauges.Variant = Object.freeze({ Ring: 'ring', Dial: 'dial' });
const WidgetList = props => widgetContainer('list', props);
WidgetList.Item = widgetItem;
WidgetList.Layout = Object.freeze({ Tiles: 'tiles', Rows: 'rows' });
const WidgetMedia = props => widgetContainer('media', props);
const WidgetStats = props => widgetContainer('stats', props);
WidgetStats.Item = widgetItem;
const WidgetStatus = props => widgetContainer('status', props);
const WidgetTimer = props => widgetContainer('timer', props);

export const Widget = Object.freeze({
  EmptyState: WidgetEmptyState,
  Charts: WidgetCharts,
  Gauges: WidgetGauges,
  List: WidgetList,
  Media: WidgetMedia,
  Stats: WidgetStats,
  Status: WidgetStatus,
  Timer: WidgetTimer,
});

export class ViewSession {
  constructor(Component, args, send) {
    this.Component = Component;
    this.args = args;
    this.submenu = null;
    this.send = send;
    this.actions = new Map();
    this.openWithApps = new Map();
    this.quickLookItems = new Map();
    this.formValues = new Map();
    this.searchText = '';
    this.searchRevision = 0;
    this.searchInteracted = false;
    this.searchPropSet = false;
    this.searchPropSeen = false;
    this.lastSearchProp = undefined;
    this.searchThrottleTimer = null;
    this.searchThrottlePending = [];
    this.selectedItem = undefined;
    this.selectionInteracted = false;
    this.selectedPropSeen = false;
    this.lastSelectedProp = undefined;
    this.selectionRevision = 0;
    this.selectedDepth = 0;
    this.selectionCollection = null;
    this.popCallbacks = [];
    this.actionPanelOverrides = new Map();
    this.actionPanelContexts = new Map();
    this.draftDepths = new Set();
    this.resetFieldQueue = Promise.resolve();
    this.active = false;
    this.flushPromise = null;
    this.flushPending = null;
    this.navigation = {
      push: (element, onPop) => {
        this.submenu = null;
        if (!this.draftDepths.has(this.depth + 1)) {
          for (const key of this.formValues.keys()) {
            if (key.startsWith(`${this.depth + 1}:`)) this.formValues.delete(key);
          }
        }
        this.popCallbacks.push(onPop);
        this.setStack(stack => [...stack, element]);
      },
      pop: () => {
        if (this.depth > 1) {
          const draft = this.draftDepths.has(this.depth);
          if (!draft) {
            for (const key of this.formValues.keys()) {
              if (key.startsWith(`${this.depth}:`)) this.formValues.delete(key);
            }
            this.draftDepths.delete(this.depth);
          }
          this.popCallbacks.pop()?.();
          this.setStack(stack => stack.slice(0, -1));
        }
      },
    };
  }

  async start() {
    this.active = true;
    currentSession = this;
    await hydrateStoredValues();
    const session = this;
    function Page({ element, index }) {
      const [override, setOverride] = React.useState(null);
      session.actionPanelOverrides.set(index, override);
      const panel = React.useMemo(() => ({ update: setOverride }), []);
      session.actionPanelContexts.set(index, panel);
      return React.createElement(ActionPanelContext.Provider, { value: panel },
        React.createElement('xcast-page', null, element));
    }
    function Root() {
      const [stack, setStack] = React.useState([React.createElement(session.Component, session.args)]);
      session.setStack = setStack;
      session.depth = stack.length;
      return React.createElement(NavigationContext.Provider, { value: session.navigation },
        stack.map((page, index) => React.createElement(Page, { key: index, index, element: page })));
    }
    await act(async () => { this.renderer = create(React.createElement(Root)); });
    this.publish();
    const fields = this.snapshot().fields;
    const firstField = fields?.find(field => field.autoFocus) ?? fields?.find(field => field.id);
    if (firstField) await this.focus(firstField.id);
    this.timer = setInterval(() => {
      if (!this.flushPromise && !this.flushPending) void this.flush();
    }, 25);
  }

  snapshot() {
    if (this.searchDepth !== this.depth) {
      this.searchDepth = this.depth;
      this.searchText = '';
      this.searchInteracted = false;
      this.searchPropSet = false;
      this.searchPropSeen = false;
      this.lastSearchProp = undefined;
      this.selectedItem = undefined;
      this.selectionInteracted = false;
      this.selectedPropSeen = false;
      this.lastSelectedProp = undefined;
    }
    this.quickLookItems.clear();
    const actions = new Map();
    let nextId = 0;
    const register = (title, run, icon, shortcut, mask, fallback, tint, style, autoFocus) => {
      const id = String(++nextId);
      actions.set(id, run);
      const validShortcut = normalizeShortcut(shortcut);
      return { id, title, ...(typeof icon === 'string' ? { icon } : {}),
        ...(style === Action.Style.Destructive ? { style: Action.Style.Destructive } : {}),
        ...(autoFocus === true ? { autoFocus: true } : {}),
        ...(mask ? { icon_mask: mask } : {}),
        ...(fallback ? { icon_fallback: fallback } : {}),
        ...(tint ? { icon_tint: tint } : {}),
        ...(validShortcut ? { shortcut: validShortcut } : {}) };
    };
    const panelOverride = this.actionPanelOverrides.get(this.depth - 1);
    const viewActions = (actions, owner) => {
      let node = jsonActionElement(panelOverride ?? actions);
      let path = [];
      if (this.submenu && this.submenu.owner === owner && this.submenu.depth === this.depth) {
        for (const title of this.submenu.path) {
          const child = findSubmenu(node, title);
          if (!child) {
            this.submenu = path.length ? { ...this.submenu, path } : null;
            break;
          }
          node = actionChildren(child);
          path.push(title);
        }
        if (this.submenu) {
          result.submenuOpen = true;
          result.submenuPath = [...path];
        }
      }
      return visitActions(node, register, [], title => {
        this.submenu = { owner, depth: this.depth, path: [...path, title] };
      }, { quickLookPath: this.quickLookItems.get(owner),
        panel: this.actionPanelContexts.get(this.depth - 1), navigation: this.navigation });
    };
    const result = { kind: 'list', items: [] };
    let emptyView;
    let sectionId = 0;
    const walk = (node, section, formDrafts = false) => {
      if (!node) return;
      if (Array.isArray(node)) { node.forEach(child => walk(child, section, formDrafts)); return; }
      if (node.type === 'xcast-section') {
        const nextSection = { id: ++sectionId, title: node.props.title, subtitle: node.props.subtitle,
          columns: node.props.columns, aspectRatio: node.props.aspectRatio, fit: node.props.fit, inset: node.props.inset };
        walk(node.children, nextSection, formDrafts);
        return;
      }
      if (node.type === 'xcast-list') {
        result.kind = 'list';
        if (typeof node.props.searchText === 'string') {
          this.searchPropSet = true;
          if (!this.searchPropSeen || this.lastSearchProp !== node.props.searchText) {
            this.searchText = node.props.searchText;
            this.searchInteracted = false;
          }
          this.searchPropSeen = true;
          this.lastSearchProp = node.props.searchText;
        }
        if (node.props.selectedItemId !== undefined) {
          const selected = node.props.selectedItemId == null ? null : String(node.props.selectedItemId);
          if (!this.selectedPropSeen || this.lastSelectedProp !== selected) {
            this.selectedItem = selected;
            this.selectionInteracted = false;
            this.selectionRevision += 1;
          }
          this.selectedPropSeen = true;
          this.lastSelectedProp = selected;
        }
        if (node.props.isShowingDetail) result.isShowingDetail = true;
        result.filtering = node.props.filtering;
        if (node.props.isLoading) result.isLoading = true;
        if (node.props.pagination) result.pagination = { hasMore: !!node.props.pagination.hasMore };
        if (node.props.searchBarPlaceholder) result.searchBarPlaceholder = String(node.props.searchBarPlaceholder);
        const dropdown = searchDropdown(findRenderedSlot(node.children,
          value => value?.type === 'xcast-dropdown-marker') ?? node.props.searchBarAccessory);
        if (dropdown) result.searchBarAccessory = dropdown;
        const rootActions = node.children?.find(child => child?.type === 'xcast-action-root');
        const actionNodes = rootActions?.children ?? node.props.actions;
        const found = viewActions(actionNodes, 'view');
        if (found.length) result.actions = found;
        const panelTitle = actionPanelTitle(actionNodes);
        if (panelTitle !== undefined) result.actionPanelTitle = panelTitle;
      }
      if (node.type === 'xcast-grid') {
        result.kind = 'grid';
        if (typeof node.props.searchText === 'string') {
          this.searchPropSet = true;
          if (!this.searchPropSeen || this.lastSearchProp !== node.props.searchText) {
            this.searchText = node.props.searchText;
            this.searchInteracted = false;
          }
          this.searchPropSeen = true;
          this.lastSearchProp = node.props.searchText;
        }
        if (node.props.selectedItemId !== undefined) {
          const selected = node.props.selectedItemId == null ? null : String(node.props.selectedItemId);
          if (!this.selectedPropSeen || this.lastSelectedProp !== selected) {
            this.selectedItem = selected;
            this.selectionInteracted = false;
            this.selectionRevision += 1;
          }
          this.selectedPropSeen = true;
          this.lastSelectedProp = selected;
        }
        result.columns = node.props.columns;
        if (node.props.itemSize) result.itemSize = node.props.itemSize;
        result.aspectRatio = node.props.aspectRatio;
        result.fit = node.props.fit;
        result.inset = node.props.inset;
        result.filtering = node.props.filtering;
        if (node.props.isLoading) result.isLoading = true;
        if (node.props.pagination) result.pagination = { hasMore: !!node.props.pagination.hasMore };
        if (node.props.searchBarPlaceholder) result.searchBarPlaceholder = String(node.props.searchBarPlaceholder);
        const dropdown = searchDropdown(findRenderedSlot(node.children,
          value => value?.type === 'xcast-dropdown-marker') ?? node.props.searchBarAccessory);
        if (dropdown) result.searchBarAccessory = dropdown;
        const rootActions = node.children?.find(child => child?.type === 'xcast-action-root');
        const found = viewActions(rootActions?.children ?? node.props.actions, 'view');
        if (found.length) result.actions = found;
      }
      if (node.type === 'xcast-detail') {
        result.kind = 'detail';
        result.markdown = node.props.markdown;
        if (node.props.isLoading) result.isLoading = true;
        const metadata = metadataRows(node.children ?? node.props.metadata, [], register);
        if (metadata.length) result.metadata = metadata;
        const found = viewActions(jsonActionElement(node.children ?? node.props.actions), 'view');
        if (found.length) result.actions = found;
      }
      if (node.type === 'xcast-form') {
        result.kind = 'form';
        if (node.props.isLoading) result.isLoading = true;
        if (node.props.enableDrafts) {
          result.enableDrafts = true;
          this.draftDepths.add(this.depth);
        }
        result.fields = [];
        const accessory = node.props.searchBarAccessory;
        if (React.isValidElement(accessory) && accessory.type === Form.LinkAccessory
          && typeof accessory.props.target === 'string' && typeof accessory.props.text === 'string') {
          result.searchBarAccessory = { target: accessory.props.target, text: accessory.props.text };
        }
        const found = viewActions(jsonActionElement(node.children ?? node.props.actions), 'view');
        if (found.length) result.actions = found;
      }
      if (node.type === 'xcast-field') {
        const id = node.props.id;
        const options = [];
        const collectOptions = child => {
          if (!child) return;
          if (Array.isArray(child)) { child.forEach(collectOptions); return; }
          if (child.type === 'xcast-option') options.push(dropdownOption(child.props));
          else collectOptions(child.children);
        };
        if (node.props.kind === 'dropdown' || node.props.kind === 'tagpicker') collectOptions(node.children);
        const arrayField = node.props.kind === 'tagpicker' || node.props.kind === 'filepicker';
        const dateType = node.props.type ?? 'date_time';
        const stored = node.props.storeValue === true ? storedValue(id, node.props.kind) : undefined;
        const draft = formDrafts ? storedValue(id, 'draft') : undefined;
        const value = node.props.kind === 'date'
          ? (node.props.value !== undefined ? formatDate(node.props.value, dateType)
            : this.formValues.get(`${this.depth}:${id}`) ?? stored ?? draft ?? formatDate(node.props.defaultValue, dateType))
          : node.props.value ?? this.formValues.get(`${this.depth}:${id}`) ?? stored
            ?? draft ?? node.props.defaultValue ?? (node.props.kind === 'dropdown' ? options[0]?.value : arrayField ? [] : '') ?? '';
        if (arrayField && (!Array.isArray(value) || value.some(item => typeof item !== 'string' && !(node.props.kind === 'filepicker' && (Buffer.isBuffer(item) || (item && typeof item.base64 === 'string')))))) {
          throw new TypeError(`Form.${node.props.kind === 'tagpicker' ? 'TagPicker' : 'FilePicker'} ${id} value must be a string array`);
        }
        const field = { id, kind: node.props.kind, title: node.props.title,
          value: node.props.kind === 'checkbox' ? Boolean(value) : arrayField ? value.map(item => Buffer.isBuffer(item) ? pathLike(item) : item) : String(value),
          placeholder: String(node.props.placeholder ?? (node.props.kind === 'date'
            ? dateType === 'date' ? 'YYYY-MM-DD' : 'YYYY-MM-DD HH:mm:ss' : '')) };
        if (node.props.kind === 'dropdown' && node.props.throttle === true) field.throttle = true;
        if (node.props.kind === 'textarea' && node.props.enableMarkdown === true) field.enableMarkdown = true;
        if (node.props.kind === 'date') {
          field.dateType = dateType;
          if (node.props.min) field.min = dateType === 'date'
            ? parseDate(formatDate(node.props.min, dateType), dateType).getTime() : node.props.min.getTime();
          if (node.props.max) field.max = dateType === 'date'
            ? parseDate(formatDate(node.props.max, dateType), dateType).getTime() : node.props.max.getTime();
        }
        if (node.props.error) field.error = String(node.props.error);
        if (node.props.info) field.info = String(node.props.info);
        if (node.props.autoFocus === true) field.autoFocus = true;
        if (node.props.storeValue === true) field.storeValue = true;
        if (node.props.kind === 'checkbox' && node.props.label !== undefined) field.label = String(node.props.label);
        if (node.props.kind === 'dropdown' || node.props.kind === 'tagpicker') field.options = options;
        if (node.props.kind === 'filepicker') {
          field.canChooseFiles = node.props.canChooseFiles !== false;
          field.canChooseDirectories = node.props.canChooseDirectories === true;
          field.allowMultipleSelection = node.props.allowMultipleSelection !== false;
          field.showHiddenFiles = node.props.showHiddenFiles === true;
        }
        result.fields.push(field);
      }
      if (node.type === 'xcast-display') {
        result.fields.push({ kind: node.props.kind, title: node.props.title ?? '', text: node.props.text ?? '' });
      }
      if (node.type === 'xcast-item') {
        const item = { id: node.props.id ?? `auto:${result.items.length}`, title: node.props.title, subtitle: node.props.subtitle };
        const quickLookPath = node.props.quickLook?.path == null ? undefined : pathLike(node.props.quickLook.path);
        if (quickLookPath && (typeof quickLookPath !== 'string' || quickLookPath.length > 0)) {
          item.quick_look = { path: quickLookPath };
          if (typeof node.props.quickLook.name === 'string') item.quick_look.name = node.props.quickLook.name;
          this.quickLookItems.set(`item:${result.items.length}`, quickLookPath);
        }
        if (section) {
          item.section = section.id;
          item.sectionTitle = section.title;
          item.sectionSubtitle = section.subtitle;
          if (Number.isInteger(section.columns)) item.sectionColumns = Math.max(1, Math.min(8, section.columns));
          if (section.aspectRatio) item.sectionAspectRatio = section.aspectRatio;
          if (section.fit) item.sectionFit = section.fit;
          if (section.inset) item.sectionInset = section.inset;
        }
        if (node.props.icon) item.icon = node.props.icon;
        if (node.props.icon_mask) item.icon_mask = node.props.icon_mask;
        if (node.props.icon_fallback) item.icon_fallback = node.props.icon_fallback;
        if (node.props.icon_tint) item.icon_tint = node.props.icon_tint;
        if (node.props.icon_tooltip !== undefined) item.icon_tooltip = node.props.icon_tooltip;
        if (node.props.titleTooltip !== undefined) item.titleTooltip = node.props.titleTooltip;
        if (node.props.subtitleTooltip !== undefined) item.subtitleTooltip = node.props.subtitleTooltip;
        if (node.props.content) item.content = node.props.content;
        if (node.props.content_fallback) item.content_fallback = node.props.content_fallback;
        if (node.props.content_mask) item.content_mask = node.props.content_mask;
        if (node.props.content_tint) item.content_tint = node.props.content_tint;
        if (node.props.content_color) item.content_color = node.props.content_color;
        if (node.props.content_tooltip !== undefined) item.content_tooltip = node.props.content_tooltip;
        if (node.props.accessory_icon) item.accessory_icon = node.props.accessory_icon;
        if (node.props.accessory_icon_tint) item.accessory_icon_tint = node.props.accessory_icon_tint;
        if (node.props.accessory_icon_tooltip !== undefined) item.accessory_icon_tooltip = node.props.accessory_icon_tooltip;
        const detail = detailValue(findRenderedSlot(node.children,
          value => value?.type === 'xcast-detail-marker') ?? node.props.detail, register);
        if (detail) item.detail = detail;
        if (node.props.keywords?.length) item.keywords = node.props.keywords;
        if (node.props.accessories?.length) item.accessories = node.props.accessories;
        if (node.props.accessory_data?.length) item.accessory_data = node.props.accessory_data;
        const actionNodes = jsonActionElement(node.children ?? node.props.actions);
        const found = viewActions(actionNodes, `item:${result.items.length}`);
        if (found.length) item.actions = found;
        const panelTitle = actionPanelTitle(actionNodes);
        if (panelTitle !== undefined) item.actionPanelTitle = panelTitle;
        result.items.push(item);
      }
      if (node.type === 'xcast-empty') {
        const rootActions = node.children?.find(child => child?.type === 'xcast-action-root');
        emptyView = { ...node.props, actions: rootActions?.children ?? node.props.actions };
      }
      walk(node.children, section, node.type === 'xcast-form' ? node.props.enableDrafts === true : formDrafts);
    };
    const pages = this.renderer.toJSON();
    const page = Array.isArray(pages) ? pages.at(-1) : pages;
    const widgetRoot = page?.children?.find(node => node?.type === 'xcast-widget-root');
    if (widgetRoot) {
      const props = widgetRoot.props ?? {};
      const template = String(props.template ?? 'status');
      const widgetView = { kind: 'widget', template, isLoading: !!props.isLoading };
      const widgetActionNodes = widgetRoot.children?.find(child => child?.type === 'xcast-action-root')?.children ?? props.actions;
      const rootActions = visitActions(jsonActionElement(widgetActionNodes), register, [], undefined, {
        panel: this.actionPanelContexts.get(this.depth - 1),
        navigation: this.navigation,
        widget: true,
      });
      if (rootActions.length) widgetView.actions = rootActions;
      const emptyNode = widgetRoot.children?.find(child => child?.type === 'xcast-widget-empty-state');
      if (emptyNode) {
        widgetView.emptyState = {
          title: String(emptyNode.props?.title ?? ''),
          ...(emptyNode.props?.subtitle !== undefined ? { subtitle: String(emptyNode.props.subtitle) } : {}),
        };
      }
      const itemNodes = (widgetRoot.children ?? []).filter(child => child?.type === 'xcast-widget-item');
      if (['charts', 'gauges', 'list', 'stats'].includes(template)) {
        if (itemNodes.length > WIDGET_MAX_ITEMS) {
          widgetDevWarn(`${template} items (${itemNodes.length}) truncated to ${WIDGET_MAX_ITEMS}`);
        }
        if (template === 'gauges') widgetView.variant = props.variant === Widget.Gauges.Variant.Dial ? 'dial' : 'ring';
        if (template === 'list') widgetView.layout = props.layout === Widget.List.Layout.Rows ? 'rows' : 'tiles';
        widgetView.items = itemNodes.slice(0, WIDGET_MAX_ITEMS).map(itemNode => {
          const itemProps = itemNode.props ?? {};
          const item = { title: String(itemProps.title ?? '') };
          const hasId = typeof itemProps.id === 'string' && itemProps.id.length > 0;
          if (hasId) item.id = itemProps.id;
          if (template === 'charts') {
            const accessories = widgetAccessories(itemProps.accessories);
            if (accessories) item.accessories = accessories;
            const color = colorLike(itemProps.color);
            if (color) item.color = color;
            Object.assign(item, normalizeChartProps(itemProps));
          } else if (template === 'gauges') {
            if (typeof itemProps.subtitle === 'string') item.subtitle = itemProps.subtitle;
            if (typeof itemProps.value === 'string') item.value = itemProps.value;
            const fraction = widgetFraction(itemProps.fraction);
            if (fraction !== undefined) item.fraction = fraction;
            Object.assign(item, widgetIconFields(itemProps.icon));
            const color = colorLike(itemProps.color);
            if (color) item.color = color;
            if (itemProps.isStale === true) item.isStale = true;
            if (typeof itemProps.tooltip === 'string') item.tooltip = itemProps.tooltip;
          } else if (template === 'list') {
            const subtitle = widgetText(itemProps.subtitle);
            if (subtitle !== undefined) item.subtitle = subtitle;
            const accessories = widgetAccessories(itemProps.accessories);
            if (accessories) item.accessories = accessories;
            Object.assign(item, widgetIconFields(itemProps.icon));
          } else if (template === 'stats') {
            item.value = String(itemProps.value ?? '');
            const fraction = widgetFraction(itemProps.fraction);
            if (fraction !== undefined) item.fraction = fraction;
            const color = colorLike(itemProps.color);
            if (color) item.color = color;
            if (itemProps.isStale === true) item.isStale = true;
            if (typeof itemProps.tooltip === 'string') item.tooltip = itemProps.tooltip;
          }
          if (hasId) {
            const itemActionNodes = itemNode.children?.find(child => child?.type === 'xcast-action-root')?.children ?? itemProps.actions;
            const itemActions = visitActions(jsonActionElement(itemActionNodes), register, [], undefined, {
              panel: this.actionPanelContexts.get(this.depth - 1),
              navigation: this.navigation,
              widget: true,
            });
            if (itemActions.length) item.actions = itemActions;
          }
          return item;
        });
      } else if (template === 'status') {
        widgetView.title = String(props.title ?? '');
        if (props.subtitle !== undefined) widgetView.subtitle = String(props.subtitle);
      } else if (template === 'timer') {
        widgetView.title = String(props.title ?? '');
        if (props.subtitle !== undefined) widgetView.subtitle = String(props.subtitle);
        const endsAt = widgetTimestamp(props.endsAt);
        const startedAt = widgetTimestamp(props.startedAt);
        const pausedAt = widgetTimestamp(props.pausedAt);
        if (endsAt !== undefined) widgetView.endsAt = endsAt;
        if (startedAt !== undefined) widgetView.startedAt = startedAt;
        if (pausedAt !== undefined) widgetView.pausedAt = pausedAt;
        if (typeof props.duration === 'number' && Number.isFinite(props.duration) && props.duration >= 0) {
          widgetView.duration = props.duration;
        }
        const color = colorLike(props.color);
        if (color) widgetView.color = color;
      } else if (template === 'media') {
        const m = props.media;
        if (m && typeof m === 'object' && typeof m.title === 'string'
          && typeof m.position === 'number' && Number.isFinite(m.position) && m.position >= 0
          && typeof m.observedAt === 'number' && Number.isFinite(m.observedAt)) {
          const duration = typeof m.duration === 'number' && Number.isFinite(m.duration) && m.duration >= 0 ? m.duration : undefined;
          widgetView.media = {
            title: m.title,
            ...(typeof m.artist === 'string' ? { artist: m.artist } : {}),
            ...(duration !== undefined ? { duration } : {}),
            position: m.position,
            observedAt: m.observedAt,
            isPlaying: !!m.isPlaying,
            ...(m.artwork !== undefined ? { artwork: widgetIconFields(m.artwork) } : {}),
            ...(m.appIcon !== undefined ? { appIcon: widgetIconFields(m.appIcon) } : {}),
          };
        }
        const mediaActions = {};
        const panelExtras = [];
        for (const [prop, key, title] of [
          ['onTogglePlayback', 'togglePlayback', 'Play/Pause'],
          ['onNext', 'next', 'Skip Forward'],
          ['onPrevious', 'previous', 'Skip Back'],
        ]) {
          if (typeof props[prop] === 'function') {
            const registered = register(title, props[prop]);
            mediaActions[key] = registered.id;
            panelExtras.push(registered);
          }
        }
        if (Object.keys(mediaActions).length) {
          widgetView.mediaActions = mediaActions;
          widgetView.actions = [...(widgetView.actions ?? []), ...panelExtras];
        }
      }
      this.actions = actions;
      return widgetView;
    }
    const menuRoot = page?.children?.find(node => node?.type === 'xcast-menu-bar');
    if (menuRoot) {
      const menuItems = nodes => (nodes ?? []).map(node => {
        if (node.type === 'xcast-menu-separator') return { kind: 'separator' };
        if (node.type === 'xcast-menu-section') return { kind: 'section', title: String(node.props.title ?? ''), items: menuItems(node.children) };
        if (node.type === 'xcast-menu-submenu') return { kind: 'submenu', title: String(node.props.title ?? ''), items: menuItems(node.children) };
        if (node.type === 'xcast-menu-item') {
          // Keep item construction in one place so `alternate` follows the same
          // contract as a normal MenuBarExtra.Item.  React keeps the alternate
          // element in props (it is not a rendered child), hence it must be
          // serialized explicitly here.
          const serializeItem = (itemNode, { alternate = false } = {}) => {
            if (!itemNode || itemNode.type !== 'xcast-menu-item') return null;
            const props = itemNode.props ?? {};
            const item = { kind: 'item', title: String(props.title ?? ''), subtitle: String(props.subtitle ?? ''),
              disabled: props.disabled === true || typeof props.onAction !== 'function' };
            if (typeof props.tooltip === 'string') item.tooltip = props.tooltip;
            const icon = iconSource(props.icon);
            if (typeof icon === 'string') item.icon = icon;
            const fallback = iconFallback(props.icon);
            if (fallback) item.icon_fallback = fallback;
            const tint = iconTint(props.icon);
            if (tint) item.icon_tint = tint;
            // Raycast derives an alternate shortcut from its parent.  Do not
            // serialize a shortcut supplied on the alternate itself.
            if (!alternate) {
              const shortcut = normalizeShortcut(props.shortcut);
              if (shortcut) item.shortcut = shortcut;
            }
            if (typeof props.onAction === 'function') {
              const id = String(++nextId);
              item.id = id;
              // Raycast exposes alternate items as the alternate presentation of
              // the same menu action. Their callback still receives the normal
              // ItemActionEvent (left-click/right-click), never an "alternate"
              // event type.
              actions.set(id, event => props.onAction(event ?? { type: 'left-click' }));
            }
            const alternateNode = itemNode.children?.find(child => child?.type === 'xcast-menu-alternate');
            if (!alternate && alternateNode) {
              const alternateItem = serializeItem({ type: 'xcast-menu-item', props: alternateNode.props }, { alternate: true });
              if (alternateItem) item.alternate = alternateItem;
            }
            return item;
          };
          return serializeItem(node);
        }
        return null;
      }).filter(Boolean);
      this.actions = actions;
      return { kind: 'menu-bar', title: String(menuRoot.props.title ?? ''),
        tooltip: String(menuRoot.props.tooltip ?? ''), isLoading: !!menuRoot.props.isLoading,
        ...(typeof iconSource(menuRoot.props.icon) === 'string' ? { icon: iconSource(menuRoot.props.icon) } : {}),
        ...(iconFallback(menuRoot.props.icon) ? { icon_fallback: iconFallback(menuRoot.props.icon) } : {}),
        ...(iconTint(menuRoot.props.icon) ? { icon_tint: iconTint(menuRoot.props.icon) } : {}),
        items: menuItems(menuRoot.children) };
    }
    walk(Array.isArray(pages) ? pages.at(-1)?.children : pages?.children);
    if ((result.kind === 'list' || result.kind === 'grid') && result.filtering && this.searchText.trim()) {
      const query = this.searchText.trim().toLocaleLowerCase();
      result.items = result.items.filter(item =>
        [item.title, item.subtitle, ...(item.keywords ?? [])]
          .some(value => String(value ?? '').toLocaleLowerCase().includes(query)));
    }
    if (result.kind === 'list' || result.kind === 'grid') {
      if (this.searchPropSet || this.searchInteracted) result.searchText = this.searchText;
      const selectedIndex = this.selectedItem == null ? -1 : result.items.findIndex(item => item.id === this.selectedItem);
      if (selectedIndex >= 0) {
        result.selectedItemId = this.selectedItem;
        result.selectedIndex = selectedIndex;
        result.selectionRevision = this.selectionRevision;
      }
    }
    if ((result.kind === 'list' || result.kind === 'grid') && result.items.length === 0 && emptyView) {
      result.empty = emptyView.title;
      if (emptyView.icon) result.emptyIcon = { icon: emptyView.icon,
        icon_mask: emptyView.icon_mask, icon_tint: emptyView.icon_tint, icon_fallback: emptyView.icon_fallback };
      if (emptyView.description) result.emptyDescription = emptyView.description;
      const found = viewActions(emptyView.actions, 'empty');
      if (found.length) result.actions = found;
    }
    delete result.filtering;
    this.actions = actions;
    return result;
  }

  publish() {
    const view = this.snapshot();
    const serialized = JSON.stringify(view);
    const published = `${this.depth}:${serialized}`;
    if (published !== this.lastView) {
      this.lastView = published;
      this.send({ type: 'view', view, depth: this.depth,
        searchRevision: this.searchRevision, selectionRevision: this.selectionRevision });
    }
  }

  flush() {
    if (!this.active || !this.renderer) return Promise.resolve();
    if (this.flushPending) return this.flushPending;
    const run = async () => {
      if (!this.active || !this.renderer) return;
      await act(async () => {});
      if (this.active && this.renderer) this.publish();
    };
    const clear = promise => {
      if (this.flushPromise === promise) this.flushPromise = null;
    };
    if (!this.flushPromise) {
      const current = run().finally(() => clear(current));
      this.flushPromise = current;
      return current;
    }
    const startNext = () => {
      if (this.flushPending === next) this.flushPending = null;
      this.flushPromise = next;
      return run();
    };
    const next = this.flushPromise.then(startNext, startNext).finally(() => clear(next));
    this.flushPending = next;
    return next;
  }

  async action(id, eventType, eventValue) {
    const callback = this.actions.get(String(id));
    if (!callback) throw new Error('unknown action');
    const event = eventType === 'right-click' || eventType === 'left-click'
      ? { type: eventType } : eventType === 'pick-date'
        ? { type: eventType, date: eventValue ?? null } : undefined;
    let completion;
    const ctx = runtime;
    const unlockWidget = ctx?.entryPointType === 'widget';
    if (unlockWidget) ctx.inWidgetAction = true;
    try {
      act(() => { completion = callback(event); });
      await completion;
    } finally {
      if (unlockWidget) ctx.inWidgetAction = false;
    }
    await this.flush();
  }

  async openLinkAccessory() {
    const view = this.snapshot();
    if (view.kind !== 'form' || !view.searchBarAccessory?.target) throw new Error('no form link accessory');
    await open(view.searchBarAccessory.target);
  }

  async pop() {
    if (this.submenu) {
      this.submenu.path.pop();
      if (this.submenu.path.length === 0) this.submenu = null;
      this.publish();
      return;
    }
    await act(async () => { this.navigation.pop(); });
    this.publish();
  }

  async popToRoot() {
    await act(async () => {
      while (this.depth > 1) {
        const draft = this.draftDepths.has(this.depth);
        if (!draft) {
          for (const key of this.formValues.keys()) {
            if (key.startsWith(`${this.depth}:`)) this.formValues.delete(key);
          }
          this.draftDepths.delete(this.depth);
        }
        this.popCallbacks.pop()?.();
        this.depth -= 1;
      }
      this.setStack(stack => stack.slice(0, 1));
    });
    this.publish();
  }

  async search(text) {
    const pages = this.renderer.root.findAllByType('xcast-page');
    const page = pages.at(-1);
    const collection = page?.findAllByType('xcast-list')[0] ?? page?.findAllByType('xcast-grid')[0];
    if (!collection) return;
    this.searchText = String(text);
    this.searchInteracted = true;
    const callback = collection.props.onSearchTextChange;
    if (typeof callback === 'function') {
      if (collection.props.throttle === true) {
        await new Promise(resolve => {
          this.searchThrottlePending.push(resolve);
          if (this.searchThrottleTimer) clearTimeout(this.searchThrottleTimer);
          this.searchThrottleTimer = setTimeout(async () => {
            this.searchThrottleTimer = null;
            const pending = this.searchThrottlePending.splice(0);
            try {
              const query = this.searchText;
              await act(async () => { await callback(query); });
            } finally {
              pending.forEach(done => done());
            }
          }, 100);
        });
      } else {
        await act(async () => { await callback(this.searchText); });
      }
    }
    this.publish();
  }

  async selectItem(id, revision) {
    const page = this.renderer.root.findAllByType('xcast-page').at(-1);
    const collection = page?.findAllByType('xcast-list')[0] ?? page?.findAllByType('xcast-grid')[0];
    if (!collection) return;
    if (id !== null && (typeof id !== 'string' || !this.snapshot().items.some(item => item.id === id))) {
      throw new Error('unknown selected item');
    }
    const hostRevision = Number.isSafeInteger(revision) && revision >= 0 ? revision : null;
    if (this.selectedDepth === this.depth && this.selectionCollection === collection && this.selectedItem === id) {
      if (hostRevision != null && hostRevision > this.selectionRevision) {
        this.selectionRevision = hostRevision;
        this.publish();
      }
      return;
    }
    this.selectedDepth = this.depth;
    this.selectionInteracted = true;
    this.selectionCollection = collection;
    if (this.selectedItem !== id) this.submenu = null;
    this.selectedItem = id;
    if (hostRevision == null) this.selectionRevision += 1;
    else this.selectionRevision = Math.max(this.selectionRevision, hostRevision);
    if (typeof collection.props.onSelectionChange === 'function') {
      await act(async () => { await collection.props.onSelectionChange(id); });
    }
    this.publish();
  }

  async loadMore() {
    const page = this.renderer.root.findAllByType('xcast-page').at(-1);
    const collection = page?.findAllByType('xcast-list')[0] ?? page?.findAllByType('xcast-grid')[0];
    const pagination = collection?.props.pagination;
    if (pagination?.hasMore && typeof pagination.onLoadMore === 'function') {
      await act(async () => { await pagination.onLoadMore(); });
      this.publish();
    }
  }

  async selectDropdown(value) {
    const page = this.renderer.root.findAllByType('xcast-page').at(-1);
    const collection = page?.findAllByType('xcast-list')[0] ?? page?.findAllByType('xcast-grid')[0];
    // A custom searchBarAccessory is a function component; use its rendered
    // marker so callbacks and hook state belong to the live React tree.
    const dropdownNode = collection?.findAllByType('xcast-dropdown-marker')[0];
    const dropdown = dropdownNode
      ? React.createElement(dropdownNode.type, dropdownNode.props)
      : collection?.props.searchBarAccessory;
    const data = searchDropdown(dropdown);
    if (!data || !data.options.some(option => option.value === value)) throw new Error('unknown search dropdown option');
    if (typeof dropdown.props.onChange === 'function') {
      await act(async () => { await dropdown.props.onChange(value); });
    }
    if (dropdown.props.storeValue === true && dropdown.props.id != null) {
      await persistStoredValue(String(dropdown.props.id), 'dropdown', value);
    }
    this.publish();
  }

  getFormValues() {
    const form = this.snapshot();
    if (form.kind !== 'form') throw new Error('no active form');
    return Object.fromEntries(form.fields.filter(field => field.kind !== 'description' && field.kind !== 'separator').map(field => {
      if (field.kind === 'filepicker') return [field.id, field.value.map(pathFromWire)];
      if (field.kind !== 'date') return [field.id, field.value];
      const date = parseDate(field.value, field.dateType);
      if (field.value && !date) throw new Error(`invalid date for field ${field.id}`);
      if (date && ((field.min !== undefined && date.getTime() < field.min)
        || (field.max !== undefined && date.getTime() > field.max))) {
        throw new Error(`date out of range for field ${field.id}`);
      }
      return [field.id, date];
    }));
  }

  async persistStoredFormValues() {
    const page = this.renderer.root.findAllByType('xcast-page').at(-1);
    const fields = page?.findAllByType('xcast-field') ?? [];
    const values = this.getFormValues();
    for (const field of fields) {
      if (field.props.storeValue === true && values[field.props.id] !== undefined) {
        await persistStoredValue(field.props.id, field.props.kind, values[field.props.id]);
      }
    }
  }

  async clearDraftValues() {
    const page = this.renderer.root.findAllByType('xcast-page').at(-1);
    const form = page?.findAllByType('xcast-form')[0];
    if (form?.props.enableDrafts !== true) return;
    const fields = page?.findAllByType('xcast-field') ?? [];
    for (const field of fields) {
      if (field.props.id != null) await removeStoredValue(String(field.props.id), 'draft');
    }
  }

  async field(id, value) {
    const pages = this.renderer.root.findAllByType('xcast-page');
    const field = pages.at(-1)?.findAllByType('xcast-field')
      .find(candidate => candidate.props.id === id);
    if (!field) throw new Error('unknown form field');
    let rawValue;
    if (field.props.kind === 'tagpicker' || field.props.kind === 'filepicker') {
      if (!Array.isArray(value) || value.some(item => typeof item !== 'string' && !(field.props.kind === 'filepicker' && (Buffer.isBuffer(item) || (item && typeof item.base64 === 'string'))))) {
        throw new TypeError(`Form.${field.props.kind === 'tagpicker' ? 'TagPicker' : 'FilePicker'} value must be a string array`);
      }
      if (field.props.kind === 'tagpicker') {
        const options = field.findAllByType('xcast-option').map(option => option.props.value);
        if (value.some(item => !options.includes(item))) throw new Error('unknown Form.TagPicker option');
      } else if (field.props.allowMultipleSelection === false && value.length > 1) {
        throw new Error('Form.FilePicker allows only one selection');
      }
      rawValue = field.props.kind === 'filepicker' ? [...new Map(value.map(item => { const path = Buffer.isBuffer(item) ? pathLike(item) : item; pathFromWire(path); return [JSON.stringify(path), path]; })).values()] : [...new Set(value)];
    } else {
      rawValue = field.props.kind === 'checkbox' ? value === true : String(value);
    }
    this.formValues.set(`${this.depth}:${id}`, rawValue);
    if (typeof field.props.onChange === 'function') {
      const callbackValue = field.props.kind === 'date'
        ? parseDate(rawValue, field.props.type) : field.props.kind === 'filepicker' ? rawValue.map(pathFromWire) : rawValue;
      await act(async () => { await field.props.onChange(callbackValue); });
    }
    const form = pages.at(-1)?.findAllByType('xcast-form')[0];
    if (form?.props.enableDrafts === true) await persistStoredValue(id, 'draft', rawValue);
    this.publish();
  }

  async focus(id, fromRef = false) {
    const page = this.renderer.root.findAllByType('xcast-page').at(-1);
    const fields = page?.findAllByType('xcast-field') ?? [];
    const next = fields.find(field => field.props.id === id);
    if (!next) throw new Error('unknown form field');
    const key = `${this.depth}:${id}`;
    if (fromRef) this.send({ type: 'focus_request', field_id: id });
    if (this.focusedField === key) return;
    const previous = this.focusedField?.startsWith(`${this.depth}:`)
      ? fields.find(field => field.props.id === this.focusedField.slice(`${this.depth}:`.length)) : undefined;
    const values = this.snapshot().fields;
    const eventValue = field => {
      const value = values.find(item => item.id === field.props.id)?.value;
      if (field.props.kind === 'date') return parseDate(value, field.props.type);
      if (field.props.kind === 'filepicker') return value.map(pathFromWire);
      return value;
    };
    this.focusedField = key;
    await act(async () => {
      if (previous?.props.onBlur) await previous.props.onBlur({ type: 'blur',
        target: { id: previous.props.id, value: eventValue(previous) } });
      if (next.props.onFocus) await next.props.onFocus({ type: 'focus',
        target: { id, value: eventValue(next) } });
    });
    this.publish();
  }

  async resetField(id) {
    const depth = this.depth;
    const targetPage = this.renderer?.root.findAllByType('xcast-page').at(-1);
    const targetElement = targetPage?.props.children;
    const operation = this.resetFieldQueue.then(async () => {
      // Let the current action/flush (or an immediate session stop) settle
      // before touching the renderer's act boundary.
      await new Promise(resolve => setTimeout(resolve, 0));
      // A ref can outlive its page: reset() is void and may queue work while
      // an action immediately navigates or closes the session.
      if (!this.active || this.depth !== depth || !this.renderer) return;
      const page = this.renderer.root.findAllByType('xcast-page').at(-1);
      if (page !== targetPage || page.props.children !== targetElement) return;
      const field = page?.findAllByType('xcast-field').find(candidate => candidate.props.id === id);
      if (!field) throw new Error('unknown form field');
      const value = field.props.defaultValue ?? (field.props.kind === 'checkbox' ? false
        : field.props.kind === 'tagpicker' || field.props.kind === 'filepicker' ? []
          : field.props.kind === 'date' ? null : '');
      await this.field(id, field.props.kind === 'date' ? formatDate(value, field.props.type) : value);
      this.send({ type: 'field_reset', field_id: id });
    });
    this.resetFieldQueue = operation.catch(() => {});
    return operation;
  }

  stop() {
    this.active = false;
    clearInterval(this.timer);
    if (this.searchThrottleTimer) clearTimeout(this.searchThrottleTimer);
    this.searchThrottleTimer = null;
    this.searchThrottlePending.splice(0).forEach(done => done());
    if (this.renderer) act(() => this.renderer.unmount());
    if (currentSession === this) currentSession = undefined;
  }
}

export function renderView(Component, args) {
  viewCollector = { kind: 'list', items: [] };
  try {
    renderToStaticMarkup(React.createElement(Component, args));
    return viewCollector;
  } finally {
    viewCollector = undefined;
  }
}

let legacyRenderedElement;
export function render(element) {
  if (!React.isValidElement(element)) throw new TypeError('render requires a React element');
  legacyRenderedElement = element;
}
export function takeLegacyRenderedElement() {
  const element = legacyRenderedElement;
  legacyRenderedElement = undefined;
  return element;
}
