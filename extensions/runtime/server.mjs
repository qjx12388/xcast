import http from 'node:http';
import { spawn } from 'node:child_process';
import { timingSafeEqual, randomUUID } from 'node:crypto';
import { mkdir, readFile, realpath } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';
import { readManifest } from '../bridge/manifest.mjs';

const MAX_BODY = 1024 * 1024;
const MAX_EVENTS = 512;
const MAX_EVENT_BYTES = 4 * MAX_BODY;
const MAX_SESSIONS = 16;
const TTL = 10 * 60 * 1000;
const INPUT_TYPES = new Set(['host_result', 'host_chunk', 'action', 'toast_action', 'link', 'metadata_link', 'pop', 'search', 'selection', 'load_more', 'dropdown', 'field', 'focus']);

export function oauthProviders(raw) {
  const providers = raw ?? [];
  const ids = new Set();
  const endpoint = value => {
    if (typeof value !== 'string' || value.length > 2048) return false;
    try {
      const url = new URL(value);
      return (url.protocol === 'https:' || (url.protocol === 'http:' && ['localhost', '127.0.0.1'].includes(url.hostname)))
        && !url.username && !url.password && !url.hash && !url.search;
    } catch { return false; }
  };
  if (!Array.isArray(providers) || providers.length > 8) throw new Error('invalid xcastOAuth');
  for (const p of providers) {
    if (!p || Object.keys(p).some(k => !['id', 'clientId', 'authorizationEndpoint', 'tokenEndpoint', 'revocationEndpoint', 'scopes', 'api'].includes(k))
      || typeof p.id !== 'string' || !p.id || p.id.length > 128 || /\p{Cc}/u.test(p.id) || ids.has(p.id)
      || typeof p.clientId !== 'string' || !p.clientId || p.clientId.length > 2048 || /\p{Cc}/u.test(p.clientId)
      || !endpoint(p.authorizationEndpoint) || !endpoint(p.tokenEndpoint)
      || (p.revocationEndpoint != null && !endpoint(p.revocationEndpoint))) throw new Error('invalid xcastOAuth provider');
    const scopes = p.scopes ?? [];
    const api = p.api ?? [];
    const path = value => typeof value === 'string' && value.length <= 2048 && value.startsWith('/')
      && !/[%\\?#]/.test(value) && !value.split('/').some(part => part === '.' || part === '..');
    if (!Array.isArray(scopes) || scopes.length > 32 || scopes.some(s => typeof s !== 'string' || !/^[\x21\x23-\x5b\x5d-\x7e]{1,256}$/.test(s))
      || !Array.isArray(api) || api.length > 16 || api.some(r => !r || Object.keys(r).some(k => !['origin','pathPrefix','methods'].includes(k))
        || !endpoint(r.origin) || new URL(r.origin).origin !== r.origin || !path(r.pathPrefix)
        || !Array.isArray(r.methods) || r.methods.length < 1 || r.methods.length > 7 || r.methods.some(m => !['GET','POST','PUT','PATCH','DELETE','HEAD','OPTIONS'].includes(m)))) throw new Error('invalid xcastOAuth API or scopes');
    ids.add(p.id);
  }
  return providers;
}

export async function createRuntime({ directory, token, worker = fileURLToPath(new URL('./worker.mjs', import.meta.url)), idleSessionTimeoutMs = TTL, sessionSweepIntervalMs = 30000, requestBodyTimeoutMs = 15000, toolTimeoutMs = 10000 }) {
  if (typeof token !== 'string' || Buffer.byteLength(token) < 32 || Buffer.byteLength(token) > 1024) throw new Error('runtime token must contain 32–1024 bytes');
  directory = await realpath(resolve(directory));
  const manifest = await readManifest(directory);
  const raw = JSON.parse(await readFile(resolve(directory, 'package.json'), 'utf8'));
  const permissions = raw.xcastPermissions ?? [];
  if (!Array.isArray(permissions) || permissions.length > 64 || permissions.some(p => typeof p !== 'string' || !/^[a-z][a-z0-9_.-]{0,63}$/.test(p))) throw new Error('invalid xcastPermissions');
  const extension = { id: manifest.name, title: manifest.title, commands: manifest.commands, tools: manifest.tools ?? [], permissions, oauth: oauthProviders(raw.xcastOAuth) };
  const sessions = new Map();
  const toolChildren = new Set();
  const bridge = await realpath(fileURLToPath(new URL('../bridge/', import.meta.url)));
  const runtime = await realpath(fileURLToPath(new URL('./', import.meta.url)));
  const sdk = await realpath(fileURLToPath(new URL('../sdk/', import.meta.url)));
  worker = await realpath(resolve(worker));
  const configuredDataDir = process.env.XCAST_EXTENSION_DATA_DIR?.trim() || undefined;
  const resolvedData = resolve(configuredDataDir ?? '/data');
  let data = resolvedData;
  try {
    data = await realpath(resolvedData);
  } catch (error) {
    if (error?.code !== 'ENOENT') throw error;
    if (configuredDataDir !== undefined) {
      await mkdir(resolvedData, { recursive: true });
      data = await realpath(resolvedData);
    }
  }
  function stop(session) {
    session.closed = true;
    if (!session.child.killed) session.child.kill('SIGKILL');
  }
  function emit(session, message, size) {
    if (session.events.length >= MAX_EVENTS || session.bytes + size > MAX_EVENT_BYTES) {
      session.overflow = true;
      stop(session);
      return;
    }
    session.bytes += size;
    session.events.push({ seq: ++session.seq, message, size });
  }
  function start(command, args) {
    const id = randomUUID();
    const child = spawn(process.execPath, ['--permission', `--allow-fs-read=${directory}`, `--allow-fs-read=${bridge}`, `--allow-fs-read=${runtime}`, `--allow-fs-read=${sdk}`, `--allow-fs-read=${data}`, `--allow-fs-write=${data}`, worker, directory], {
      env: { PATH: process.env.PATH ?? '/usr/bin:/bin', HOME: '/tmp', XCAST_EXTENSION_DATA_DIR: data },
      stdio: ['pipe', 'pipe', 'ignore'],
    });
    const session = { child, events: [], bytes: 0, seq: 0, ack: 0, closed: false, overflow: false, touched: Date.now(), pending: '' };
    sessions.set(id, session);
    child.on('error', () => stop(session));
    child.on('exit', () => { session.closed = true; });
    child.stdin.on('error', () => stop(session));
    child.stdout.setEncoding('utf8');
    child.stdout.on('data', chunk => {
      session.pending += chunk;
      if (Buffer.byteLength(session.pending) > MAX_BODY && !session.pending.includes('\n')) return stop(session);
      for (;;) {
        const end = session.pending.indexOf('\n');
        if (end < 0) break;
        const line = session.pending.slice(0, end);
        session.pending = session.pending.slice(end + 1);
        const size = Buffer.byteLength(line);
        if (size > MAX_BODY) return stop(session);
        let message;
        try { message = JSON.parse(line); } catch { return stop(session); }
        if (!message || typeof message !== 'object' || Array.isArray(message)) return stop(session);
        emit(session, message, size);
        if (session.overflow) return;
        if (message.type === 'ready') {
          child.stdin.write(`${JSON.stringify({ type: 'invoke', command, arguments: args ?? {}, request_id: 'initial' })}\n`);
        }
      }
    });
    return id;
  }
  function runTool(toolName, toolInput) {
    return new Promise(resolveTool => {
      const child = spawn(process.execPath, ['--permission', `--allow-fs-read=${directory}`, `--allow-fs-read=${bridge}`, `--allow-fs-read=${runtime}`, `--allow-fs-read=${sdk}`, `--allow-fs-read=${data}`, `--allow-fs-write=${data}`, worker, directory], {
        env: { PATH: process.env.PATH ?? '/usr/bin:/bin', HOME: '/tmp', XCAST_EXTENSION_DATA_DIR: data },
        stdio: ['pipe', 'pipe', 'ignore'],
      });
      toolChildren.add(child);
      let settled = false;
      let pending = '';
      const finish = (status, payload) => {
        if (settled) return;
        settled = true;
        clearTimeout(deadline);
        toolChildren.delete(child);
        if (!child.killed) child.kill('SIGKILL');
        resolveTool({ status, payload });
      };
      const deadline = setTimeout(() => finish(504, { ok: false, error: 'tool timed out' }), toolTimeoutMs);
      child.on('error', () => finish(502, { ok: false, error: 'tool worker failed to start' }));
      child.on('exit', () => finish(422, { ok: false, error: 'tool worker exited without a result' }));
      child.stdin.on('error', () => finish(422, { ok: false, error: 'tool worker input closed' }));
      child.stdout.setEncoding('utf8');
      child.stdout.on('data', chunk => {
        pending += chunk;
        if (Buffer.byteLength(pending) > MAX_BODY && !pending.includes('\n')) return finish(422, { ok: false, error: 'tool output line too large' });
        for (;;) {
          const end = pending.indexOf('\n');
          if (end < 0) break;
          const line = pending.slice(0, end);
          pending = pending.slice(end + 1);
          if (Buffer.byteLength(line) > MAX_BODY) return finish(422, { ok: false, error: 'tool output line too large' });
          let message;
          try { message = JSON.parse(line); } catch { return finish(422, { ok: false, error: 'invalid JSON from tool worker' }); }
          if (!message || typeof message !== 'object' || Array.isArray(message)) return finish(422, { ok: false, error: 'invalid message from tool worker' });
          if (message.type === 'ready') {
            child.stdin.write(`${JSON.stringify({ type: 'invoke_tool', request_id: 'tool-1', tool: toolName, input: toolInput })}\n`);
          } else if (message.type === 'host_call') {
            child.stdin.write(`${JSON.stringify({ type: 'host_result', call_id: message.call_id, ok: false, error: 'host capability denied in tool mode' })}\n`);
          } else if (message.type === 'tool_confirmation') {
            child.stdin.write(`${JSON.stringify({ type: 'tool_confirmation_result', request_id: message.request_id, approved: false })}\n`);
          } else if (message.type === 'result' && message.request_id === 'tool-1') {
            if (message.ok === true) return finish(200, { ok: true, value: message.value ?? null });
            return finish(422, { ok: false, error: String(message.error ?? 'tool failed') });
          }
        }
      });
    });
  }
  const timer = setInterval(() => {
    const now = Date.now();
    for (const [id, session] of sessions) if (now - session.touched > idleSessionTimeoutMs) { stop(session); sessions.delete(id); }
  }, sessionSweepIntervalMs);
  timer.unref();
  const server = http.createServer({ headersTimeout: 10000, requestTimeout: 30000, connectionsCheckingInterval: 1000 }, async (req, res) => {
    const reply = (status, value) => { res.writeHead(status, { 'content-type': 'application/json', 'cache-control': 'no-store', 'x-content-type-options': 'nosniff', ...(status === 408 || status === 413 ? { connection: 'close' } : {}) }); res.end(JSON.stringify(value)); };
    const given = Buffer.from(req.headers.authorization ?? '');
    const expected = Buffer.from(`Bearer ${token}`);
    if (given.length !== expected.length || !timingSafeEqual(given, expected)) return reply(401, { error: 'unauthorized' });
    let url;
    try { url = new URL(req.url, 'http://localhost'); } catch { return reply(400, { error: 'invalid URL' }); }
    const body = () => new Promise((resolveBody, rejectBody) => {
      let size = 0;
      const chunks = [];
      const fail = status => { cleanup(); req.on('error', () => {}); req.resume(); const error = new Error('invalid request'); error.status = status; rejectBody(error); };
      const onData = chunk => {
        size += chunk.length;
        if (size > MAX_BODY) return fail(413);
        chunks.push(chunk);
      };
      const onEnd = () => {
        cleanup();
        try {
          const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
          if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) throw new Error('object required');
          resolveBody(parsed);
        } catch (error) { rejectBody(error); }
      };
      const onError = error => { cleanup(); rejectBody(error); };
      const cleanup = () => { clearTimeout(deadline); req.off('data', onData); req.off('end', onEnd); req.off('error', onError); req.off('aborted', onAborted); };
      const onAborted = () => onError(new Error('request aborted'));
      const deadline = setTimeout(() => fail(408), requestBodyTimeoutMs);
      req.on('data', onData); req.on('end', onEnd); req.on('error', onError); req.on('aborted', onAborted);
    });
    try {
      if (req.method === 'GET' && url.pathname === '/v1/extensions') return reply(200, { extensions: [extension] });
      if (req.method === 'POST' && url.pathname === '/v1/sessions') {
        const input = await body();
        if (input.extensionId !== extension.id || !manifest.commands.some(c => c.name === input.command)) return reply(404, { error: 'unknown extension or command' });
        if (input.args !== undefined && (!input.args || typeof input.args !== 'object' || Array.isArray(input.args))) return reply(400, { error: 'args must be an object' });
        if (sessions.size + toolChildren.size >= MAX_SESSIONS) return reply(429, { error: 'session limit reached' });
        return reply(201, { id: start(input.command, input.args) });
      }
      if (req.method === 'POST' && url.pathname === '/v1/tools') {
        const input = await body();
        if (input.extensionId !== extension.id || typeof input.tool !== 'string' || !(manifest.tools ?? []).some(t => t.name === input.tool)) {
          return reply(404, { error: 'unknown extension or tool' });
        }
        if (input.input !== undefined && (!input.input || typeof input.input !== 'object' || Array.isArray(input.input))) {
          return reply(400, { error: 'tool input must be an object' });
        }
        if (sessions.size + toolChildren.size >= MAX_SESSIONS) return reply(429, { error: 'session limit reached' });
        const result = await runTool(input.tool, input.input ?? {});
        return reply(result.status, result.payload);
      }
      const match = /^\/v1\/sessions\/([0-9a-f-]{36})(?:\/(messages|events))?$/.exec(url.pathname);
      const session = match && sessions.get(match[1]);
      if (!session) return reply(404, { error: 'session not found' });
      session.touched = Date.now();
      if (req.method === 'DELETE' && !match[2]) { stop(session); sessions.delete(match[1]); return reply(200, { ok: true }); }
      if (req.method === 'POST' && match[2] === 'messages') {
        const input = await body();
        if (!INPUT_TYPES.has(input.type)) return reply(400, { error: 'invalid message type' });
        if (session.closed || session.child.stdin.destroyed) return reply(409, { error: 'session closed' });
        if (session.child.stdin.writableLength > MAX_BODY) { stop(session); return reply(429, { error: 'worker input queue full' }); }
        session.child.stdin.write(`${JSON.stringify(input)}\n`);
        return reply(200, { ok: true });
      }
      if (req.method === 'GET' && match[2] === 'events') {
        const rawAfter = url.searchParams.get('after') ?? '0';
        if (!/^(0|[1-9]\d*)$/.test(rawAfter) || !Number.isSafeInteger(Number(rawAfter))) return reply(400, { error: 'invalid event cursor' });
        const after = Number(rawAfter);
        if (after > session.seq) return reply(400, { error: 'cursor beyond latest event' });
        if (session.overflow || after < session.ack) return reply(410, { error: 'event buffer overflow' });
        // Acknowledged events are removed only after the client explicitly advances its cursor.
        while (session.events.length && session.events[0].seq <= after) session.bytes -= session.events.shift().size;
        session.ack = after;
        return reply(200, { events: session.events.map(({ seq, message }) => ({ seq, message })), closed: session.closed });
      }
      return reply(404, { error: 'not found' });
    } catch (error) { return error.status === 413 ? reply(413, { error: 'request too large' }) : error.status === 408 ? reply(408, { error: 'request timeout' }) : reply(400, { error: 'invalid request' }); }
  });
  server.maxConnections = 64;
  server.on('close', () => {
    clearInterval(timer);
    for (const session of sessions.values()) stop(session);
    sessions.clear();
    for (const child of toolChildren) if (!child.killed) child.kill('SIGKILL');
    toolChildren.clear();
  });
  return server;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const server = await createRuntime({ directory: process.env.XCAST_EXTENSION_DIR ?? '/app/extension', token: process.env.XCAST_RUNTIME_TOKEN });
  const port = Number(process.env.XCAST_RUNTIME_PORT ?? 8790);
  if (!Number.isInteger(port) || port < 1 || port > 65535) throw new Error('invalid runtime port');
  server.listen(port, process.env.XCAST_RUNTIME_BIND ?? '127.0.0.1');
}
