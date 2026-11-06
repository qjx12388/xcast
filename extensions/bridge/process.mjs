import React from './node_modules/react/index.js';

let callHost;
let cachedPromiseHook;
export function configureProcess(transport, hooks) {
  if (transport !== undefined) callHost = transport;
  if (hooks !== undefined && hooks.useCachedPromise !== undefined) cachedPromiseHook = hooks.useCachedPromise;
}

function parseCommand(command) {
  if (typeof command !== 'string' || !command.trim()) throw new TypeError('command must be a non-empty string');
  // Raycast's documented shorthand only requires escaping spaces. Keep backslashes
  // so paths such as /bin/foo\ bar remain one argument.
  const parts = [];
  let value = '', escaped = false;
  for (const ch of command.trim()) {
    if (escaped) { value += ch; escaped = false; }
    else if (ch === '\\') escaped = true;
    else if (/\s/.test(ch)) { if (value) { parts.push(value); value = ''; } }
    else value += ch;
  }
  if (escaped) value += '\\';
  if (value) parts.push(value);
  if (!parts.length) throw new TypeError('command must be a non-empty string');
  return parts;
}

function execOptions(options = {}) {
  if (!options || typeof options !== 'object' || Array.isArray(options)) throw new TypeError('options must be an object');
  const timeout = options.timeout === undefined ? 10000 : options.timeout;
  if (!Number.isFinite(timeout) || timeout < 0 || timeout > 120000) throw new RangeError('timeout must be between 0 and 120000 ms');
  if (options.shell !== undefined && typeof options.shell !== 'boolean' && typeof options.shell !== 'string') throw new TypeError('shell must be a boolean or string');
  const encoding = options.encoding ?? 'utf8';
  if (encoding !== 'buffer' && typeof encoding !== 'string') throw new TypeError('encoding must be a string or buffer');
  if (options.env !== undefined && (!options.env || typeof options.env !== 'object' || Array.isArray(options.env))) throw new TypeError('env must be an object');
  return { ...options, timeout, encoding, stripFinalNewline: options.stripFinalNewline !== false };
}

function runProcess(file, args, options = {}) {
  if (typeof file !== 'string' || !file) throw new TypeError('file must be a non-empty string');
  if (!Array.isArray(args) || args.some(arg => typeof arg !== 'string')) throw new TypeError('arguments must be an array of strings');
  const normalized = execOptions(options);
  const signal = normalized.signal;
  if (signal !== undefined && !(signal instanceof AbortSignal)) throw new TypeError('signal must be an AbortSignal');
  const payload = { file, arguments: args, ...normalized, ...(signal ? {} : {}) };
  delete payload.parseOutput; delete payload.onError; delete payload.onData; delete payload.onWillExecute;
  delete payload.failureToastOptions; delete payload.initialData; delete payload.cacheWriteDebounce; delete payload.keepPreviousData; delete payload.execute; delete payload.signal;
  return new Promise((resolve, reject) => {
    let settled = false;
    const finish = (fn, value) => { if (!settled) { settled = true; signal?.removeEventListener('abort', abort); fn(value); } };
    const abort = () => { void callHost?.('process_cancel', { processId }).catch(() => {}); finish(reject, signal.reason ?? new DOMException('The operation was aborted', 'AbortError')); };
    const processId = `${Date.now()}-${Math.random().toString(36).slice(2)}`;
    if (signal?.aborted) return abort();
    signal?.addEventListener('abort', abort, { once: true });
    Promise.resolve(callHost('process_exec', { processId, ...payload })).then(result => {
      if (signal?.aborted) return;
      const value = { ...result, stdout: decodeOutput(result.stdout, normalized.encoding), stderr: decodeOutput(result.stderr, normalized.encoding), command: result.command ?? [file, ...args].join(' '), options: normalized };
      finish(resolve, value);
    }, error => finish(reject, error instanceof Error ? error : new Error(String(error))));
  });
}

function outputParser(options, command) {
  return result => {
    if (options.parseOutput) return options.parseOutput(result);
    const parsed = result.stdout;
    if (result.exitCode !== 0 || result.error) {
      const error = result.error instanceof Error ? result.error : new Error(result.error ?? `Command failed with exit code ${result.exitCode}`);
      error.exitCode = result.exitCode; error.signal = result.signal; error.timedOut = result.timedOut;
      throw error;
    }
    return parsed;
  };
}

function decodeOutput(value, encoding) {
  if (!value || value.type !== 'Buffer' || !Array.isArray(value.data)) return value;
  const bytes = Buffer.from(value.data);
  return encoding === 'buffer' ? bytes : bytes.toString(encoding || 'utf8');
}

export function runAppleScript(script, argsOrOptions = [], maybeOptions = {}) {
  if (typeof script !== 'string' || !script.trim()) throw new TypeError('script must be a non-empty string');
  const args = Array.isArray(argsOrOptions) ? argsOrOptions : [];
  const options = Array.isArray(argsOrOptions) ? maybeOptions : argsOrOptions;
  if (!args.every(arg => typeof arg === 'string')) throw new TypeError('arguments must be an array of strings');
  const normalized = execOptions(options);
  const language = normalized.language ?? 'AppleScript';
  if (!['AppleScript', 'JavaScript'].includes(language)) throw new TypeError('language must be AppleScript or JavaScript');
  const signal = normalized.signal;
  return new Promise((resolve, reject) => {
    let active = true;
    const abort = () => { active = false; void callHost?.('process_cancel', { processId }).catch(() => {}); reject(signal.reason ?? new DOMException('The operation was aborted', 'AbortError')); };
    const processId = `${Date.now()}-${Math.random().toString(36).slice(2)}`;
    if (signal?.aborted) return abort();
    signal?.addEventListener('abort', abort, { once: true });
    callHost('apple_script', { processId, script, arguments: args, ...normalized, language, humanReadableOutput: normalized.humanReadableOutput !== false })
      .then(result => {
        if (!active) return;
        signal?.removeEventListener('abort', abort);
        try {
          const value = normalized.parseOutput ? normalized.parseOutput({ ...result, options: normalized }) : result.stdout;
          if (result.exitCode !== 0 || result.error) throw Object.assign(new Error(result.error ?? 'AppleScript failed'), { exitCode: result.exitCode, signal: result.signal, timedOut: result.timedOut });
          resolve(value);
        } catch (error) { reject(error); }
      }, error => { if (active) { signal?.removeEventListener('abort', abort); reject(error); } });
  });
}

export function runPowerShellScript(script, argsOrOptions = [], maybeOptions = {}) {
  if (process.platform === 'darwin') throw new Error('runPowerShellScript is unavailable on macOS; use runAppleScript instead');
  if (typeof script !== 'string' || !script.trim()) throw new TypeError('script must be a non-empty string');
  const args = Array.isArray(argsOrOptions) ? argsOrOptions : [];
  const options = Array.isArray(argsOrOptions) ? maybeOptions : argsOrOptions;
  if (!args.every(arg => typeof arg === 'string')) throw new TypeError('arguments must be an array of strings');
  return runProcess('pwsh', ['-NoLogo', '-NoProfile', '-NonInteractive', '-Command', script, '--', ...args], options).then(result => outputParser(options, 'pwsh')(result));
}

export function useExec(fileOrCommand, argsOrOptions = [], maybeOptions = {}) {
  if (cachedPromiseHook) {
    const options = Array.isArray(argsOrOptions) ? maybeOptions : argsOrOptions;
    const args = Array.isArray(argsOrOptions) ? argsOrOptions : [];
    const [program, argv] = Array.isArray(argsOrOptions) ? [fileOrCommand, args] : parseCommand(fileOrCommand);
    const abortable = React.useRef();
    const cacheOptions = { cwd: options.cwd, env: options.env, shell: options.shell, encoding: options.encoding, input: options.input, execute: options.execute };
    return cachedPromiseHook(async () => {
      const result = await runProcess(program, argv, { ...options, signal: abortable.current?.signal });
      return outputParser(options, `${program} ${argv.join(' ')}`)(result);
    }, [program, ...argv, JSON.stringify(cacheOptions)], { ...options, abortable });
  }
  const [state, setState] = React.useState({ data: maybeOptions.initialData, error: undefined, isLoading: maybeOptions.execute !== false });
  const [revision, setRevision] = React.useState(0);
  const latest = React.useRef({ fileOrCommand, argsOrOptions, maybeOptions });
  latest.current = { fileOrCommand, argsOrOptions, maybeOptions };
  const revalidate = React.useCallback(() => setRevision(value => value + 1), []);
  // Callers commonly pass fresh array literals on every render. Depend on a
  // value key instead of that array identity, otherwise a completed request
  // can continuously re-run itself after any state update.
  const invocationKey = JSON.stringify({
    fileOrCommand,
    argsOrOptions: Array.isArray(argsOrOptions) ? argsOrOptions : undefined,
    options: (() => { const value = Array.isArray(argsOrOptions) ? maybeOptions : argsOrOptions; return value && {
      cwd: value.cwd, env: value.env, shell: value.shell, encoding: value.encoding,
      input: value.input, timeout: value.timeout, execute: value.execute,
    }; })(),
  });
  React.useEffect(() => {
    const { fileOrCommand: file, argsOrOptions: args, maybeOptions: opts } = latest.current;
    const options = Array.isArray(args) ? opts : args;
    if (options.execute === false) { setState(s => ({ ...s, isLoading: false })); return; }
    const [program, argv] = Array.isArray(args) ? [file, args] : parseCommand(file);
    let active = true;
    options.onWillExecute?.(argv);
    setState(s => ({ ...s, isLoading: true }));
    runProcess(program, argv, options).then(result => {
      if (!active) return;
      const value = outputParser(options, `${program} ${argv.join(' ')}`)(result);
      setState({ data: value, error: undefined, isLoading: false }); options.onData?.(value);
    }).catch(error => { if (!active) return; setState(s => ({ ...s, error, isLoading: false })); options.onError?.(error); });
    return () => { active = false; };
  }, [invocationKey, revision]);
  const mutate = React.useCallback(async (update, options = {}) => {
    const previous = state.data;
    if (options.optimisticUpdate) setState(value => ({ ...value, data: options.optimisticUpdate(value.data) }));
    try { const result = await update; if (options.shouldRevalidateAfter !== false) revalidate(); return result; }
    catch (error) { if (options.optimisticUpdate && options.rollbackOnError !== false) setState(value => ({ ...value, data: typeof options.rollbackOnError === 'function' ? options.rollbackOnError(value.data) : previous })); throw error; }
  }, [revalidate, state.data]);
  return { ...state, revalidate, mutate };
}

export { runProcess };
