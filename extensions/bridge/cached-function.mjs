import { createHash } from 'node:crypto';
import { Cache } from './sdk.mjs';

// Typed, deterministic keys: JSON alone aliases undefined/null, dates/strings,
// maps/objects and sparse arrays. Reference indices also support cyclic args.
export function hash(value) {
  const seen = new Map();
  function encode(value) {
    if (value === null) return ['null'];
    const type = typeof value;
    if (type === 'function') return ['function', Function.prototype.toString.call(value)];
    if (type !== 'object') return [type, String(value), Object.is(value, -0) ? '-0' : ''];
    if (seen.has(value)) return ['ref', seen.get(value)];
    seen.set(value, seen.size);
    if (Buffer.isBuffer(value)) return ['buffer', value.toString('base64')];
    if (value instanceof Date) return ['date', value.toJSON()];
    if (value instanceof RegExp) return ['regexp', value.source, value.flags];
    if (value instanceof URL) return ['url', value.href];
    if (value instanceof URLSearchParams) return ['search-params', value.toString()];
    if (value instanceof Map) return ['map', [...value].map(([key, item]) => [encode(key), encode(item)])];
    if (value instanceof Set) return ['set', [...value].map(encode)];
    if (ArrayBuffer.isView(value)) return [value.constructor.name,
      Buffer.from(value.buffer, value.byteOffset, value.byteLength).toString('base64')];
    if (value instanceof ArrayBuffer) return ['array-buffer', Buffer.from(value).toString('base64')];
    return [Array.isArray(value) ? `array:${value.length}` : `object:${value.constructor?.name ?? ''}`,
      Object.keys(value).sort().map(key => [key, encode(value[key])])];
  }
  return createHash('sha256').update(JSON.stringify(encode(value))).digest('hex');
}

function replacer(key, value) {
  const original = this[key];
  if (original instanceof Date) return `__raycast_cached_date__${original.toISOString()}`;
  if (Buffer.isBuffer(original)) return `__raycast_cached_buffer__${original.toString('base64')}`;
  return value;
}

function reviver(_key, value) {
  if (typeof value === 'string' && value.startsWith('__raycast_cached_date__')) return new Date(value.slice('__raycast_cached_date__'.length));
  if (typeof value === 'string' && value.startsWith('__raycast_cached_buffer__')) return Buffer.from(value.slice('__raycast_cached_buffer__'.length), 'base64');
  return value;
}

export function withCache(fn, options = {}) {
  if (typeof fn !== 'function') throw new TypeError('withCache requires a function');
  const cache = new Cache({ namespace: `withCache:${hash(fn)}` });
  const wrapped = async (...args) => {
    const key = hash(args) + String(options.internal_cacheKeySuffix);
    const stored = cache.get(key);
    if (stored !== undefined) {
      const { data, timestamp } = JSON.parse(stored, reviver);
      const expired = options.maxAge && Date.now() - timestamp > options.maxAge;
      if (!expired && (!options.validate || options.validate(data))) return data;
    }
    const data = await fn(...args);
    cache.set(key, JSON.stringify({ data, timestamp: Date.now() }, replacer));
    return data;
  };
  wrapped.clearCache = () => cache.clear();
  return wrapped;
}
