const HOST = 'com.xcast.browser';
let port;

function connect() {
  const connection = chrome.runtime.connectNative(HOST);
  port = connection;
  connection.onMessage.addListener(async request => {
    try {
      const value = request.method === 'get_tabs'
        ? await getTabs()
        : request.method === 'get_content'
          ? await getContent(request.options ?? {})
          : request.method === 'get_content_batch'
            ? await getContentBatch(request.options ?? {})
          : request.method === 'close_tab'
            ? await closeTab(request.options ?? {})
          : request.method === 'open_tab'
            ? await openTab(request.options ?? {})
          : request.method === 'focus_tab'
            ? await focusTab(request.options ?? {})
          : request.method === 'search_history'
            ? await searchHistory(request.options ?? {})
          : request.method === 'search_bookmarks'
            ? await searchBookmarks(request.options ?? {})
          : (() => { throw new Error('unsupported browser request'); })();
      if (port === connection) connection.postMessage({ id: request.id, ok: true, value });
    } catch (error) {
      if (port === connection) connection.postMessage({ id: request.id, ok: false, error: String(error?.message ?? error) });
    }
  });
  connection.onDisconnect.addListener(() => {
    if (port !== connection) return;
    port = undefined;
    setTimeout(connect, 1500);
  });
}

async function getTabs() {
  const tabs = await chrome.tabs.query({});
  return tabs.filter(tab => Number.isInteger(tab.id) && typeof tab.url === 'string')
    .map(tab => ({ id: tab.id, url: tab.url, active: tab.active,
      ...(tab.title === undefined ? {} : { title: tab.title }),
      ...(tab.favIconUrl === undefined ? {} : { favicon: tab.favIconUrl }) }));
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

async function getContent(options) {
  validateContent(options);
  const tab = options.tabId === undefined
    ? (await chrome.tabs.query({ active: true, lastFocusedWindow: true }))[0]
    : await chrome.tabs.get(options.tabId);
  if (!Number.isSafeInteger(tab?.id) || tab.id < 0) throw new Error('no active browser tab');
  return (await extractContent(tab.id, [options]))[0];
}

async function getContentBatch(options) {
  if (!options || !Array.isArray(options.requests) || options.requests.length === 0 || options.requests.length > 128) {
    throw new TypeError('invalid content requests');
  }
  for (const request of options.requests) {
    validateContent(request);
    if (request.tabId !== undefined) throw new TypeError('batch requests cannot specify tabId');
  }
  const tab = (await chrome.tabs.query({ active: true, lastFocusedWindow: true }))[0];
  if (!Number.isSafeInteger(tab?.id) || tab.id < 0) throw new Error('no active browser tab');
  return extractContent(tab.id, options.requests, 40000);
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

async function openTab(options) {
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

async function searchHistory(options) {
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
  const out = items.slice(0, maxResults).map(item => ({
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

async function searchBookmarks(options) {
  await ensureOptionalPermission('bookmarks');
  const query = typeof options?.query === 'string' ? options.query.trim() : '';
  if (!query || query.length > 512) {
    throw new Error('search_bookmarks requires a query between 1 and 512 characters');
  }
  const rawMax = options?.maxResults;
  const maxResults = Number.isInteger(rawMax) ? Math.min(Math.max(rawMax, 1), 50) : 20;
  const items = await chrome.bookmarks.search(query);
  const out = items
    .filter(item => typeof item.url === 'string' && item.url.length > 0)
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

connect();
