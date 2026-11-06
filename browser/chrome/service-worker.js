const HOST = 'com.xcast.browser';
let port;

function connect() {
  port = chrome.runtime.connectNative(HOST);
  port.onMessage.addListener(async request => {
    try {
      const value = request.method === 'get_tabs'
        ? await getTabs()
        : request.method === 'get_content'
          ? await getContent(request.options ?? {})
          : (() => { throw new Error('unsupported browser request'); })();
      port.postMessage({ id: request.id, ok: true, value });
    } catch (error) {
      port.postMessage({ id: request.id, ok: false, error: String(error?.message ?? error) });
    }
  });
  port.onDisconnect.addListener(() => {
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

async function getContent(options) {
  if (!['html', 'text', 'markdown'].includes(options.format ?? 'html')) throw new TypeError('invalid content format');
  if (options.cssSelector !== undefined && (typeof options.cssSelector !== 'string' || options.format === 'markdown')) {
    throw new TypeError('cssSelector requires a string and does not support markdown');
  }
  if (options.tabId !== undefined && (!Number.isSafeInteger(options.tabId) || options.tabId < 0)) {
    throw new TypeError('tabId must be a nonnegative integer');
  }
  const tab = options.tabId === undefined
    ? (await chrome.tabs.query({ active: true, lastFocusedWindow: true }))[0]
    : await chrome.tabs.get(options.tabId);
  if (!tab?.id) throw new Error('no active browser tab');
  const [{ result }] = await chrome.scripting.executeScript({
    target: { tabId: tab.id },
    func: (selector, format) => {
      const element = selector ? document.querySelector(selector) : document.documentElement;
      if (!element) return '';
      if (format === 'html') return element.outerHTML;
      if (format === 'text') return (selector ? element : document.body)?.innerText ?? '';
      const root = document.querySelector('article, main, [role="main"]') ?? document.body;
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
      return render(root).trim();
    },
    // Chrome's executeScript args must be JSON serializable. `undefined` is
    // valid for our optional selector but cannot cross the injection boundary.
    args: [options.cssSelector ?? null, options.format ?? 'html'],
  });
  return result ?? '';
}

connect();
