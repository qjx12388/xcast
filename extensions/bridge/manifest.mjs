import { constants as fsConstants } from 'node:fs';
import { lstat, open, readFile, realpath } from 'node:fs/promises';
import { resolve, sep } from 'node:path';
import { MAX_AI_CONFIG_BYTES, parseJson5, parseYaml } from './ai-config-parser.mjs';

const MODES = new Set(['view', 'no-view', 'menu-bar']);
const PLATFORMS = new Set(['macOS', 'Windows']);
const PREFERENCE_TYPES = new Set(['appPicker', 'checkbox', 'dropdown', 'password', 'textfield', 'file', 'directory']);
const ARGUMENT_TYPES = new Set(['text', 'password', 'dropdown']);
const TOOL_FUNCTIONALITIES = new Set(['AI mention search', 'AI tool']);
const SAFE_ENTRY_NAME = /^[a-zA-Z0-9_-](?:[a-zA-Z0-9_.-]*[a-zA-Z0-9_-])?$/;
const SKILL_NAME = /^[a-z0-9-]+$/;
const AI_CONFIG_FILENAMES = ['ai.yaml', 'ai.yml', 'ai.json5'];
const MAX_AI_INSTRUCTIONS_BYTES = 64 * 1024;
const MAX_AI_EVALS = 128;
const MAX_AI_SKILLS = 32;
const MAX_DECLARED_MCP_SERVERS = 16;
const MCP_TRANSPORTS = new Set(['stdio', 'http', 'sse', 'streamable_http']);
const FORBIDDEN_MCP_ENV_KEYS = new Set([
  'LD_PRELOAD',
  'LD_LIBRARY_PATH',
  'DYLD_INSERT_LIBRARIES',
  'DYLD_LIBRARY_PATH',
  'DYLD_FRAMEWORK_PATH',
]);

export function isSafeEntryName(value) {
  return typeof value === 'string'
    && value.length > 0
    && value.length <= 255
    && !value.includes('..')
    && SAFE_ENTRY_NAME.test(value);
}

export function isValidSkillName(value) {
  return typeof value === 'string'
    && value.length > 0
    && value.length <= 64
    && SKILL_NAME.test(value);
}

function isPlainObject(value) {
  return Boolean(value) && typeof value === 'object' && !Array.isArray(value);
}

function hasControlChars(value) {
  for (let i = 0; i < value.length; i += 1) {
    const code = value.charCodeAt(i);
    if (code < 0x20 || code === 0x7f) return true;
  }
  return false;
}

function normalizeMcpServerEntry(raw, fallbackName) {
  if (!isPlainObject(raw)) {
    throw new TypeError('ai.mcp server entry must be an object');
  }
  const rawName = raw.name === undefined ? fallbackName : raw.name;
  if (typeof rawName !== 'string' || rawName.trim().length === 0 || rawName.length > 128 || hasControlChars(rawName)) {
    throw new TypeError('ai.mcp server name must be 1-128 non-control characters');
  }
  const name = rawName.trim();
  const explicitTransport = raw.transport ?? raw.type;
  let transport;
  if (explicitTransport !== undefined) {
    if (typeof explicitTransport !== 'string' || !MCP_TRANSPORTS.has(explicitTransport)) {
      throw new TypeError(`unsupported ai.mcp transport: ${explicitTransport}`);
    }
    transport = explicitTransport;
  } else if (raw.command !== undefined && raw.url === undefined) {
    transport = 'stdio';
  } else if (raw.url !== undefined && raw.command === undefined) {
    transport = 'http';
  } else {
    throw new TypeError('ai.mcp server requires transport/type or unambiguous command/url');
  }

  let description;
  if (raw.description !== undefined) {
    if (typeof raw.description !== 'string' || raw.description.length > 512 || hasControlChars(raw.description)) {
      throw new TypeError('invalid ai.mcp server description');
    }
    description = raw.description;
  }

  if (transport === 'stdio') {
    if (typeof raw.command !== 'string' || raw.command.trim().length === 0 || raw.command.length > 1024 || hasControlChars(raw.command)) {
      throw new TypeError('invalid ai.mcp stdio command');
    }
    const args = [];
    if (raw.args !== undefined) {
      if (!Array.isArray(raw.args) || raw.args.length > 32) {
        throw new TypeError('ai.mcp stdio args must be an array of at most 32 strings');
      }
      for (const arg of raw.args) {
        if (typeof arg !== 'string' || Buffer.byteLength(arg, 'utf8') > 4096 || arg.includes('\0')) {
          throw new TypeError('invalid ai.mcp stdio argument');
        }
        args.push(arg);
      }
    }
    const env = {};
    if (raw.env !== undefined) {
      if (!isPlainObject(raw.env)) {
        throw new TypeError('ai.mcp stdio env must be an object');
      }
      const entries = Object.entries(raw.env);
      if (entries.length > 32) {
        throw new TypeError('ai.mcp stdio env exceeds maximum 32 variables');
      }
      for (const [key, val] of entries) {
        if (!key || key.length > 128 || key.includes('=') || hasControlChars(key)) {
          throw new TypeError('invalid ai.mcp environment variable name');
        }
        if (FORBIDDEN_MCP_ENV_KEYS.has(key.toUpperCase())) {
          throw new TypeError(`forbidden loader override environment variable: ${key}`);
        }
        if (typeof val !== 'string' || Buffer.byteLength(val, 'utf8') > 4096 || val.includes('\0')) {
          throw new TypeError('invalid ai.mcp environment variable value');
        }
        env[key] = val;
      }
    }
    return {
      name,
      transport: 'stdio',
      command: raw.command.trim(),
      ...(args.length > 0 ? { args } : {}),
      ...(Object.keys(env).length > 0 ? { env } : {}),
      ...(description !== undefined ? { description } : {}),
    };
  }

  if (typeof raw.url !== 'string' || raw.url.trim().length === 0 || raw.url.length > 4096) {
    throw new TypeError('invalid ai.mcp server URL');
  }
  let parsedUrl;
  try {
    parsedUrl = new URL(raw.url.trim());
  } catch {
    throw new TypeError('invalid ai.mcp server URL');
  }
  const isLoopback = parsedUrl.hostname === 'localhost'
    || parsedUrl.hostname === '127.0.0.1'
    || parsedUrl.hostname === '[::1]'
    || parsedUrl.hostname === '::1';
  const validScheme = parsedUrl.protocol === 'https:' || (parsedUrl.protocol === 'http:' && isLoopback);
  if (!validScheme || !parsedUrl.hostname || parsedUrl.username || parsedUrl.password || parsedUrl.search || parsedUrl.hash) {
    throw new TypeError('ai.mcp URL requires HTTPS or loopback HTTP without credentials, query, or fragment');
  }
  const headers = {};
  if (raw.headers !== undefined) {
    if (!isPlainObject(raw.headers)) {
      throw new TypeError('ai.mcp headers must be an object');
    }
    const entries = Object.entries(raw.headers);
    if (entries.length > 16) {
      throw new TypeError('ai.mcp headers exceed maximum 16 entries');
    }
    for (const [key, val] of entries) {
      const lower = key.toLowerCase();
      if (!key || key.length > 128 || hasControlChars(key) || lower === 'host' || lower === 'content-length') {
        throw new TypeError('invalid ai.mcp header name');
      }
      if (typeof val !== 'string' || Buffer.byteLength(val, 'utf8') > 4096 || /[\r\n\0]/.test(val)) {
        throw new TypeError('invalid ai.mcp header value');
      }
      headers[key] = val;
    }
  }
  return {
    name,
    transport,
    url: raw.url.trim(),
    ...(Object.keys(headers).length > 0 ? { headers } : {}),
    ...(description !== undefined ? { description } : {}),
  };
}

export function normalizeDeclaredMcpServers(value, defaultServerName) {
  if (value === undefined || value === null) return undefined;
  const rawEntries = [];
  if (Array.isArray(value)) {
    for (const item of value) {
      rawEntries.push([defaultServerName, item]);
    }
  } else if (isPlainObject(value)) {
    if (isPlainObject(value.mcpServers) && value.command === undefined && value.url === undefined && value.type === undefined && value.transport === undefined) {
      for (const [serverKey, serverVal] of Object.entries(value.mcpServers)) {
        rawEntries.push([serverKey, serverVal]);
      }
    } else if (value.command !== undefined || value.url !== undefined || value.type !== undefined || value.transport !== undefined) {
      rawEntries.push([defaultServerName, value]);
    } else {
      const entries = Object.entries(value);
      if (entries.length === 0) return [];
      for (const [serverKey, serverVal] of entries) {
        rawEntries.push([serverKey, serverVal]);
      }
    }
  } else {
    throw new TypeError('ai.mcp must be an object or array of server entries');
  }

  if (rawEntries.length > MAX_DECLARED_MCP_SERVERS) {
    throw new RangeError(`ai.mcp declares more than ${MAX_DECLARED_MCP_SERVERS} servers`);
  }
  const normalized = [];
  const seen = new Set();
  for (const [fallbackName, entry] of rawEntries) {
    const server = normalizeMcpServerEntry(entry, fallbackName);
    if (seen.has(server.name)) {
      throw new Error(`duplicate ai.mcp server name: ${server.name}`);
    }
    seen.add(server.name);
    normalized.push(server);
  }
  return normalized;
}

function normalizeAiSkills(value) {
  if (value === undefined || value === null) return undefined;
  if (!Array.isArray(value)) {
    throw new TypeError('ai.skills must be an array');
  }
  if (value.length > MAX_AI_SKILLS) {
    throw new RangeError(`ai.skills exceeds maximum ${MAX_AI_SKILLS} skills`);
  }
  const skills = [];
  const seen = new Set();
  for (const item of value) {
    let entry;
    if (typeof item === 'string') {
      if (!isValidSkillName(item)) {
        throw new TypeError(`invalid ai.skills name: ${item}`);
      }
      entry = { name: item };
    } else if (isPlainObject(item)) {
      if (!isValidSkillName(item.name)) {
        throw new TypeError('ai.skills item name must match ^[a-z0-9-]+$ (<= 64 chars)');
      }
      if (item.title !== undefined && (typeof item.title !== 'string' || item.title.length > 128 || hasControlChars(item.title))) {
        throw new TypeError('ai.skills item title must be a valid string');
      }
      if (item.description !== undefined && (typeof item.description !== 'string' || item.description.length > 1024 || item.description.includes('\0'))) {
        throw new TypeError('ai.skills item description must be <= 1024 chars');
      }
      if (item.icon !== undefined && (typeof item.icon !== 'string' || item.icon.length > 512 || hasControlChars(item.icon))) {
        throw new TypeError('ai.skills item icon must be a valid string');
      }
      entry = {
        name: item.name,
        ...(item.title !== undefined ? { title: item.title } : {}),
        ...(item.description !== undefined ? { description: item.description } : {}),
        ...(item.icon !== undefined ? { icon: item.icon } : {}),
      };
    } else {
      throw new TypeError('ai.skills items must be strings or objects');
    }
    if (seen.has(entry.name)) {
      throw new Error(`duplicate ai.skills name: ${entry.name}`);
    }
    seen.add(entry.name);
    skills.push(entry);
  }
  return skills;
}

function normalizeAiEvals(value) {
  if (value === undefined || value === null) return undefined;
  if (!Array.isArray(value)) {
    throw new TypeError('ai.evals must be an array');
  }
  if (value.length > MAX_AI_EVALS) {
    throw new RangeError(`ai.evals exceeds maximum ${MAX_AI_EVALS} entries`);
  }
  return value.map(item => {
    if (!isPlainObject(item)) {
      throw new TypeError('ai.evals entries must be objects');
    }
    if (item.input !== undefined && (typeof item.input !== 'string' || Buffer.byteLength(item.input, 'utf8') > 16 * 1024 || item.input.includes('\0'))) {
      throw new TypeError('ai.evals input must be a bounded string');
    }
    if (item.mocks !== undefined && !isPlainObject(item.mocks)) {
      throw new TypeError('ai.evals mocks must be an object');
    }
    if (item.expected !== undefined && !Array.isArray(item.expected)) {
      throw new TypeError('ai.evals expected must be an array');
    }
    return { ...item };
  });
}

async function readBoundedRegularFileInDir(root, realRoot, filename, maxBytes) {
  const candidate = resolve(root, filename);
  let stats;
  try {
    stats = await lstat(candidate);
  } catch (error) {
    if (error && error.code === 'ENOENT') return undefined;
    throw error;
  }
  if (stats.isSymbolicLink()) {
    throw new Error(`${filename} must not be a symlink or escape extension directory`);
  }
  if (!stats.isFile()) {
    throw new Error(`${filename} must be a regular file`);
  }
  if (stats.size > maxBytes) {
    throw new RangeError(`${filename} exceeds ${maxBytes} byte limit`);
  }
  const realCandidate = await realpath(candidate);
  const rootPrefix = realRoot.endsWith(sep) ? realRoot : `${realRoot}${sep}`;
  if (!realCandidate.startsWith(rootPrefix)) {
    throw new Error(`${filename} escapes extension directory`);
  }
  const flags = fsConstants.O_RDONLY | (fsConstants.O_NOFOLLOW ?? 0);
  const handle = await open(candidate, flags);
  try {
    const fileStats = await handle.stat();
    if (!fileStats.isFile()) {
      throw new Error(`${filename} must be a regular file`);
    }
    if (fileStats.size > maxBytes) {
      throw new RangeError(`${filename} exceeds ${maxBytes} byte limit`);
    }
    const buf = Buffer.alloc(maxBytes + 1);
    let offset = 0;
    while (offset < buf.length) {
      const { bytesRead } = await handle.read(buf, offset, buf.length - offset, null);
      if (bytesRead === 0) break;
      offset += bytesRead;
      if (offset > maxBytes) {
        throw new RangeError(`${filename} exceeds ${maxBytes} byte limit`);
      }
    }
    const slice = buf.subarray(0, offset);
    if (slice.includes(0)) {
      throw new SyntaxError(`${filename} contains NUL byte`);
    }
    return slice.toString('utf8');
  } finally {
    await handle.close();
  }
}

export async function loadAiConfigFile(directory) {
  const root = resolve(directory);
  const realRoot = await realpath(root);
  for (const filename of AI_CONFIG_FILENAMES) {
    const raw = await readBoundedRegularFileInDir(root, realRoot, filename, MAX_AI_CONFIG_BYTES);
    if (raw === undefined) continue;
    const parsed = filename.endsWith('.json5')
      ? parseJson5(raw, MAX_AI_CONFIG_BYTES)
      : parseYaml(raw, MAX_AI_CONFIG_BYTES);
    if (!isPlainObject(parsed)) {
      throw new TypeError(`${filename} root value must be an object`);
    }
    return { filename, data: parsed };
  }
  return undefined;
}

// Raycast accepts a single interval token for background commands. Keep the
// parsed value alongside the original string so the host scheduler does not
// need to duplicate the manifest grammar.
export function parseInterval(value) {
  if (value === undefined) return undefined;
  if (typeof value !== 'string' || !/^\d+(?:s|m|h|d)$/.test(value)) {
    throw new TypeError('command interval must be a number followed by s, m, h, or d');
  }
  const amount = Number.parseInt(value, 10);
  const unit = value.at(-1);
  const seconds = amount * ({ s: 1, m: 60, h: 3600, d: 86400 }[unit]);
  // Raycast documents one minute as the lower bound. This also prevents a
  // malformed manifest from creating a busy background loop.
  if (!Number.isSafeInteger(seconds) || seconds < 60) {
    throw new RangeError('command interval must be at least 1m');
  }
  return { value, seconds };
}

function optionalString(object, key) {
  if (object[key] !== undefined && typeof object[key] !== 'string') {
    throw new TypeError(`${key} must be a string`);
  }
  return object[key] === undefined ? {} : { [key]: object[key] };
}

function optionalEntrypoint(object, key) {
  if (object[key] === undefined) return {};
  if (!isSafeEntryName(object[key])) {
    throw new TypeError(`${key} must be a valid entrypoint name`);
  }
  return { [key]: object[key] };
}

function stringArray(object, key) {
  if (object[key] === undefined) return {};
  if (!Array.isArray(object[key]) || object[key].some(value => typeof value !== 'string')) {
    throw new TypeError(`${key} must be an array of strings`);
  }
  return { [key]: [...object[key]] };
}

function platformArray(object) {
  if (object.platforms === undefined) return {};
  const result = stringArray(object, 'platforms').platforms;
  if (result.some(platform => !PLATFORMS.has(platform))) {
    throw new TypeError('platforms must contain only macOS or Windows');
  }
  return { platforms: result };
}

function validatePreferenceItem(item, key) {
  if (!item || typeof item !== 'object' || Array.isArray(item)) {
    throw new TypeError(`${key} items must be objects`);
  }
  if (!isSafeEntryName(item.name)) {
    throw new TypeError(`${key} item name must be a valid entrypoint name`);
  }
  if (typeof item.type !== 'string' || !PREFERENCE_TYPES.has(item.type)) {
    throw new TypeError(`${key} item type is unsupported`);
  }
  for (const field of ['title', 'description', 'placeholder', 'label']) {
    if (item[field] !== undefined && typeof item[field] !== 'string') {
      throw new TypeError(`${key} item ${field} must be a string`);
    }
  }
  if (item.required !== undefined && typeof item.required !== 'boolean') {
    throw new TypeError(`${key} item required must be a boolean`);
  }
  const defaults = item.default === undefined ? []
    : (item.default && typeof item.default === 'object' && !Array.isArray(item.default)
      ? Object.entries(item.default).map(([platform, value]) => {
        if (!PLATFORMS.has(platform)) throw new TypeError(`${key} item default has unsupported platform`);
        return value;
      }) : [item.default]);
  const validDefault = (value) => {
    switch (item.type) {
      case 'checkbox': return typeof value === 'boolean';
      case 'dropdown': return item.data === undefined || item.data.some(option => option.value === value);
      default: return typeof value === 'string';
    }
  };
  if (defaults.some(value => !validDefault(value))) {
    throw new TypeError(`${key} item default has an invalid value for ${item.type}`);
  }
  if (item.data !== undefined) {
    if (!Array.isArray(item.data)) throw new TypeError(`${key} item data must be an array`);
    if (item.type === 'dropdown' && item.data.some(option => !option || typeof option !== 'object'
      || typeof option.title !== 'string' || typeof option.value !== 'string')) {
      throw new TypeError(`${key} dropdown data must contain title and value`);
    }
  }
}

function validateArgumentItem(item) {
  if (!item || typeof item !== 'object' || Array.isArray(item)) {
    throw new TypeError('arguments items must be objects');
  }
  if (!isSafeEntryName(item.name)) {
    throw new TypeError('argument name must be a valid entrypoint name');
  }
  if (typeof item.type !== 'string' || !ARGUMENT_TYPES.has(item.type)) {
    throw new TypeError('argument type is unsupported');
  }
  if (item.placeholder !== undefined && typeof item.placeholder !== 'string') {
    throw new TypeError('argument placeholder must be a string');
  }
  if (item.required !== undefined && typeof item.required !== 'boolean') {
    throw new TypeError('argument required must be a boolean');
  }
  if (item.data !== undefined) {
    if (!Array.isArray(item.data)) throw new TypeError('argument data must be an array');
    if (item.type === 'dropdown' && item.data.some(option => !option || typeof option !== 'object'
      || typeof option.title !== 'string' || typeof option.value !== 'string')) {
      throw new TypeError('argument dropdown data must contain title and value');
    }
  }
  if (item.default !== undefined) {
    if (typeof item.default !== 'string') throw new TypeError('argument default must be a string');
    if (item.type === 'dropdown' && Array.isArray(item.data)
      && !item.data.some(option => option.value === item.default)) {
      throw new TypeError('argument default must match dropdown data');
    }
  }
}

function copyPreferenceList(object, key) {
  if (object[key] === undefined) return {};
  if (!Array.isArray(object[key])) throw new TypeError(`${key} must be an array`);
  object[key].forEach(item => key === 'arguments' ? validateArgumentItem(item) : validatePreferenceItem(item, key));
  const names = object[key].map(item => item.name);
  if (new Set(names).size !== names.length) throw new TypeError(`${key} contains duplicate names`);
  return { [key]: object[key] };
}

function normalizeAI(value, extensionName) {
  if (value === undefined) return undefined;
  if (!isPlainObject(value)) throw new TypeError('ai must be an object');
  if (value.modelProvider !== undefined && !isSafeEntryName(value.modelProvider)) {
    throw new TypeError('ai.modelProvider must be a valid entrypoint name');
  }
  if (value.instructions !== undefined) {
    if (typeof value.instructions !== 'string'
      || Buffer.byteLength(value.instructions, 'utf8') > MAX_AI_INSTRUCTIONS_BYTES
      || value.instructions.includes('\0')) {
      throw new TypeError('ai.instructions must be a string of at most 64 KiB');
    }
  }
  const evals = normalizeAiEvals(value.evals);
  const skills = normalizeAiSkills(value.skills);
  const mcp = normalizeDeclaredMcpServers(value.mcp, extensionName);
  const normalized = {};
  for (const [key, val] of Object.entries(value)) {
    if (['modelProvider', 'instructions', 'evals', 'skills', 'mcp'].includes(key)) continue;
    normalized[key] = val;
  }
  if (value.modelProvider !== undefined) normalized.modelProvider = value.modelProvider;
  if (value.instructions !== undefined) normalized.instructions = value.instructions;
  if (evals !== undefined) normalized.evals = evals;
  if (skills !== undefined) normalized.skills = skills;
  if (mcp !== undefined) normalized.mcp = mcp;
  return normalized;
}

function normalizeCommand(command) {
  if (!command || typeof command !== 'object' || Array.isArray(command)) {
    throw new TypeError('command must be an object');
  }
  if (!isSafeEntryName(command.name)) {
    throw new Error('invalid command name');
  }
  for (const field of ['title', 'description']) {
    if (command[field] !== undefined && typeof command[field] !== 'string') {
      throw new TypeError(`command ${field} must be a string`);
    }
  }
  if (!MODES.has(command.mode)) throw new Error(`unsupported command mode: ${command.mode}`);
  if (command.interval !== undefined && command.mode === 'view') {
    throw new Error('command interval requires no-view or menu-bar mode');
  }
  const interval = parseInterval(command.interval);
  return {
    name: command.name,
    title: command.title === undefined ? command.name : command.title,
    mode: command.mode,
    ...optionalString(command, 'subtitle'),
    ...optionalString(command, 'description'),
    ...optionalString(command, 'icon'),
    ...stringArray(command, 'keywords'),
    ...(interval ? { interval: interval.value, intervalSeconds: interval.seconds } : {}),
    ...(command.disabledByDefault === undefined ? {} : (() => {
      if (typeof command.disabledByDefault !== 'boolean') throw new TypeError('disabledByDefault must be a boolean');
      return { disabledByDefault: command.disabledByDefault };
    })()),
    ...copyPreferenceList(command, 'preferences'),
    ...copyPreferenceList(command, 'arguments'),
  };
}

function normalizeTools(value) {
  if (value === undefined) return undefined;
  if (!Array.isArray(value)) throw new TypeError('tools must be an array');
  const tools = value.map(tool => {
    if (!tool || typeof tool !== 'object' || Array.isArray(tool) || !isSafeEntryName(tool.name)) {
      throw new TypeError('invalid tool declaration');
    }
    for (const field of ['title', 'description', 'icon']) {
      if (tool[field] !== undefined && typeof tool[field] !== 'string') throw new TypeError(`tool ${field} must be a string`);
    }
    if (tool.functionalities !== undefined && (!Array.isArray(tool.functionalities)
      || tool.functionalities.some(item => typeof item !== 'string' || !TOOL_FUNCTIONALITIES.has(item)))) {
      throw new TypeError('tool functionalities contains an unsupported value');
    }
    return {
      name: tool.name,
      title: typeof tool.title === 'string' ? tool.title : tool.name,
      ...(typeof tool.description === 'string' ? { description: tool.description } : {}),
      ...(typeof tool.icon === 'string' ? { icon: tool.icon } : {}),
      ...stringArray(tool, 'keywords'),
      ...(Array.isArray(tool.functionalities) ? { functionalities: [...tool.functionalities] } : {}),
      ...copyPreferenceList(tool, 'preferences'),
    };
  });
  if (new Set(tools.map(tool => tool.name)).size !== tools.length) {
    throw new Error('duplicate tool name');
  }
  return tools;
}

function normalizeWidgets(value) {
  if (!Array.isArray(value)) return undefined;
  const widgets = [];
  const seen = new Set();
  for (const widget of value) {
    if (!widget || typeof widget !== 'object' || Array.isArray(widget) || !isSafeEntryName(widget.name)) continue;
    if (seen.has(widget.name)) continue;
    seen.add(widget.name);
    widgets.push({
      name: widget.name,
      title: typeof widget.title === 'string' ? widget.title : widget.name,
      ...(typeof widget.description === 'string' ? { description: widget.description } : {}),
      ...(typeof widget.icon === 'string' ? { icon: widget.icon } : {}),
      ...(typeof widget.interval === 'string' ? { interval: widget.interval } : {}),
      ...copyPreferenceList(widget, 'preferences'),
    });
  }
  return widgets;
}

export async function readManifest(directory) {
  const root = resolve(directory);
  const data = JSON.parse(await readFile(resolve(root, 'package.json'), 'utf8'));
  if (typeof data.name !== 'string' || !data.name) {
    throw new Error('extension requires name and commands array');
  }
  if (data.commands !== undefined && !Array.isArray(data.commands)) {
    throw new Error('extension requires name and commands array');
  }
  if (data.title !== undefined && typeof data.title !== 'string') throw new TypeError('extension title must be a string');
  if (data.access !== undefined && !['public', 'private'].includes(data.access)) {
    throw new TypeError('access must be public or private');
  }
  if (data.author !== undefined && typeof data.author !== 'string'
    && (!data.author || typeof data.author !== 'object' || Array.isArray(data.author)
      || typeof data.author.name !== 'string')) {
    throw new TypeError('author must be a string or an object with a name');
  }
  const commands = (data.commands ?? []).map(normalizeCommand);
  if (new Set(commands.map((command) => command.name)).size !== commands.length) {
    throw new Error('duplicate command name');
  }
  const resourceProvider = optionalEntrypoint(data, 'resourceProvider');
  const tools = data.tools === undefined ? undefined : normalizeTools(data.tools);
  if (data.ai !== undefined && !isPlainObject(data.ai)) {
    throw new TypeError('ai must be an object');
  }
  const externalAi = await loadAiConfigFile(root);
  const mergedRawAi = (data.ai !== undefined || externalAi !== undefined)
    ? { ...(data.ai ?? {}), ...(externalAi?.data ?? {}) }
    : undefined;
  const ai = mergedRawAi === undefined ? undefined : normalizeAI(mergedRawAi, data.name);
  const widgets = data.widgets === undefined ? undefined : normalizeWidgets(data.widgets);
  const hasCapabilities = (Array.isArray(tools) && tools.length > 0)
    || Boolean(resourceProvider.resourceProvider)
    || Boolean(ai && Object.keys(ai).length > 0)
    || (Array.isArray(widgets) && widgets.length > 0);
  if (data.commands === undefined && !hasCapabilities) {
    throw new Error('extension requires name and commands array');
  }
  return { name: data.name, title: data.title ?? data.name,
    ...optionalString(data, 'description'), ...optionalString(data, 'icon'),
    author: typeof data.author === 'string' ? data.author : data.author?.name ?? '',
    ...optionalString(data, 'owner'), ...optionalString(data, 'access'),
    ...optionalString(data, 'license'), ...stringArray(data, 'external'),
    ...platformArray(data), ...stringArray(data, 'categories'),
    ...stringArray(data, 'contributors'), ...stringArray(data, 'pastContributors'),
    ...stringArray(data, 'keywords'), ...resourceProvider,
    ...copyPreferenceList(data, 'preferences'),
    ...(tools === undefined ? {} : { tools }),
    ...(ai === undefined ? {} : { ai }),
    ...(widgets === undefined ? {} : { widgets }), commands };
}
