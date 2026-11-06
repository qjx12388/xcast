import { createHash, randomUUID } from 'node:crypto';

let callHost;
export function configureHTTP(transport) { callHost = transport; }

// Keep wire requests smaller than the worker's JSON-lines input limit.
export function describeRequest(input, init = {}) {
  const request = input instanceof Request ? input : undefined;
  const url = new URL(request ? request.url : String(input));
  if (!['http:', 'https:'].includes(url.protocol) || url.username || url.password) {
    throw new TypeError('fetch requires an HTTP(S) URL without credentials');
  }
  url.hash = '';
  const method = String(init.method ?? request?.method ?? 'GET').toUpperCase();
  const headers = new Headers(init.headers ?? request?.headers);
  let body = init.body;
  if (body === undefined && request?.body) throw new TypeError('Request bodies require asynchronous request encoding');
  if (body instanceof URLSearchParams) {
    body = body.toString();
    if (!headers.has('content-type')) headers.set('content-type', 'application/x-www-form-urlencoded;charset=UTF-8');
  }
  let bytes;
  if (body !== undefined && body !== null) {
    if (typeof body === 'string') {
      bytes = Buffer.from(body);
      if (!headers.has('content-type')) headers.set('content-type', 'text/plain;charset=UTF-8');
    } else if (body instanceof ArrayBuffer) bytes = Buffer.from(body);
    else if (ArrayBuffer.isView(body)) bytes = Buffer.from(body.buffer, body.byteOffset, body.byteLength);
    else if (body instanceof Blob || body instanceof FormData || body?.getReader) {
      throw new TypeError('Blob, FormData and stream bodies require asynchronous request encoding');
    } else throw new TypeError('fetch body must be a string, URLSearchParams, ArrayBuffer or typed array');
    if (bytes.length > 256 * 1024) throw new RangeError('fetch request body exceeds 256 KiB');
    if (method === 'GET' || method === 'HEAD') throw new TypeError(`${method} requests cannot have a body`);
  }
  const redirect = init.redirect ?? request?.redirect ?? 'follow';
  if (!['follow', 'manual', 'error'].includes(redirect)) throw new TypeError('invalid fetch redirect mode');
  for (const option of ['dispatcher', 'agent']) if (init[option] !== undefined) throw new TypeError(`fetch ${option} is unavailable in the sandbox`);
  if (init.duplex !== undefined && init.duplex !== 'half') throw new TypeError('fetch duplex must be "half"');
  return { url: url.href, method, headers: [...headers], redirect,
    ...(bytes ? { body: bytes.toString('base64') } : {}) };
}

const MAX_REQUEST_BODY = 256 * 1024;

async function encodeBody(body, headers, signal) {
  if (body === undefined || body === null) return undefined;
  signal?.throwIfAborted();
  if (body instanceof URLSearchParams) {
    if (!headers.has('content-type')) headers.set('content-type', 'application/x-www-form-urlencoded;charset=UTF-8');
    return Buffer.from(body.toString());
  }
  if (typeof body === 'string') {
    if (!headers.has('content-type')) headers.set('content-type', 'text/plain;charset=UTF-8');
    return Buffer.from(body);
  }
  if (body instanceof ArrayBuffer) return Buffer.from(body);
  if (ArrayBuffer.isView(body)) return Buffer.from(body.buffer, body.byteOffset, body.byteLength);
  if (body instanceof Blob) {
    if (body.size > MAX_REQUEST_BODY) throw new RangeError('fetch request body exceeds 256 KiB');
    if (body.type && !headers.has('content-type')) headers.set('content-type', body.type);
    return Buffer.from(await body.arrayBuffer());
  }
  if (body instanceof FormData) {
    const entries = [];
    const canonical = [];
    for (const [name, value] of body.entries()) {
      signal?.throwIfAborted();
      if (value instanceof Blob && value.size > MAX_REQUEST_BODY) throw new RangeError('fetch request body exceeds 256 KiB');
      const nameText = String(name);
      if (value instanceof Blob) {
        const filename = typeof value.name === 'string' ? value.name.replace(/["\\\r\n]/g, '') : 'blob';
        const bytes = Buffer.from(await value.arrayBuffer());
        entries.push({ name: nameText, value: bytes, filename, type: value.type || 'application/octet-stream' });
        canonical.push(Buffer.from(`blob\0${nameText}\0${filename}\0${value.type}\0`), bytes);
      } else {
        const text = String(value);
        const bytes = Buffer.from(text);
        entries.push({ name: nameText, value: bytes });
        canonical.push(Buffer.from(`text\0${nameText}\0`), bytes);
      }
    }
    const digest = createHash('sha256').update(Buffer.concat(canonical)).digest('hex');
    let boundary = `----xcast-${digest.slice(0, 32)}`;
    let suffix = 0;
    while (entries.some(entry => entry.value.includes(boundary) || entry.name.includes(boundary)
      || entry.filename?.includes(boundary) || entry.type?.includes(boundary))) {
      boundary = `----xcast-${digest}-${++suffix}`;
    }
    headers.set('content-type', `multipart/form-data; boundary=${boundary}`);
    const chunks = [];
    let total = 0;
    const add = chunk => { total += chunk.length; if (total > MAX_REQUEST_BODY) throw new RangeError('fetch request body exceeds 256 KiB'); chunks.push(chunk); };
    const escapeHeader = value => String(value).replace(/["\\\r\n]/g, char => `%${char.charCodeAt(0).toString(16).toUpperCase().padStart(2, '0')}`);
    for (const entry of entries) {
      add(Buffer.from(`--${boundary}\r\nContent-Disposition: form-data; name="${escapeHeader(entry.name)}"`));
      if (entry.filename !== undefined) add(Buffer.from(`; filename="${escapeHeader(entry.filename)}"\r\nContent-Type: ${entry.type}\r\n\r\n`));
      else add(Buffer.from('\r\n\r\n'));
      add(entry.value); add(Buffer.from('\r\n'));
    }
    add(Buffer.from(`--${boundary}--\r\n`));
    return Buffer.concat(chunks);
  }
  if (body?.getReader) {
    const reader = body.getReader();
    const chunks = [];
    let total = 0;
    let abortHandler;
    try {
      const aborted = new Promise((_, reject) => {
        abortHandler = () => { void reader.cancel(signal.reason).catch(() => {}); reject(signal.reason ?? new DOMException('The operation was aborted', 'AbortError')); };
        signal?.addEventListener('abort', abortHandler, { once: true });
      });
      while (true) {
        signal?.throwIfAborted();
        const { done, value } = await Promise.race([reader.read(), aborted]);
        if (done) { signal?.throwIfAborted(); break; }
        signal?.throwIfAborted();
        const chunk = Buffer.from(value);
        total += chunk.length;
        if (total > MAX_REQUEST_BODY) throw new RangeError('fetch request body exceeds 256 KiB');
        chunks.push(chunk);
      }
    } finally { signal?.removeEventListener('abort', abortHandler); reader.releaseLock?.(); }
    return Buffer.concat(chunks);
  }
  throw new TypeError('fetch body must be a string, URLSearchParams, Blob, FormData, stream, ArrayBuffer or typed array');
}

export async function describeRequestAsync(input, init = {}) {
  const request = input instanceof Request ? input : undefined;
  const url = new URL(request ? request.url : String(input));
  if (!['http:', 'https:'].includes(url.protocol) || url.username || url.password) throw new TypeError('fetch requires an HTTP(S) URL without credentials');
  url.hash = '';
  const method = String(init.method ?? request?.method ?? 'GET').toUpperCase();
  const headers = new Headers(init.headers ?? request?.headers);
  const signal = init.signal ?? request?.signal;
  let body = init.body;
  if (body === undefined && request?.body && Number(request.headers.get('content-length')) > MAX_REQUEST_BODY) {
    throw new RangeError('fetch request body exceeds 256 KiB');
  }
  if (body === undefined && request?.body) body = request.clone().body;
  const bytes = await encodeBody(body, headers, signal);
  if (bytes?.length > MAX_REQUEST_BODY) throw new RangeError('fetch request body exceeds 256 KiB');
  if (bytes && (method === 'GET' || method === 'HEAD')) throw new TypeError(`${method} requests cannot have a body`);
  const redirect = init.redirect ?? request?.redirect ?? 'follow';
  if (!['follow', 'manual', 'error'].includes(redirect)) throw new TypeError('invalid fetch redirect mode');
  for (const option of ['dispatcher', 'agent']) if (init[option] !== undefined) throw new TypeError(`fetch ${option} is unavailable in the sandbox`);
  if (init.duplex !== undefined && init.duplex !== 'half') throw new TypeError('fetch duplex must be "half"');
  return { url: url.href, method, headers: [...headers], redirect, ...(bytes ? { body: bytes.toString('base64') } : {}) };
}

export async function hostFetch(input, init = {}, options = {}) {
  let payload;
  try { payload = describeRequest(input, init); }
  catch (error) {
    if (!/asynchronous request encoding/.test(String(error?.message))) throw error;
    payload = await describeRequestAsync(input, init);
  }
  const signal = init.signal ?? (input instanceof Request ? input.signal : undefined);
  signal?.throwIfAborted();
  const requestId = randomUUID();
  let abort;
  let streamController;
  const cancelled = new Promise((_, reject) => {
    abort = () => {
      const reason = signal.reason ?? new DOMException('The operation was aborted', 'AbortError');
      void callHost('http_cancel', { requestId }).catch(() => {});
      try { streamController?.error(reason); } catch {}
      reject(reason);
    };
    signal?.addEventListener('abort', abort, { once: true });
  });
  let keepAbortListener = false;
  try {
    if (options.stream === true) {
      keepAbortListener = true;
      let settled = false;
      let streamBodyEnabled = true;
      const streamResponse = new Promise((resolve, reject) => {
        const stream = new ReadableStream({
          start(value) { streamController = value; },
          cancel() { void callHost('http_cancel', { requestId }).catch(() => {}); },
        });
        const onChunk = chunk => {
          if (chunk?.kind === 'headers') {
            const noBody = [101, 204, 205, 304].includes(chunk.status) || payload.method === 'HEAD';
            streamBodyEnabled = !noBody;
            const response = new Response(noBody ? null : stream, { status: chunk.status, statusText: chunk.statusText, headers: chunk.headers });
            Object.defineProperties(response, { url: { value: chunk.url }, redirected: { value: chunk.url !== payload.url }, type: { value: 'basic' } });
            settled = true;
            resolve(response);
          } else if (chunk?.kind === 'data') {
            if (streamBodyEnabled) {
              try { streamController?.enqueue(Buffer.from(chunk.body, 'base64')); } catch {}
            }
          } else if (chunk?.kind === 'end') {
            try { streamController?.close(); } catch {}
            keepAbortListener = false;
            signal?.removeEventListener('abort', abort);
          }
        };
        const request = callHost('http_fetch', { ...payload, requestId, stream: true }, onChunk);
        // Test transports and older hosts may return the completed response
        // instead of invoking the chunk callback. Preserve that fallback while
        // keeping the native host path truly incremental.
        request.then(value => {
          if (settled || !value || typeof value !== 'object' || value.kind) return;
          const chunks = Array.isArray(value.bodyChunks) ? value.bodyChunks : [value.body ?? ''];
          const body = new ReadableStream({
            start(target) { for (const chunk of chunks) target.enqueue(Buffer.from(chunk, 'base64')); target.close(); },
          });
          const noBody = [101, 204, 205, 304].includes(value.status) || payload.method === 'HEAD';
          const response = new Response(noBody ? null : body, { status: value.status, statusText: value.statusText, headers: value.headers });
          Object.defineProperties(response, { url: { value: value.url }, redirected: { value: value.url !== payload.url }, type: { value: 'basic' } });
          settled = true; resolve(response);
        }).catch(error => {
          try { streamController?.error(error); } catch {}
          keepAbortListener = false;
          signal?.removeEventListener('abort', abort);
          if (!settled) reject(error);
        });
      });
      return await Promise.race([streamResponse, cancelled]);
    }
    const value = await Promise.race([callHost('http_fetch', { ...payload, requestId }), cancelled]);
    const responseBody = [101, 204, 205, 304].includes(value.status) || payload.method === 'HEAD' ? null
      : Array.isArray(value.bodyChunks)
        ? new ReadableStream({ start(controller) { for (const chunk of value.bodyChunks) controller.enqueue(Buffer.from(chunk, 'base64')); controller.close(); } })
        : Buffer.from(value.body ?? '', 'base64');
    const response = new Response(responseBody, {
      status: value.status, statusText: value.statusText, headers: value.headers,
    });
    Object.defineProperties(response, {
      url: { value: value.url }, redirected: { value: value.url !== payload.url }, type: { value: 'basic' },
    });
    return response;
  } finally { if (!keepAbortListener) signal?.removeEventListener('abort', abort); }
}
