import React from './node_modules/react/index.js';
import { createReadStream } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { Cache, LaunchType, environment, showToast, Toast } from './sdk.mjs';
import { hash } from './cached-function.mjs';
import { hostFetch } from './http.mjs';

function pathItems(value, dataPath) {
  if (dataPath === undefined) return Array.isArray(value) ? value : [value];
  if (typeof dataPath === 'string') {
    const parts = dataPath.replace(/^\$\.?/, '').split('.').filter(Boolean);
    let node = value;
    for (const part of parts) node = node?.[part];
    return Array.isArray(node) ? node : node === undefined ? [] : [node];
  }
  if (!(dataPath instanceof RegExp)) throw new TypeError('useStreamJSON dataPath must be a string or RegExp');
  const result = [];
  const visit = (node, path) => {
    dataPath.lastIndex = 0;
    if (dataPath.test(path)) {
      if (Array.isArray(node)) result.push(...node);
      else result.push(node);
    }
    if (node && typeof node === 'object' && !Array.isArray(node)) {
      for (const [key, child] of Object.entries(node)) visit(child, path ? `${path}.${key}` : key);
    }
  };
  dataPath.lastIndex = 0;
  visit(value, '');
  return result;
}

function completeValueEnd(text, start, final = false) {
  let depth = 0; let quote = false; let escaped = false;
  for (let i = start; i < text.length; i++) {
    const ch = text[i];
    if (quote) { if (escaped) escaped = false; else if (ch === '\\') escaped = true; else if (ch === '"') quote = false; continue; }
    if (ch === '"') { quote = true; continue; }
    if (ch === '{' || ch === '[') depth++;
    else if (ch === '}' || ch === ']') { depth--; if (depth === 0) return i + 1; }
    else if (depth === 0 && (ch === ',' || ch === ']')) return i;
  }
  // A primitive can look complete at a chunk boundary (`1` could become
  // `10`). Wait for a delimiter or EOF before emitting it.
  const primitive = /^(?:true|false|null|-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?)/.exec(text.slice(start));
  if (primitive) {
    let end = start + primitive[0].length;
    while (/\s/.test(text[end] ?? '')) end++;
    if (end >= text.length && !final) return -1;
    return end === text.length || text[end] === ',' || text[end] === ']' ? start + primitive[0].length : -1;
  }
  return -1;
}

// Locate the selected array using JSON structure, never by matching a key in
// arbitrary text.  The parser deliberately returns `undefined` for an
// incomplete prefix; the caller can append the next network chunk and retry.
function findArrayStart(text, dataPath, final = false) {
  const wanted = typeof dataPath === 'string'
    ? dataPath.replace(/^\$\.?/, '').split('.').filter(Boolean)
    : undefined;
  const pattern = dataPath instanceof RegExp ? dataPath : undefined;
  const incomplete = Symbol('incomplete');
  const string = (at) => {
    if (text[at] !== '"') return incomplete;
    let escaped = false;
    for (let i = at + 1; i < text.length; i++) {
      const ch = text[i];
      if (escaped) escaped = false;
      else if (ch === '\\') escaped = true;
      else if (ch === '"') return i + 1;
    }
    return incomplete;
  };
  const ws = at => { while (/\s/.test(text[at] ?? '')) at++; return at; };
  const match = path => {
    if (wanted) return wanted.length === path.length && wanted.every((part, i) => part === path[i]);
    if (pattern) { pattern.lastIndex = 0; return pattern.test(path.join('.')); }
    return path.length === 0;
  };
  const value = (at, path) => {
    at = ws(at); const ch = text[at];
    if (!ch) return incomplete;
    if (ch === '"') return string(at);
    if (ch === '[') {
      if (match(path)) return { start: at + 1 };
      at = ws(at + 1); if (text[at] === ']') return at + 1;
      let index = 0;
      while (true) {
        const next = value(at, path.concat(String(index++)));
        if (next === incomplete) return incomplete; if (next?.start !== undefined) return next;
        at = ws(next); if (text[at] === ']') return at + 1;
        if (text[at++] !== ',') return incomplete;
        at = ws(at); if (text[at] === ']') return incomplete;
      }
    }
    if (ch === '{') {
      at = ws(at + 1); if (text[at] === '}') return at + 1;
      while (true) {
        const endKey = string(at); if (endKey === incomplete) return incomplete;
        const key = JSON.parse(text.slice(at, endKey)); at = ws(endKey);
        if (text[at++] !== ':') return incomplete;
        const next = value(at, path.concat(key));
        if (next === incomplete) return incomplete; if (next?.start !== undefined) return next;
        at = ws(next); if (text[at] === '}') return at + 1;
        if (text[at++] !== ',') return incomplete;
        at = ws(at); if (text[at] === '}') return incomplete;
      }
    }
    const primitive = /^(?:true|false|null|-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?)/.exec(text.slice(at));
    return primitive ? at + primitive[0].length : incomplete;
  };
  const result = value(0, []);
  if (result === incomplete) { if (final) throw new SyntaxError('malformed or truncated JSON'); return undefined; }
  return result?.start === undefined ? undefined : result;
}

// Finds a streamed array without requiring the whole JSON document. Most Raycast
// dataPath regexes target a property name (or a short dotted path); retain only
// the small prefix needed to identify that property.
async function streamJSON(input, init, signal, dataPath, onItem) {
  let response;
  let fileStream;
  const inputUrl = input instanceof URL ? input : typeof input === 'string' && input.startsWith('file:') ? new URL(input) : undefined;
  if (inputUrl?.protocol === 'file:') fileStream = createReadStream(fileURLToPath(inputUrl));
  if (fileStream) response = { ok: true, body: fileStreamToReadable(fileStream) };
  else {
  // Request a genuinely incremental host response.  Without this flag the
  // bridge is allowed to buffer the complete body before exposing body chunks.
  response = await hostFetch(input, { ...init, signal }, { stream: true });
  }
  if (!response.ok) throw new Error(`HTTP ${response.status} ${response.statusText}`.trim());
  if (!response.body) return consumeText(await response.text(), dataPath, onItem);
  const reader = response.body.getReader();
  const abortReader = () => { void reader.cancel(signal?.reason).catch(() => {}); };
  signal?.addEventListener('abort', abortReader, { once: true });
  const decoder = new TextDecoder(); let text = ''; let arrayStart = -1; let cursor = 0; let rootDone = false;
  const maxDocumentSize = 16 * 1024 * 1024;
  let expectingValue = true; let sawValue = false;
  const target = typeof dataPath === 'string' ? dataPath.replace(/^\$\.?/, '').split('.').filter(Boolean).at(-1) : undefined;
  const targetRegex = dataPath instanceof RegExp ? dataPath : undefined;
  const consume = async final => {
    if (rootDone) return;
    text += decoder.decode(undefined, { stream: !final });
    if (arrayStart < 0) {
      const match = findArrayStart(text, dataPath, final);
      if (!match) return;
      arrayStart = match.start; cursor = arrayStart;
    }
    while (cursor < text.length) {
      while (/\s/.test(text[cursor] ?? '')) cursor++;
      if (text[cursor] === ']') {
        if (expectingValue && sawValue) throw new SyntaxError('trailing comma in JSON array');
        rootDone = true; cursor++; return;
      }
      if (text[cursor] === ',') {
        if (expectingValue) throw new SyntaxError('unexpected comma in JSON array');
        expectingValue = true; cursor++; continue;
      }
      if (!expectingValue) throw new SyntaxError('expected comma in JSON array');
      const end = completeValueEnd(text, cursor, final); if (end < 0) return;
      await onItem(JSON.parse(text.slice(cursor, end))); cursor = end;
      expectingValue = false; sawValue = true;
    }
  };
  let completed = false;
  try {
    while (true) {
      signal?.throwIfAborted();
      const { done, value } = await reader.read();
      if (done) {
        text += decoder.decode();
        if (text.length > maxDocumentSize) throw new RangeError(`useStreamJSON document exceeds ${maxDocumentSize} characters`);
        await consume(true);
        if (!rootDone) throw new SyntaxError('unexpected end of JSON stream');
        // The selected array may be nested, so its closing `]` is followed by
        // valid wrapper braces. Parse the complete document at EOF to accept
        // those wrappers while rejecting `[1]false` and other trailing data.
        JSON.parse(text);
        completed = true;
        break;
      }
      text += decoder.decode(value, { stream: true });
      if (text.length > maxDocumentSize) throw new RangeError(`useStreamJSON document exceeds ${maxDocumentSize} characters`);
      await consume(false);
    }
  } finally {
    signal?.removeEventListener('abort', abortReader);
    if (!completed) await reader.cancel(signal?.reason).catch(() => {});
    reader.releaseLock?.();
  }
}

function fileStreamToReadable(stream) {
  const iterator = stream[Symbol.asyncIterator]();
  return new ReadableStream({
    async pull(controller) {
      try {
        const { done, value } = await iterator.next();
        if (done) controller.close();
        else controller.enqueue(value);
      } catch (error) {
        controller.error(error);
      }
    },
    cancel(reason) { stream.destroy(reason instanceof Error ? reason : undefined); },
  });
}

async function consumeText(text, dataPath, onItem) {
  const root = JSON.parse(text);
  for (const item of pathItems(root, dataPath)) await onItem(item);
}

function asError(error) { return error instanceof Error ? error : new Error(String(error)); }

/** Raycast-compatible stream hook. The host response is bounded, so parsing is incremental by page after fetch. */
export function useStreamJSON(input, options = {}) {
  const {
    pageSize = 20, dataPath, transform, filter, initialData = [], keepPreviousData = false,
    cacheWriteDebounce = 0, execute = true, onError, onData, onWillExecute, failureToastOptions,
    ...init
  } = options;
  if (!Number.isInteger(pageSize) || pageSize <= 0) throw new TypeError('useStreamJSON pageSize must be a positive integer');
  if (!Number.isFinite(cacheWriteDebounce) || cacheWriteDebounce < 0) throw new TypeError('invalid cacheWriteDebounce');
  const key = hash([environment.commandName, input, init, dataPath, transform, filter]);
  const cache = React.useMemo(() => new Cache({ namespace: '@raycast/utils/useStreamJSON' }), []);
  const cached = React.useMemo(() => {
    const stored = cache.get(key);
    if (stored === undefined) return undefined;
    try { return JSON.parse(stored); } catch { return undefined; }
  }, [cache, key]);
  const [state, setState] = React.useState(() => ({
    data: keepPreviousData && cached !== undefined ? cached : (cached ?? initialData),
    error: undefined, isLoading: execute, hasMore: false,
  }));
  const sequence = React.useRef(0);
  const activeKey = React.useRef(key);
  activeKey.current = key;
  const [revision, setRevision] = React.useState(0);
  const all = React.useRef([]);
  const page = React.useRef(0);
  const controller = React.useRef();
  const latest = React.useRef({ input, init, dataPath, transform, filter, onError, onData, onWillExecute, failureToastOptions });
  latest.current = { input, init, dataPath, transform, filter, onError, onData, onWillExecute, failureToastOptions };

  const persistTimer = React.useRef();
  const persist = React.useCallback(value => {
    const write = () => { try { cache.set(key, JSON.stringify(value)); } catch { /* cache is best effort */ } };
    if (cacheWriteDebounce) { clearTimeout(persistTimer.current); persistTimer.current = setTimeout(write, cacheWriteDebounce); }
    else write();
  }, [cache, key, cacheWriteDebounce]);

  const revalidate = React.useCallback(() => {
    setState(previous => ({ ...previous, isLoading: true, error: undefined }));
    setRevision(value => value + 1);
  }, []);
  React.useEffect(() => {
    if (!execute) { sequence.current++; controller.current?.abort(); setState(previous => ({ ...previous, isLoading: false })); return; }
    const request = ++sequence.current;
    const abort = new AbortController();
    controller.current?.abort(); controller.current = abort;
    const config = latest.current;
    all.current = []; page.current = 0;
    setState(previous => ({ ...previous, isLoading: true, error: undefined, hasMore: false }));
    Promise.resolve().then(async () => {
      config.onWillExecute?.([String(config.input instanceof Request ? config.input.url : config.input), config.init]);
      const output = [];
      await streamJSON(config.input, config.init, abort.signal, config.dataPath, async raw => {
        if (abort.signal.aborted) throw abort.signal.reason ?? new DOMException('The operation was aborted', 'AbortError');
        const transformed = config.transform ? config.transform(raw) : raw;
        const candidates = Array.isArray(transformed) ? transformed : [transformed];
        for (const candidate of candidates) if (!config.filter || config.filter(candidate)) output.push(candidate);
        if (output.length === 1 || (output.length > 1 && output.length % pageSize === 0)) {
          setState(previous => ({ ...previous, data: output.slice(0, pageSize), isLoading: true, hasMore: true }));
        }
      });
      return output;
    }).then(items => {
      if (request !== sequence.current || abort.signal.aborted) return;
      all.current = items;
      const first = items.slice(0, pageSize); page.current = 1;
      const hasMore = items.length > first.length;
      setState({ data: first, error: undefined, isLoading: false, hasMore });
      persist(first);
      try {
        const callbackResult = config.onData?.(first, { page: 0, lastItem: undefined, cursor: undefined });
        Promise.resolve(callbackResult).catch(error => console.error('The onData callback failed', error));
      } catch (error) { console.error('The onData callback failed', error); }
    }).catch(error => {
      if (request !== sequence.current || abort.signal.aborted) return;
      const failure = asError(error);
      setState(previous => ({ ...previous, data: undefined, error: failure, isLoading: false, hasMore: false }));
      if (config.onError) config.onError(failure);
      else if (environment.launchType !== LaunchType.Background) void showToast({ style: Toast.Style.Failure,
        title: config.failureToastOptions?.title ?? 'Failed to load data',
        message: config.failureToastOptions?.message ?? failure.message,
        primaryAction: config.failureToastOptions?.primaryAction ?? { title: 'Retry', onAction: revalidate },
      }).catch(console.error);
    });
    return () => { abort.abort(); if (controller.current === abort) controller.current = undefined; };
  }, [key, execute, revision, revalidate]);

  const onLoadMore = React.useCallback(async () => {
    const start = page.current * pageSize;
    if (start >= all.current.length) return;
    const previous = all.current.slice(0, start);
    const next = all.current.slice(0, start + pageSize);
    const pagination = { page: page.current, lastItem: previous.at(-1), cursor: undefined };
    page.current++;
    setState(previous => ({ ...previous, data: next, hasMore: next.length < all.current.length }));
    persist(next.slice(0, pageSize));
    try {
      const callbackResult = latest.current.onData?.(next.slice(start), pagination);
      Promise.resolve(callbackResult).catch(error => console.error('The onData callback failed', error));
    } catch (error) { console.error('The onData callback failed', error); }
  }, [pageSize, persist]);
  const mutate = React.useCallback(async (asyncUpdate, mutationOptions = {}) => {
    const mutationKey = key;
    const before = state.data;
    if (mutationOptions.optimisticUpdate) setState(previous => ({ ...previous, data: mutationOptions.optimisticUpdate(previous.data) }));
    try {
      const value = await asyncUpdate;
      if (activeKey.current === mutationKey && mutationOptions.shouldRevalidateAfter !== false) revalidate();
      return value;
    } catch (error) {
      if (activeKey.current === mutationKey && mutationOptions.optimisticUpdate && mutationOptions.rollbackOnError !== false) {
        setState(previous => ({ ...previous, data: typeof mutationOptions.rollbackOnError === 'function' ? mutationOptions.rollbackOnError(previous.data) : before }));
      }
      throw error;
    }
  }, [key, state.data, revalidate]);
  React.useEffect(() => () => clearTimeout(persistTimer.current), [persist]);
  return { ...state, pagination: { hasMore: !!state.hasMore, onLoadMore }, revalidate, mutate };
}

