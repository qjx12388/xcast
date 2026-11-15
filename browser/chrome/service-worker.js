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

connect();
