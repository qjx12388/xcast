const HOST = 'com.xcast.browser';
const AUTH_STORAGE_KEY = 'xcast_browser_auth';
const BLOCKED_STORAGE_KEY = 'xcast_blocked_websites';
const PROFILE_STORAGE_KEY = 'xcastProfileName';

let port;
let authenticated = false;
let pairingStatus = 'disconnected';
let lastPairingError = null;
let storedAuth = null;
let storedProfileName = '';
let hostBlockedWebsites = [];
let localBlockedWebsites = [];
let storageLoaded = false;
let pendingPairResolve = null;

function normalizeBlockedDomain(raw) {
  if (typeof raw !== 'string') return null;
  let value = raw.trim().toLowerCase();
  if (!value || value.length > 256 || /[\u0000-\u001f\u007f]/.test(value)) return null;
  const schemeIdx = value.indexOf('://');
  if (schemeIdx !== -1) {
    const scheme = value.slice(0, schemeIdx);
    if (scheme !== 'http' && scheme !== 'https') return null;
    value = value.slice(schemeIdx + 3);
  }
  value = value.split(/[/?#]/, 1)[0];
  if (!value || value.includes('@') || value.includes('\\') || /\s/.test(value)) return null;
  if (value.startsWith('[')) {
    const closeIdx = value.indexOf(']');
    if (closeIdx === -1) return null;
    const inner = value.slice(1, closeIdx);
    const tail = value.slice(closeIdx + 1);
    if (tail && !/^:\d+$/.test(tail)) return null;
    return inner || null;
  }
  const colonIdx = value.lastIndexOf(':');
  if (colonIdx !== -1) {
    const portStr = value.slice(colonIdx + 1);
    if (!/^\d+$/.test(portStr)) return null;
    value = value.slice(0, colonIdx);
  }
  if (value.startsWith('*.')) {
    value = value.slice(2);
    if (value.startsWith('.')) return null;
  } else if (value.startsWith('.')) {
    value = value.slice(1);
    if (value.startsWith('.')) return null;
  }
  if (value.endsWith('.')) {
    value = value.slice(0, -1);
    if (value.endsWith('.')) return null;
  }
  if (!value || value.length > 253 || value.includes('*') || value.includes('..')) return null;
  if (value !== 'localhost' && !value.includes('.')) return null;
  const labels = value.split('.');
  if (labels.some(label => !label || label.length > 63 || !/^[a-z0-9-]+$/.test(label) || label.startsWith('-') || label.endsWith('-'))) {
    return null;
  }
  return value;
}

function normalizeBlockedList(items) {
  if (!Array.isArray(items)) return [];
  const out = [];
  for (const item of items) {
    const norm = normalizeBlockedDomain(item);
    if (norm && !out.includes(norm)) out.push(norm);
  }
  return out;
}

function extractUrlHost(rawUrl) {
  if (typeof rawUrl !== 'string') return null;
  let value = rawUrl.trim();
  if (!value || /[\u0000-\u001f\u007f]/.test(value)) return null;
  while (/^view-source:/i.test(value)) {
    value = value.slice('view-source:'.length).trimStart();
  }
  if (typeof URL === 'function') {
    try {
      const parsed = new URL(value);
      let host = (parsed.hostname || '').toLowerCase().replace(/\.+$/, '');
      if (host.startsWith('[') && host.endsWith(']')) host = host.slice(1, -1);
      return host || null;
    } catch {
      return null;
    }
  }
  const schemeIdx = value.indexOf('://');
  if (schemeIdx === -1) return null;
  const rest = value.slice(schemeIdx + 3);
  const authority = rest.split(/[/?#]/, 1)[0];
  const atIdx = authority.lastIndexOf('@');
  const hostport = atIdx === -1 ? authority : authority.slice(atIdx + 1);
  if (!hostport) return null;
  let host = hostport;
  if (hostport.startsWith('[')) {
    const closeIdx = hostport.indexOf(']');
    if (closeIdx === -1) return null;
    host = hostport.slice(1, closeIdx);
  } else {
    const colonIdx = hostport.lastIndexOf(':');
    if (colonIdx !== -1 && /^\d+$/.test(hostport.slice(colonIdx + 1))) {
      host = hostport.slice(0, colonIdx);
    }
  }
  host = host.toLowerCase().replace(/\.+$/, '');
  return host || null;
}

function isUrlBlocked(rawUrl, blockedDomains) {
  if (!Array.isArray(blockedDomains) || blockedDomains.length === 0) return false;
  const host = extractUrlHost(rawUrl);
  if (!host) return false;
  for (const entry of blockedDomains) {
    const domain = normalizeBlockedDomain(entry);
    if (!domain) continue;
    if (host === domain) return true;
    if (!domain.includes(':') && host.length > domain.length + 1 && host.endsWith('.' + domain)) {
      return true;
    }
  }
  return false;
}

function effectiveBlockedWebsites(extraBlocked) {
  const merged = [];
  for (const list of [localBlockedWebsites, hostBlockedWebsites, Array.isArray(extraBlocked) ? extraBlocked : []]) {
    for (const item of list) {
      const norm = normalizeBlockedDomain(item);
      if (norm && !merged.includes(norm)) merged.push(norm);
    }
  }
  return merged;
}

function assertTabNotBlocked(tab, blocked) {
  if (!blocked || blocked.length === 0) return;
  if (typeof tab?.url !== 'string' || !tab.url.trim()) {
    throw new Error('cannot verify tab URL against blocked websites');
  }
  if (isUrlBlocked(tab.url, blocked) || (typeof tab.pendingUrl === 'string' && isUrlBlocked(tab.pendingUrl, blocked))) {
    throw new Error('access to blocked website is denied');
  }
}

function normalizeProfileName(raw) {
  if (typeof raw !== 'string') return '';
  return raw.replace(/[\u0000-\u001f\u007f]/g, '').replace(/\s+/g, ' ').trim().slice(0, 64);
}

async function loadStoredState() {
  if (storageLoaded) return;
  storageLoaded = true;
  if (!chrome.storage?.local?.get) return;
  try {
    const data = await chrome.storage.local.get([
      AUTH_STORAGE_KEY,
      BLOCKED_STORAGE_KEY,
      PROFILE_STORAGE_KEY,
    ]);
    if (data?.[AUTH_STORAGE_KEY] && typeof data[AUTH_STORAGE_KEY].token === 'string') {
      storedAuth = data[AUTH_STORAGE_KEY];
    }
    if (Array.isArray(data?.[BLOCKED_STORAGE_KEY])) {
      localBlockedWebsites = normalizeBlockedList(data[BLOCKED_STORAGE_KEY]);
    }
    if (typeof data?.[PROFILE_STORAGE_KEY] === 'string') {
      storedProfileName = normalizeProfileName(data[PROFILE_STORAGE_KEY]);
    }
  } catch {
    // Storage unavailable in minimal environment; keep in-memory state.
  }
}

async function saveProfileName(raw) {
  storedProfileName = normalizeProfileName(raw);
  if (!chrome.storage?.local) return storedProfileName;
  try {
    if (storedProfileName) {
      await chrome.storage.local.set({ [PROFILE_STORAGE_KEY]: storedProfileName });
    } else if (chrome.storage.local.remove) {
      await chrome.storage.local.remove(PROFILE_STORAGE_KEY);
    }
  } catch {
    // Ignore storage write errors in non-persistent environments.
  }
  return storedProfileName;
}

async function saveStoredAuth(auth) {
  storedAuth = auth;
  if (!chrome.storage?.local) return;
  try {
    if (auth) {
      await chrome.storage.local.set({ [AUTH_STORAGE_KEY]: auth });
    } else if (chrome.storage.local.remove) {
      await chrome.storage.local.remove(AUTH_STORAGE_KEY);
    }
  } catch {
    // Ignore storage write errors in non-persistent environments.
  }
}

async function saveLocalBlockedWebsites(list) {
  localBlockedWebsites = normalizeBlockedList(list);
  if (!chrome.storage?.local?.set) return localBlockedWebsites;
  try {
    await chrome.storage.local.set({ [BLOCKED_STORAGE_KEY]: localBlockedWebsites });
  } catch {
    // Ignore storage write errors in non-persistent environments.
  }
  return localBlockedWebsites;
}

function sendPairCode(code, label = 'Chrome', profile = storedProfileName) {
  const trimmed = String(code ?? '').trim();
  if (!/^\d{6}$/.test(trimmed)) {
    return Promise.resolve({ ok: false, error: 'pairing code must be 6 digits' });
  }
  const normalizedProfile = normalizeProfileName(profile);
  if (!port) connect();
  return new Promise(resolve => {
    pendingPairResolve = resolve;
    port.postMessage({
      type: 'pair',
      code: trimmed,
      label,
      ...(normalizedProfile ? { profile: normalizedProfile } : {}),
    });
  });
}

async function unpairClient() {
  authenticated = false;
  pairingStatus = 'unpaired';
  lastPairingError = null;
  await saveStoredAuth(null);
  if (port?.disconnect) {
    try { port.disconnect(); } catch {}
  }
  port = undefined;
  connect();
  return { ok: true };
}

function connect() {
  const connection = chrome.runtime.connectNative(HOST);
  port = connection;
  authenticated = false;
  pairingStatus = 'unpaired';

  connection.onMessage.addListener(async request => {
    if (!request || typeof request !== 'object') return;
    try {
      if (request.type === 'auth_required') {
        authenticated = false;
        if (!storageLoaded) await loadStoredState();
        if (port !== connection) return;
        if (storedAuth?.token) {
          pairingStatus = 'authenticating';
          connection.postMessage({
            type: 'auth',
            token: storedAuth.token,
            label: storedAuth.label || 'Chrome',
            ...(storedProfileName ? { profile: storedProfileName } : {}),
          });
        } else {
          pairingStatus = 'unpaired';
        }
        return;
      }

      if (request.type === 'auth_result') {
        if (request.ok === true) {
          authenticated = true;
          pairingStatus = 'paired';
          lastPairingError = null;
          if (Array.isArray(request.blockedWebsites)) {
            hostBlockedWebsites = normalizeBlockedList(request.blockedWebsites);
          }
        } else {
          authenticated = false;
          pairingStatus = 'unpaired';
          lastPairingError = String(request.error || 'Authentication failed');
          await saveStoredAuth(null);
        }
        return;
      }

      if (request.type === 'pair_result') {
        if (request.ok === true && typeof request.token === 'string' && request.token.length >= 16) {
          await saveStoredAuth({
            clientId: String(request.clientId || ''),
            token: request.token,
            label: String(request.label || 'Chrome'),
          });
          authenticated = true;
          pairingStatus = 'paired';
          lastPairingError = null;
          if (Array.isArray(request.blockedWebsites)) {
            hostBlockedWebsites = normalizeBlockedList(request.blockedWebsites);
          }
        } else {
          authenticated = false;
          pairingStatus = request.lockedOut ? 'locked_out' : 'unpaired';
          lastPairingError = String(request.error || 'Pairing failed');
        }
        if (pendingPairResolve) {
          const resolve = pendingPairResolve;
          pendingPairResolve = null;
          resolve({
            ok: request.ok === true,
            error: request.error ?? null,
            lockedOut: Boolean(request.lockedOut),
            attemptsRemaining: request.attemptsRemaining ?? null,
          });
        }
        return;
      }

      if (!authenticated) {
        if (port === connection && request.id !== undefined) {
          connection.postMessage({ id: request.id, ok: false, error: 'browser extension is not paired' });
        }
        return;
      }

      if (!storageLoaded) await loadStoredState();
      if (Array.isArray(request.blockedWebsites)) {
        hostBlockedWebsites = normalizeBlockedList(request.blockedWebsites);
      }
      const blocked = effectiveBlockedWebsites(request.blockedWebsites);

      let value;
      let tabUrl;
      if (request.method === 'sync_blocked_websites') {
        hostBlockedWebsites = normalizeBlockedList(request.options?.blockedWebsites ?? request.blockedWebsites);
        value = { count: hostBlockedWebsites.length };
      } else if (request.method === 'get_tabs') {
        value = await getTabs(blocked);
      } else if (request.method === 'get_content') {
        const result = await getContentWithMeta(request.options ?? {}, blocked);
        value = result.value;
        tabUrl = result.tabUrl;
      } else if (request.method === 'get_content_batch') {
        const result = await getContentBatchWithMeta(request.options ?? {}, blocked);
        value = result.value;
        tabUrl = result.tabUrl;
      } else if (request.method === 'close_tab') {
        value = await closeTab(request.options ?? {});
      } else if (request.method === 'open_tab') {
        value = await openTab(request.options ?? {}, blocked);
      } else if (request.method === 'focus_tab') {
        value = await focusTab(request.options ?? {});
      } else if (request.method === 'search_history') {
        value = await searchHistory(request.options ?? {}, blocked);
      } else if (request.method === 'search_bookmarks') {
        value = await searchBookmarks(request.options ?? {}, blocked);
      } else {
        throw new Error('unsupported browser request');
      }
      if (port === connection) {
        connection.postMessage({
          id: request.id,
          ok: true,
          value,
          ...(typeof tabUrl === 'string' ? { tabUrl } : {}),
        });
      }
    } catch (error) {
      if (port === connection && request.id !== undefined) {
        connection.postMessage({ id: request.id, ok: false, error: String(error?.message ?? error) });
      }
    }
  });

  connection.onDisconnect.addListener(() => {
    if (port !== connection) return;
    port = undefined;
    authenticated = false;
    pairingStatus = 'disconnected';
    if (pendingPairResolve) {
      const resolve = pendingPairResolve;
      pendingPairResolve = null;
      resolve({ ok: false, error: 'Disconnected from XCast host' });
    }
    setTimeout(connect, 1500);
  });
}

async function getTabs(blocked = effectiveBlockedWebsites()) {
  const tabs = await chrome.tabs.query({});
  return tabs
    .filter(tab => Number.isInteger(tab.id) && typeof tab.url === 'string')
    .filter(tab => !isUrlBlocked(tab.url, blocked)
      && !(typeof tab.pendingUrl === 'string' && isUrlBlocked(tab.pendingUrl, blocked)))
    .map(tab => ({
      id: tab.id,
      url: tab.url,
      active: tab.active,
      ...(tab.title === undefined ? {} : { title: tab.title }),
      ...(tab.favIconUrl === undefined ? {} : { favicon: tab.favIconUrl }),
    }));
}

function validateContent(options) {
  if (!options || typeof options !== 'object' || Array.isArray(options)) throw new TypeError('invalid content options');
  if (!['html', 'text', 'markdown'].includes(options.format ?? 'html')) throw new TypeError('invalid content format');
  if (options.cssSelector !== undefined && typeof options.cssSelector !== 'string') {
    throw new TypeError('cssSelector requires a string');
  }
  if (options.tabId !== undefined && (!Number.isSafeInteger(options.tabId) || options.tabId < 0)) {
    throw new TypeError('tabId must be a nonnegative integer');
  }
}

async function getContentWithMeta(options, blocked = effectiveBlockedWebsites()) {
  validateContent(options);
  const tab = options.tabId === undefined
    ? (await chrome.tabs.query({ active: true, lastFocusedWindow: true }))[0]
    : await chrome.tabs.get(options.tabId);
  if (!Number.isSafeInteger(tab?.id) || tab.id < 0) throw new Error('no active browser tab');
  assertTabNotBlocked(tab, blocked);
  const value = (await extractContent(tab.id, [options]))[0];
  return { value, tabUrl: typeof tab.url === 'string' ? tab.url : undefined };
}

async function getContent(options, blocked = effectiveBlockedWebsites()) {
  return (await getContentWithMeta(options, blocked)).value;
}

async function getContentBatchWithMeta(options, blocked = effectiveBlockedWebsites()) {
  if (!options || !Array.isArray(options.requests) || options.requests.length === 0 || options.requests.length > 128) {
    throw new TypeError('invalid content requests');
  }
  for (const request of options.requests) {
    validateContent(request);
    if (request.tabId !== undefined) throw new TypeError('batch requests cannot specify tabId');
  }
  const tab = (await chrome.tabs.query({ active: true, lastFocusedWindow: true }))[0];
  if (!Number.isSafeInteger(tab?.id) || tab.id < 0) throw new Error('no active browser tab');
  assertTabNotBlocked(tab, blocked);
  const value = await extractContent(tab.id, options.requests, 40000);
  return { value, tabUrl: typeof tab.url === 'string' ? tab.url : undefined };
}

async function getContentBatch(options, blocked = effectiveBlockedWebsites()) {
  return (await getContentBatchWithMeta(options, blocked)).value;
}

async function extractContent(tabId, requests, limit) {
  const [{ result }] = await chrome.scripting.executeScript({
    target: { tabId },
    func: (requests, limit) => {
      // Resolve every selector first so a malformed selector cannot yield a partial preview.
      const elements = requests.map(({ cssSelector }) => cssSelector ? document.querySelector(cssSelector) : document.documentElement);
      const render = node => {
        if (node.nodeType === Node.TEXT_NODE) return node.textContent.replace(/\s+/g, ' ');
        if (node.nodeType !== Node.ELEMENT_NODE || ['SCRIPT', 'STYLE', 'NAV', 'FOOTER'].includes(node.tagName)) return '';
        const body = [...node.childNodes].map(render).join('');
        if (/^H[1-6]$/.test(node.tagName)) return `\n${'#'.repeat(Number(node.tagName[1]))} ${body.trim()}\n\n`;
        if (node.tagName === 'P') return `\n${body.trim()}\n\n`;
        if (node.tagName === 'LI') return `\n- ${body.trim()}`;
        if (node.tagName === 'A' && node.href) return `[${body.trim()}](${node.href})`;
        if (node.tagName === 'CODE') return `\`${body}\``;
        if (node.tagName === 'STRONG' || node.tagName === 'B') return `**${body}**`;
        if (node.tagName === 'EM' || node.tagName === 'I') return `*${body}*`;
        if (node.tagName === 'BR') return '\n';
        return body;
      };
      let size = 0;
      return requests.map(({ cssSelector, format }, index) => {
        const element = elements[index];
        if (!element) return '';
        const value = format === 'html' ? element.outerHTML
          : format === 'text' ? (cssSelector ? element : document.body)?.innerText ?? ''
          : render(cssSelector ? element : (document.querySelector('article, main, [role="main"]') ?? document.body)).trim();
        if (limit !== null) {
          size += new TextEncoder().encode(value).length;
          if (size > limit) throw new Error('browser content exceeds 40000 bytes');
        }
        return value;
      });
    },
    args: [requests.map(options => ({ cssSelector: options.cssSelector ?? null, format: options.format ?? 'html' })), limit ?? null],
  });
  if (!Array.isArray(result) || result.length !== requests.length || result.some(value => typeof value !== 'string')) {
    throw new Error('invalid browser content response');
  }
  return result;
}

async function closeTab(options) {
  if (!options || typeof options !== 'object' || Array.isArray(options)) {
    throw new TypeError('invalid close_tab options');
  }
  if (!Number.isSafeInteger(options.tabId) || options.tabId < 0) {
    throw new TypeError('tabId must be a nonnegative integer');
  }
  await chrome.tabs.remove(options.tabId);
  return { closed: true, tabId: options.tabId };
}

async function openTab(options, blocked = effectiveBlockedWebsites()) {
  if (typeof options?.url !== 'string' || !options.url.trim() || options.url.length > 2048) {
    throw new Error('open_tab requires an HTTP(S) URL up to 2048 characters');
  }
  let parsed;
  try {
    parsed = new URL(options.url.trim());
  } catch {
    throw new Error('open_tab received an invalid URL');
  }
  if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
    throw new Error('open_tab only allows http:// or https:// URLs');
  }
  if (isUrlBlocked(parsed.toString(), blocked)) {
    throw new Error('access to blocked website is denied');
  }
  const active = options.active === undefined ? true : Boolean(options.active);
  const tab = await chrome.tabs.create({ url: parsed.toString(), active });
  return {
    tabId: tab?.id ?? null,
    url: tab?.url ?? parsed.toString(),
    title: tab?.title ?? '',
  };
}

async function focusTab(options) {
  if (!Number.isSafeInteger(options?.tabId) || options.tabId < 0) {
    throw new Error('focus_tab requires a valid integer tabId');
  }
  const tab = await chrome.tabs.get(options.tabId);
  await chrome.tabs.update(options.tabId, { active: true });
  if (Number.isSafeInteger(tab?.windowId) && tab.windowId >= 0 && chrome.windows?.update) {
    await chrome.windows.update(tab.windowId, { focused: true });
  }
  return { focused: true, tabId: options.tabId };
}

async function ensureOptionalPermission(permission) {
  if (chrome.permissions?.contains) {
    const granted = await chrome.permissions.contains({ permissions: [permission] });
    if (!granted) {
      throw new Error(`Optional Chrome permission "${permission}" is not granted`);
    }
  }
  if (!chrome[permission]?.search) {
    throw new Error(`Optional Chrome permission "${permission}" is not available`);
  }
}

function capText(value, maxChars = 240) {
  const s = typeof value === 'string' ? value.trim() : '';
  return s.length <= maxChars ? s : s.slice(0, maxChars);
}

async function searchHistory(options, blocked = effectiveBlockedWebsites()) {
  await ensureOptionalPermission('history');
  const text = typeof options?.text === 'string' ? options.text.trim() : '';
  if (text.length > 512) {
    throw new Error('search_history query exceeds 512 characters');
  }
  const rawMax = options?.maxResults;
  const maxResults = Number.isInteger(rawMax) ? Math.min(Math.max(rawMax, 1), 50) : 20;
  const query = { text, maxResults };
  if (Number.isFinite(options?.startTime) && options.startTime >= 0) {
    query.startTime = options.startTime;
  }
  const items = await chrome.history.search(query);
  const out = items
    .filter(item => typeof item.url === 'string' && !isUrlBlocked(item.url, blocked))
    .slice(0, maxResults)
    .map(item => ({
      url: capText(item.url, 512),
      title: capText(item.title, 240),
      lastVisitTime: item.lastVisitTime ?? null,
      visitCount: item.visitCount ?? 0,
    }));
  if (new TextEncoder().encode(JSON.stringify(out)).length > 40_000) {
    throw new Error('search_history response exceeds 40000 bytes');
  }
  return out;
}

async function searchBookmarks(options, blocked = effectiveBlockedWebsites()) {
  await ensureOptionalPermission('bookmarks');
  const query = typeof options?.query === 'string' ? options.query.trim() : '';
  if (!query || query.length > 512) {
    throw new Error('search_bookmarks requires a query between 1 and 512 characters');
  }
  const rawMax = options?.maxResults;
  const maxResults = Number.isInteger(rawMax) ? Math.min(Math.max(rawMax, 1), 50) : 20;
  const items = await chrome.bookmarks.search(query);
  const out = items
    .filter(item => typeof item.url === 'string' && item.url.length > 0 && !isUrlBlocked(item.url, blocked))
    .slice(0, maxResults)
    .map(item => ({
      id: capText(item.id, 64),
      title: capText(item.title, 240),
      url: capText(item.url, 512),
      dateAdded: item.dateAdded ?? null,
    }));
  if (new TextEncoder().encode(JSON.stringify(out)).length > 40_000) {
    throw new Error('search_bookmarks response exceeds 40000 bytes');
  }
  return out;
}

if (chrome.runtime?.onMessage?.addListener) {
  chrome.runtime.onMessage.addListener((message, _sender, sendResponse) => {
    if (!message || typeof message !== 'object') return false;
    (async () => {
      if (!storageLoaded) await loadStoredState();
      if (message.type === 'xcast_get_status') {
        return {
          authenticated,
          pairingStatus,
          lastPairingError,
          clientId: storedAuth?.clientId ?? null,
          profileName: storedProfileName,
          localBlockedWebsites,
          hostBlockedWebsites,
        };
      }
      if (message.type === 'xcast_pair') {
        if (typeof message.profile === 'string') {
          await saveProfileName(message.profile);
        }
        return sendPairCode(message.code, message.label || 'Chrome', storedProfileName);
      }
      if (message.type === 'xcast_set_profile_name') {
        const saved = await saveProfileName(message.profileName ?? '');
        return { ok: true, profileName: saved };
      }
      if (message.type === 'xcast_unpair') {
        return unpairClient();
      }
      if (message.type === 'xcast_set_blocked_websites') {
        const saved = await saveLocalBlockedWebsites(message.blockedWebsites ?? []);
        return { ok: true, localBlockedWebsites: saved };
      }
      return { ok: false, error: 'unknown popup message' };
    })().then(sendResponse, err => sendResponse({ ok: false, error: String(err?.message ?? err) }));
    return true;
  });
}

connect();
