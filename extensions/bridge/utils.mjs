import React from './node_modules/react/index.js';
import { AI, Action, ActionPanel, Cache, Clipboard, Detail, LaunchType, LocalStorage, environment, showToast, Toast } from './sdk.mjs';
import { hash } from './cached-function.mjs';
import { describeRequest, describeRequestAsync, hostFetch } from './http.mjs';
import { executeSQL } from './sql.mjs';
import { configureProcess } from './process.mjs';
export { useExec, runAppleScript, runPowerShellScript } from './process.mjs';
export { useStreamJSON } from './stream-json.mjs';
export { executeSQL } from './sql.mjs';
export { OAuthService, withAccessToken, getAccessToken } from './oauth-utils.mjs';
export { withCache } from './cached-function.mjs';
export { getAvatarIcon, getFavicon, getProgressIcon } from './icon-utils.mjs';
export { createDeeplink, createExtensionDeeplink, createScriptCommandDeeplink, DeeplinkType } from './deeplink-utils.mjs';

const cachedStates = new Map();
configureProcess(undefined, { useCachedPromise });

function serializeCachedValue(value) {
  if (value === undefined) return 'undefined';
  const serialized = JSON.stringify(value, function (key, nested) {
    const original = this[key];
    if (original instanceof Date) return `__raycast_cached_date__${original.toISOString()}`;
    if (typeof Buffer !== 'undefined' && Buffer.isBuffer(original)) {
      return `__raycast_cached_buffer__${original.toString('base64')}`;
    }
    return nested;
  });
  if (serialized === undefined) throw new Error('Cached state values must be JSON serializable');
  return serialized;
}

function deserializeCachedValue(serialized, fallback) {
  if (serialized === undefined) return fallback;
  if (serialized === 'undefined') return undefined;
  try {
    return JSON.parse(serialized, (_key, value) => {
      if (typeof value === 'string' && value.startsWith('__raycast_cached_date__')) {
        return new Date(value.slice('__raycast_cached_date__'.length));
      }
      if (typeof value === 'string' && value.startsWith('__raycast_cached_buffer__') && typeof Buffer !== 'undefined') {
        return Buffer.from(value.slice('__raycast_cached_buffer__'.length), 'base64');
      }
      return value;
    });
  } catch (error) {
    console.warn('The cached data is corrupted', error);
    return fallback;
  }
}

function cachedState(cache, key) {
  const channel = `${cache.storageDirectory}\0${key}`;
  let entry = cachedStates.get(channel);
  if (!entry) {
    entry = { serialized: cache.get(key), subscribers: new Set(), timer: undefined, dirty: false };
    entry.flush = () => {
      clearTimeout(entry.timer);
      entry.timer = undefined;
      if (!entry.dirty) return;
      if (entry.serialized === undefined) cache.remove(key);
      else cache.set(key, entry.serialized);
      entry.dirty = false;
    };
    cachedStates.set(channel, entry);
  }
  return { channel, entry };
}

export function useCachedState(key, initialState, config = {}) {
  if (typeof key !== 'string' || !key) throw new TypeError('cache key must be a non-empty string');
  if (config.cacheNamespace !== undefined && typeof config.cacheNamespace !== 'string') {
    throw new TypeError('cache namespace must be a string');
  }
  const delay = config.cacheWriteDebounce ?? 0;
  if (!Number.isFinite(delay) || delay < 0 || delay > 2_147_483_647) {
    throw new TypeError('cacheWriteDebounce must be a non-negative finite timer interval');
  }
  const cache = React.useMemo(() => new Cache({ namespace: config.cacheNamespace ?? 'default' }), [config.cacheNamespace]);
  const { channel, entry } = cachedState(cache, key);
  const read = () => deserializeCachedValue(entry.serialized, initialState);
  const [state, setState] = React.useState(() => ({ channel, value: read() }));

  React.useEffect(() => {
    const subscriber = value => setState({ channel, value });
    entry.subscribers.add(subscriber);
    subscriber(read());
    return () => {
      entry.subscribers.delete(subscriber);
      if (!entry.subscribers.size) {
        // Persist pending updates before the command exits or switches cache keys.
        entry.flush();
        cachedStates.delete(channel);
      }
    };
  }, [entry, channel]);

  const update = React.useCallback(next => {
    const { entry } = cachedState(cache, key);
    const previous = deserializeCachedValue(entry.serialized, initialState);
    const value = typeof next === 'function' ? next(previous) : next;
    const serialized = serializeCachedValue(value);
    entry.serialized = serialized;
    entry.dirty = true;
    clearTimeout(entry.timer);
    if (delay && entry.subscribers.size) entry.timer = setTimeout(entry.flush, delay);
    else entry.flush();
    for (const subscriber of entry.subscribers) subscriber(value);
    if (!entry.subscribers.size) {
      cachedStates.delete(channel);
    }
  }, [cache, channel, key, initialState, delay]);
  return [state.channel === channel ? state.value : read(), update];
}

export function useLocalStorage(key, initialValue) {
  if (typeof key !== 'string' || !key) throw new TypeError('storage key must be a non-empty string');
  const [value, setStoredValue] = React.useState(initialValue);
  const [isLoading, setIsLoading] = React.useState(true);

  React.useEffect(() => {
    let active = true;
    setIsLoading(true);
    LocalStorage.getItem(key).then(stored => {
      if (!active) return;
      setStoredValue(deserializeCachedValue(stored, initialValue));
      setIsLoading(false);
    }).catch(() => { if (active) setIsLoading(false); });
    return () => { active = false; };
  }, [key]);

  const setValue = React.useCallback(async next => {
    const previous = value;
    const serialized = serializeCachedValue(next);
    setStoredValue(next);
    try {
      await LocalStorage.setItem(key, serialized);
    } catch (error) {
      setStoredValue(previous);
      await showFailureToast(error, { title: 'Failed to set value in local storage' });
    }
  }, [key, value]);
  const removeValue = React.useCallback(async () => {
    setStoredValue(undefined);
    try {
      await LocalStorage.removeItem(key);
    } catch (error) {
      await showFailureToast(error, { title: 'Failed to remove value from local storage' });
    }
  }, [key]);

  return { value, setValue, removeValue, isLoading };
}

export const FormValidation = Object.freeze({ Required: 'required' });

function validationError(rule, value) {
  if (typeof rule === 'function') return rule(value);
  if (rule !== FormValidation.Required) return undefined;
  if (value === undefined || value === null || typeof value === 'string' && !value.length
    || Array.isArray(value) && !value.length
    || value instanceof Date && !(value.getTime() > 0)) return 'The item is required';
  return undefined;
}

export function useForm({ onSubmit, initialValues = {}, validation = {} }) {
  if (typeof onSubmit !== 'function') throw new TypeError('useForm requires onSubmit');
  const [values, setValues] = React.useState(initialValues);
  // Keep the imperative surface current even when callers update it outside
  // React's act() boundary (the native form ref API permits that).
  const valuesRef = React.useRef(values);
  const [errors, setErrors] = React.useState({});
  const errorsRef = React.useRef(errors);
  const refs = React.useRef({});
  const latest = React.useRef({ onSubmit, validation, initialValues });
  latest.current = { onSubmit, validation, initialValues };

  const focus = React.useCallback(id => refs.current[id]?.focus(), []);
  const setValue = React.useCallback((id, next) => {
    const value = typeof next === 'function' ? next(valuesRef.current[id]) : next;
    const updated = { ...valuesRef.current, [id]: value };
    valuesRef.current = updated;
    setValues(updated);
  }, []);
  const setValidationError = React.useCallback((id, error) => {
    const updated = { ...errorsRef.current, [id]: error };
    errorsRef.current = updated;
    setErrors(updated);
  }, []);
  const handleSubmit = React.useCallback(async submitted => {
    const failures = {};
    for (const [id, rule] of Object.entries(latest.current.validation)) {
      const error = validationError(rule, submitted[id]);
      if (error) failures[id] = error;
    }
    if (Object.keys(failures).length) {
      errorsRef.current = failures;
      setErrors(failures);
      focus(Object.keys(failures)[0]);
      return false;
    }
    errorsRef.current = {};
    setErrors({});
    const result = await latest.current.onSubmit(submitted);
    return typeof result === 'boolean' ? result : true;
  }, [focus]);
  const reset = React.useCallback(next => {
    errorsRef.current = {};
    setErrors({});
    for (const [id, ref] of Object.entries(refs.current)) {
      if (!next || !Object.hasOwn(next, id)) ref?.reset();
    }
    // Raycast only updates the hook state when explicit values are supplied.
    // With no argument, reset() is a native/ref reset plus error clearing.
    if (next) {
      const values = { ...next };
      valuesRef.current = values;
      setValues(values);
    }
  }, []);
  const itemProps = new Proxy({}, {
    get(_, id) {
      if (typeof id !== 'string') return undefined;
      return {
        id, value: valuesRef.current[id] ?? null, error: errorsRef.current[id],
        ref: instance => { refs.current[id] = instance; },
        onChange: value => {
          if (errors[id] && !validationError(latest.current.validation[id], value)) {
            setValidationError(id, undefined);
          }
          setValue(id, value);
        },
        onBlur: event => {
          const error = validationError(latest.current.validation[id], event.target.value);
          if (error) setValidationError(id, error);
        },
      };
    },
  });
  return {
    handleSubmit, itemProps, setValidationError, setValue, focus, reset,
    get values() { return valuesRef.current; },
  };
}

// The function itself is deliberately not a dependency: Raycast treats it as constant.
export function usePromise(fn, args = [], options = {}) {
  if (typeof fn !== 'function') throw new TypeError('usePromise requires a function');
  if (!Array.isArray(args)) throw new TypeError('usePromise arguments must be an array');
  const { execute = true, abortable } = options;
  const latest = React.useRef({ fn, args, options });
  latest.current = { fn, args, options };
  const sequence = React.useRef(0);
  // @raycast/utils uses a 50-item default for usePromise when a paginated
  // loader does not report another page. Keep this in the shared hook so
  // useCachedPromise and useFetch inherit the same pagination contract.
  const paging = React.useRef({ load: undefined, page: 0, cursor: undefined, loading: false, hasMore: false, pageSize: 50 });
  const revalidationWaiters = React.useRef([]);
  const current = React.useRef({ data: undefined, error: undefined, isLoading: execute });
  const [state, setState] = React.useState(current.current);
  const [revision, setRevision] = React.useState(0);
  const update = React.useCallback(next => {
    current.current = { ...current.current, ...next };
    setState(current.current);
  }, []);
  const revalidate = React.useCallback(() => new Promise((resolve, reject) => {
    revalidationWaiters.current.push({ resolve, reject });
    setRevision(value => value + 1);
  }), []);
  const settleRevalidation = (error, value) => {
    const waiters = revalidationWaiters.current.splice(0);
    waiters.forEach(({ resolve, reject }) => error ? reject(error) : resolve(value));
  };
  const onLoadMore = React.useCallback(async () => {
    const page = paging.current;
    if (!page.load || !page.hasMore || page.loading) return;
    page.loading = true;
    const request = sequence.current;
    const { options: callbacks } = latest.current;
    try {
      const previous = current.current.data ?? [];
      const pagination = { page: page.page, lastItem: previous.at(-1), cursor: page.cursor };
      const result = await page.load(pagination);
      if (request !== sequence.current) return;
      if (!result || !Array.isArray(result.data)) {
        throw new TypeError('paginated usePromise must return { data, hasMore, cursor? }');
      }
      page.page++;
      page.cursor = result.cursor;
      page.hasMore = result.hasMore === true;
      if (page.hasMore) page.pageSize = result.data.length;
      const data = [...previous, ...result.data];
      update({ data, error: undefined, hasMore: result.hasMore });
      try {
        const callbackResult = callbacks.onData?.(result.data, pagination);
        Promise.resolve(callbackResult).catch(error => console.error('The onData callback failed', error));
      } catch (error) { console.error('The onData callback failed', error); }
    } catch (error) {
      if (request !== sequence.current || isAbortError(error)) return;
      const failure = error instanceof Error ? error : new Error(String(error));
      update({ error: failure });
      callbacks.onError?.(failure);
    } finally { page.loading = false; }
  }, [update]);

  React.useEffect(() => {
    if (!execute) {
      sequence.current++;
      paging.current = { load: undefined, page: 0, cursor: undefined, loading: false, hasMore: false, pageSize: 50 };
      abortable?.current?.abort();
      update({ isLoading: false, hasMore: false });
      return;
    }
    const request = ++sequence.current;
    paging.current = { load: undefined, page: 0, cursor: undefined, loading: false, hasMore: false, pageSize: 50 };
    abortable?.current?.abort();
    const controller = abortable ? new AbortController() : undefined;
    if (abortable) abortable.current = controller;
    const { fn: run, args: parameters, options: callbacks } = latest.current;
    update({ isLoading: true, hasMore: false });
    let active = true;
    Promise.resolve().then(() => {
      callbacks.onWillExecute?.(parameters);
      // Promise.all is a static method whose receiver is significant. Raycast
      // binds it so `usePromise(Promise.all, [promises])` works as expected.
      const invoke = run === Promise.all ? run.bind(Promise) : run;
      return invoke(...parameters);
    }).then(async data => {
      if (typeof data === 'function') {
      const pagination = { page: 0, lastItem: undefined, cursor: undefined };
      const result = await data(pagination);
      if (!result || !Array.isArray(result.data)) {
          throw new TypeError('paginated usePromise must return { data, hasMore, cursor? }');
        }
        if (active && request === sequence.current) {
          paging.current = { load: data, page: 1, cursor: result.cursor, loading: false,
            hasMore: result.hasMore === true, pageSize: result.hasMore === true ? result.data.length : 50 };
          update({ hasMore: result.hasMore === true });
        }
        return { data: result.data, pagination };
      }
      return data;
    }).then(result => {
      if (!active || request !== sequence.current) return;
      const data = result?.pagination ? result.data : result;
      update({ data, error: undefined, isLoading: false });
      settleRevalidation(undefined, data);
      try {
        const callbackResult = callbacks.onData?.(data, result?.pagination);
        Promise.resolve(callbackResult).catch(error => console.error('The onData callback failed', error));
      } catch (error) { console.error('The onData callback failed', error); }
    }).catch(error => {
      if (!active || request !== sequence.current || isAbortError(error)) return;
      const failure = error instanceof Error ? error : new Error(String(error));
      update({ data: undefined, error: failure, isLoading: false });
      settleRevalidation(failure);
      if (callbacks.onError) callbacks.onError(failure);
      else {
        console.error(failure);
        void showToast({ style: Toast.Style.Failure,
          title: callbacks.failureToastOptions?.title ?? 'Failed to load data',
          message: callbacks.failureToastOptions?.message ?? failure.message,
          primaryAction: callbacks.failureToastOptions?.primaryAction ?? { title: 'Retry', onAction: revalidate },
        }).catch(console.error);
      }
    });
    return () => {
      active = false;
      controller?.abort();
      if (abortable && abortable.current === controller) abortable.current = undefined;
    };
  }, [execute, revision, ...args]);

  const mutate = React.useCallback(async (asyncUpdate, mutationOptions = {}) => {
    const currentData = current.current.data;
    let before;
    if (mutationOptions.optimisticUpdate) {
      // Prevent an older request from overwriting the optimistic value.
      abortable?.current?.abort();
      if (typeof mutationOptions.rollbackOnError !== 'function' && mutationOptions.rollbackOnError !== false) {
        before = structuredClone(current.current.data);
      }
      update({ data: mutationOptions.optimisticUpdate(currentData) });
    }
    try {
      const result = await asyncUpdate;
      return result;
    } catch (error) {
      if (mutationOptions.optimisticUpdate && mutationOptions.rollbackOnError !== false) {
        const rollback = mutationOptions.rollbackOnError;
        update({ data: typeof rollback === 'function' ? rollback(current.current.data) : before });
      }
      throw error;
    } finally {
      if (mutationOptions.shouldRevalidateAfter !== false) {
        const pending = revalidate();
        if (shouldAwaitRevalidation()) await pending;
      }
    }
  }, [revalidate, update]);

  const pagination = paging.current.load ? {
    pageSize: paging.current.pageSize,
    hasMore: paging.current.hasMore,
    onLoadMore,
  } : undefined;
  return { ...state, pagination, revalidate, mutate };
}

function shouldAwaitRevalidation() {
  try {
    return environment.launchType === LaunchType.Background || environment.commandMode === 'menu-bar';
  } catch {
    return false;
  }
}

function isAbortError(error) {
  return error?.name === 'AbortError';
}

export function useCachedPromise(fn, args = [], options = {}) {
  if (!Array.isArray(args)) throw new TypeError('useCachedPromise arguments must be an array');
  const callsite = new Error().stack?.split('\n')[2] ?? String(fn);
  const command = environment.commandName ?? '';
  const constantFunction = React.useRef(fn);
  const key = hash([command, callsite, constantFunction.current, args]);
  const previous = React.useRef(undefined);
  const [data, setData] = useCachedState(key,
    options.keepPreviousData && previous.current !== undefined ? previous.current : options.initialData,
    { cacheNamespace: '@raycast/utils/useCachedPromise', cacheWriteDebounce: options.cacheWriteDebounce });
  previous.current = data;
  const activeKey = React.useRef(key);
  activeKey.current = key;
  const currentData = React.useRef(data);
  currentData.current = data;
  const result = usePromise(fn, args, {
    ...options,
    onData(data, pagination) {
      setData(pagination?.page > 0 ? previous => [...(previous ?? []), ...data] : data);
      options.onData?.(data, pagination);
    },
  });
  const mutate = React.useCallback(async (asyncUpdate, mutationOptions = {}) => {
    const before = currentData.current;
    if (mutationOptions.optimisticUpdate) setData(value => mutationOptions.optimisticUpdate(value));
    try {
      const value = await asyncUpdate;
      if (mutationOptions.shouldRevalidateAfter !== false && activeKey.current === key) {
        const pending = result.revalidate();
        if (shouldAwaitRevalidation()) await pending;
      }
      return value;
    } catch (error) {
      if (mutationOptions.optimisticUpdate && mutationOptions.rollbackOnError !== false) {
        const rollback = mutationOptions.rollbackOnError;
        setData(value => typeof rollback === 'function' ? rollback(value) : before);
      }
      throw error;
    }
  }, [key, setData, result.revalidate]);
  return { ...result, data, mutate };
}

export function useFetch(input, options = {}) {
  const paginated = typeof input === 'function';
  // Raycast resolves a paginated URL factory after render. This keeps a
  // user-thrown factory error in the hook lifecycle instead of crashing React.
  const [factoryState, setFactoryState] = React.useState(() => ({
    input: paginated ? undefined : input, error: undefined,
  }));
  const firstInput = paginated ? factoryState.input : input;
  const factoryError = paginated ? factoryState.error : undefined;
  const { parseResponse, mapResult, initialData, keepPreviousData, cacheWriteDebounce,
    execute, onData, onError, onWillExecute, failureToastOptions, ...init } = options;
  const callsite = new Error().stack?.split('\n')[2];
  React.useEffect(() => {
    // The official hook does not resolve a paginated URL while disabled. This
    // matters for factories with side effects and lets execute act as a true
    // request gate until the command is enabled.
    if (!paginated || execute === false) return undefined;
    let active = true;
    Promise.resolve().then(() => input({ page: 0, cursor: undefined, lastItem: undefined }))
      .then(value => { if (active) setFactoryState(previous => previous.input === value && !previous.error
        ? previous : { input: value, error: undefined }); })
      .catch(error => { if (active) setFactoryState(previous => previous.error?.name === error?.name &&
        previous.error?.message === error?.message && previous.input === undefined
        ? previous : { input: undefined, error }); });
    return () => { active = false; };
  }, [paginated, input, execute]);
  // Complex Fetch bodies are asynchronously encoded by hostFetch; use a deterministic
  // descriptor for hook identity so a Request/Blob created during render cannot throw
  // or trigger an endless refetch loop.
  const requestKey = (() => {
    try {
      if (paginated && firstInput === undefined) {
        return { pending: true, error: factoryError ? String(factoryError?.message ?? factoryError) : undefined };
      }
      return describeRequest(firstInput, init);
    }
    catch (error) {
      if (!/asynchronous request encoding/.test(String(error?.message))) throw error;
      const request = firstInput instanceof Request ? firstInput : undefined;
      const body = init.body ?? (request?.body ? '[request-body]' : undefined);
      const descriptor = body instanceof Blob ? { kind: 'blob', size: body.size, type: body.type }
        : body instanceof FormData ? { kind: 'form-data', entries: [...body.keys()] }
          : body?.getReader ? { kind: 'stream' } : body === '[request-body]' ? body : undefined;
      return { url: request?.url ?? String(firstInput), method: init.method ?? request?.method ?? 'GET',
        headers: [...new Headers(init.headers ?? request?.headers)], body: descriptor };
    }
  })();
  const complexRequest = requestKey?.body && (typeof requestKey.body === 'object' || requestKey.body === '[request-body]');
  const roughKey = hash([environment.commandName, callsite, requestKey, parseResponse, mapResult, paginated]);
  const [key, setKey] = React.useState(roughKey);
  const [requestReady, setRequestReady] = React.useState(!complexRequest &&
    (!paginated || firstInput !== undefined || factoryError));
  React.useEffect(() => {
    let active = true;
    if (paginated && firstInput === undefined) {
      setRequestReady(Boolean(factoryError));
      return () => { active = false; };
    }
    if (!complexRequest) {
      setKey(roughKey);
      setRequestReady(true);
      return () => { active = false; };
    }
    describeRequestAsync(firstInput, init).then(normalized => {
      if (!active) return;
      setKey(hash([environment.commandName, callsite, normalized, parseResponse, mapResult, paginated]));
      setRequestReady(true);
    }).catch(error => {
      if (!active) return;
      setRequestReady(false);
      options.onError?.(error);
    });
    return () => { active = false; };
  }, [firstInput, factoryError, init, complexRequest, roughKey, callsite, parseResponse, mapResult, paginated]);
  const previous = React.useRef(initialData);
  const [cached, setCached] = useCachedState(key, keepPreviousData ? previous.current : initialData,
    { cacheNamespace: '@raycast/utils/useFetch', cacheWriteDebounce });
  const [live, setLive] = React.useState(() => ({ key, data: cached }));
  const data = live.key === key ? live.data : cached;
  previous.current = data;
  const currentData = React.useRef(data);
  currentData.current = data;
  const activeKey = React.useRef(key);
  activeKey.current = key;
  const abortable = React.useRef();
  const firstPage = React.useRef();
  const latest = React.useRef();
  latest.current = { input, firstInput, factoryError, init, parseResponse, mapResult, onData };
  const result = usePromise(async () => {
    const config = latest.current;
    if (config.factoryError) throw config.factoryError;
    const signal = abortable.current.signal;
    async function load(page) {
      const url = page && page.page > 0 ? config.input(page) : config.firstInput;
      const userSignal = config.init.signal ?? (url instanceof Request ? url.signal : undefined);
      const response = await hostFetch(url, { ...config.init,
        signal: userSignal ? AbortSignal.any([signal, userSignal]) : signal });
      if (!response.ok) throw new Error(`HTTP ${response.status} ${response.statusText}`.trim());
      const parsed = config.parseResponse ? await config.parseResponse(response)
        : /\bjson\b/i.test(response.headers.get('content-type') ?? '') ? await response.json() : await response.text();
      const mapped = config.mapResult ? config.mapResult(parsed) : { data: parsed };
      if (!mapped || !Object.hasOwn(mapped, 'data')) throw new TypeError('useFetch mapResult must return { data }');
      if (page) {
        if (!Array.isArray(mapped.data)) throw new TypeError('paginated useFetch data must be an array');
        if (page.page === 0) firstPage.current = mapped.data;
        return { ...mapped, hasMore: !!mapped.hasMore };
      }
      return mapped.data;
    }
    return paginated ? load : load();
  }, [key], {
    execute: execute !== false && requestReady, abortable, onError, failureToastOptions,
    onWillExecute: () => onWillExecute?.([String(firstInput instanceof Request ? firstInput.url : firstInput), init]),
    onData(value, pagination) {
      const next = pagination?.page > 0 ? [...(currentData.current ?? []), ...value] : value;
      setLive({ key, data: next });
      if (!pagination || pagination.page === 0) setCached(paginated ? firstPage.current : value);
      latest.current.onData?.(value, pagination);
    },
  });
  const update = React.useCallback(value => {
    if (activeKey.current !== key) return;
    currentData.current = value;
    setLive({ key, data: value });
    setCached(paginated && Array.isArray(value) ? value.slice(0, firstPage.current?.length ?? value.length) : value);
  }, [key, setCached, paginated]);
  const mutate = React.useCallback(async (asyncUpdate, mutationOptions = {}) => {
    const before = currentData.current;
    if (mutationOptions.optimisticUpdate) update(mutationOptions.optimisticUpdate(before));
    try {
      const value = await asyncUpdate;
      if (mutationOptions.shouldRevalidateAfter !== false && activeKey.current === key) {
        const pending = result.revalidate();
        if (shouldAwaitRevalidation()) await pending;
      }
      return value;
    } catch (error) {
      if (mutationOptions.optimisticUpdate && mutationOptions.rollbackOnError !== false) {
        update(typeof mutationOptions.rollbackOnError === 'function'
          ? mutationOptions.rollbackOnError(currentData.current) : before);
      }
      throw error;
    }
  }, [key, update, result.revalidate]);
  return { ...result, data, mutate };
}

export function useSQL(databasePath, query, options = {}) {
  const result = usePromise((path, sql) => executeSQL(path, sql, { permissionPriming: options.permissionPriming }),
    [databasePath, query], {
      ...options,
      onError(error) {
        if (options.onError) options.onError(error);
        else if (error.code !== 'SQL_ACCESS_DENIED') {
          void showToast({ style: Toast.Style.Failure,
            title: options.failureToastOptions?.title ?? 'Failed to load data',
            message: options.failureToastOptions?.message ?? error.message,
            primaryAction: options.failureToastOptions?.primaryAction ?? { title: 'Retry', onAction: result.revalidate },
          }).catch(console.error);
        }
      },
    });
  const permissionView = result.error?.code === 'SQL_ACCESS_DENIED'
    ? React.createElement(Detail, {
      markdown: '# Database access required\n\n' + (options.permissionPriming ?? 'Allow XCast to read this database in System Settings → Privacy & Security → Full Disk Access.') +
        '\n\nAfter granting access, restart XCast if macOS requests it, then retry.',
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action.Open, { title: 'Open Full Disk Access Settings',
          target: 'x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles' }),
        React.createElement(Action, { title: 'Retry', onAction: result.revalidate })),
    }) : undefined;
  return { ...result, permissionView };
}

export async function showFailureToast(error, options = {}) {
  const message = error instanceof Error ? error.message : String(error);
  const logs = error instanceof Error ? error.stack ?? message : message;
  const copy = { title: 'Copy Logs', async onAction(toast) {
    await toast.hide();
    await Clipboard.copy(logs);
  } };
  return await showToast({ style: Toast.Style.Failure,
    title: options.title ?? 'Something went wrong', message: options.message ?? message,
    primaryAction: options.primaryAction ?? copy,
    ...(options.primaryAction ? { secondaryAction: copy } : {}),
  });
}

export function useAI(prompt, options = {}) {
  const { creativity, model, stream = true, execute = true } = options;
  const latest = React.useRef();
  latest.current = { prompt, options };
  const controller = React.useRef();
  const sequence = React.useRef(0);
  const [state, setState] = React.useState({ data: '', error: undefined, isLoading: execute });
  const cancel = React.useCallback(() => {
    sequence.current++;
    controller.current?.abort();
    controller.current = undefined;
  }, []);
  // Callbacks are deliberately read at invocation time, without retriggering a request.
  const revalidate = React.useCallback(async () => {
    // Match usePromise's execute:false contract: explicit revalidation is
    // disabled until the caller enables execution.
    if (latest.current?.options?.execute === false) return;
    cancel();
    const request = sequence.current;
    const abort = new AbortController();
    controller.current = abort;
    const { prompt: text, options: callbacks } = latest.current;
    const active = () => sequence.current === request && !abort.signal.aborted;
    setState({ data: '', error: undefined, isLoading: true });
    try {
      callbacks.onWillExecute?.([text, callbacks.creativity, callbacks.stream, callbacks.model]);
      const answer = AI.ask(text, { creativity: callbacks.creativity, model: callbacks.model, signal: abort.signal });
      if (callbacks.stream !== false) answer.on('data', chunk => {
        if (active()) setState(previous => ({ ...previous, data: previous.data + chunk }));
      });
      const data = await answer;
      if (!active()) return;
      setState({ data, error: undefined, isLoading: false });
      // A consumer callback failure must not turn a successful completion into an AI error.
      try {
        // Raycast's useAI task resolves to void; text is exposed through hook.data.
        const result = latest.current.options.onData?.(undefined);
        void Promise.resolve(result).catch(error => console.error(error));
      } catch (error) { console.error(error); }
    } catch (error) {
      if (!active()) return;
      const failure = error instanceof Error ? error : new Error(String(error));
      setState(previous => ({ ...previous, error: failure, isLoading: false }));
      try {
        const { onError, failureToastOptions } = latest.current.options;
        if (onError) await onError(failure);
        else if (environment.launchType !== LaunchType.Background) {
          await showFailureToast(failure, { title: 'Failed to fetch latest data',
            primaryAction: { title: 'Retry', async onAction(toast) {
              await toast.hide();
              await revalidate();
            } },
            ...failureToastOptions,
          });
        }
      } catch (error) { console.error(error); }
      return failure;
    } finally {
      if (controller.current === abort) controller.current = undefined;
    }
  }, [cancel]);
  React.useEffect(() => {
    if (execute) void revalidate();
    else {
      cancel();
      setState(previous => ({ ...previous, isLoading: false }));
    }
    return cancel;
  }, [prompt, creativity, model, stream, execute, cancel, revalidate]);
  return { ...state, revalidate };
}

// Exponential-decay frecency: ten-day half-life, 100 points per visit.
// Store the timestamp at which a score decays to 1, so sorting needs no timer.
const frecencyHalfLife = 10 * 24 * 60 * 60 * 1000;
function frecencyRanks(stored) {
  return Object.fromEntries(Object.entries(stored).flatMap(([key, value]) => {
    const rank = typeof value === 'number' ? value
      : value?.frecency > 0 ? value.lastVisited + frecencyHalfLife * Math.log2(value.frecency) : NaN;
    return Number.isFinite(rank) ? [[key, rank]] : [];
  }));
}

export function useFrecencySorting(data, options = {}) {
  const key = options.key ?? (item => item?.id);
  const itemKey = item => {
    const value = key(item);
    if (typeof value !== 'string') throw new TypeError('Specify a key function or give each item a string id');
    return value;
  };
  const [stored, setStored] = useCachedState(`raycast_frecency_${options.namespace}`, {});
  const ranks = frecencyRanks(stored);
  const keyed = (data ?? []).map(item => ({ item, key: itemKey(item) }));
  keyed.sort((a, b) => {
    const left = Object.hasOwn(ranks, a.key) ? ranks[a.key] : undefined;
    const right = Object.hasOwn(ranks, b.key) ? ranks[b.key] : undefined;
    if (left === undefined && right === undefined) return options.sortUnvisited?.(a.item, b.item) ?? 0;
    if (left === undefined) return 1;
    if (right === undefined) return -1;
    return right - left;
  });
  return {
    data: keyed.map(({ item }) => item),
    async visitItem(item) {
      const id = itemKey(item);
      setStored(previous => {
        const ranks = frecencyRanks(previous);
        const added = Date.now() + frecencyHalfLife * Math.log2(100);
        const old = Object.hasOwn(ranks, id) ? ranks[id] : undefined;
        // Log-space addition also avoids overflow for old or extreme stored ranks.
        const value = old === undefined ? added : Math.max(old, added)
          + frecencyHalfLife * Math.log2(1 + 2 ** (-Math.abs(old - added) / frecencyHalfLife));
        return { ...ranks, [id]: value };
      });
    },
    async resetRanking(item) {
      const id = itemKey(item);
      setStored(previous => {
        const ranks = frecencyRanks(previous);
        delete ranks[id];
        return ranks;
      });
    },
  };
}
