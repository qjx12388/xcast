// Validation and normalization for Raycast AI tool entry points.  This module
// deliberately has no host access: the worker owns execution and the desktop
// host owns confirmation UI.
import { isSafeEntryName } from './manifest.mjs';

const MAX_TEXT = 1024 * 1024;

function isFileIcon(value) {
  return !!value && typeof value === 'object' && !Array.isArray(value)
    && typeof value.fileIcon === 'string';
}

export function normalizeToolInput(value) {
  if (value === undefined) return {};
  if (!value || typeof value !== 'object' || Array.isArray(value)) {
    throw new TypeError('tool input must be an object');
  }
  return value;
}

export function normalizeConfirmation(value) {
  if (value === undefined || value === null) return undefined;
  if (!value || typeof value !== 'object' || Array.isArray(value)) {
    throw new TypeError('tool confirmation must be an object');
  }
  const result = {};
  if (value.style !== undefined) {
    if (!['regular', 'destructive'].includes(value.style)) throw new TypeError('invalid tool confirmation style');
    result.style = value.style;
  }
  if (value.message !== undefined) {
    if (typeof value.message !== 'string' || value.message.length > 4096) throw new TypeError('invalid tool confirmation message');
    result.message = value.message;
  }
  if (value.info !== undefined) {
    if (!Array.isArray(value.info) || value.info.length > 32) throw new TypeError('invalid tool confirmation info');
    result.info = value.info.map(item => {
      if (!item || typeof item.name !== 'string' || item.name.length > 256 || (item.value !== undefined && typeof item.value !== 'string')) {
        throw new TypeError('invalid tool confirmation info item');
      }
      return { name: item.name, ...(item.value === undefined ? {} : { value: item.value }) };
    });
  }
  if (value.image !== undefined) {
    if (typeof value.image !== 'string' && !isFileIcon(value.image)) throw new TypeError('invalid tool confirmation image');
    result.image = value.image;
  }
  return result;
}

export function normalizeToolResult(value) {
  if (typeof value === 'string') {
    if (value.length > MAX_TEXT) throw new RangeError('tool result is too large');
    return value;
  }
  if (!value || typeof value !== 'object' || Array.isArray(value) || typeof value.text !== 'string') {
    throw new TypeError('tool result must be a string or { text, mimeType? }');
  }
  if (value.text.length > MAX_TEXT || (value.mimeType !== undefined && typeof value.mimeType !== 'string')) throw new TypeError('invalid tool result');
  return { text: value.text, ...(value.mimeType === undefined ? {} : { mimeType: value.mimeType }) };
}

export function normalizeMentionItems(value) {
  const items = Array.isArray(value)
    ? value
    : (value && typeof value === 'object' && Array.isArray(value.items) ? value.items : null);
  if (!items || items.length > 50) throw new TypeError('mention search must return at most 50 items');
  return items.map(item => {
    if (!item || typeof item !== 'object' || typeof item.title !== 'string' || item.title.length > 512) throw new TypeError('invalid mention item');
    if (item.uri === undefined && item.content === undefined) throw new TypeError('mention item requires uri or content');
    if (item.uri !== undefined && typeof item.uri !== 'string') throw new TypeError('mention uri must be a string');
    if (item.content !== undefined && typeof item.content !== 'string') throw new TypeError('mention content must be a string');
    return { title: item.title, ...(item.uri === undefined ? {} : { uri: item.uri }), ...(item.content === undefined ? {} : { content: item.content }),
      ...(item.description === undefined ? {} : (() => {
        if (typeof item.description !== 'string') throw new TypeError('mention description must be a string');
        return { description: item.description };
      })()), ...(item.icon === undefined ? {} : (() => {
        if (typeof item.icon !== 'string') throw new TypeError('mention icon must be a string');
        return { icon: item.icon };
      })()) };
  });
}

export function toolModuleName(name) {
  if (!isSafeEntryName(name)) throw new Error('invalid tool name');
  return name;
}

export function resolveConfirmation(requestId, pending, approved) {
  const entry = pending.get(requestId);
  if (!entry) throw new Error('unknown or expired tool confirmation');
  pending.delete(requestId);
  if (approved === true) entry.resolve();
  else entry.reject(new Error('tool confirmation cancelled'));
}

