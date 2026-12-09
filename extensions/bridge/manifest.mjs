import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';

const MODES = new Set(['view', 'no-view', 'menu-bar']);
const PLATFORMS = new Set(['macOS', 'Windows']);
const PREFERENCE_TYPES = new Set(['appPicker', 'checkbox', 'dropdown', 'password', 'textfield', 'file', 'directory']);
const ARGUMENT_TYPES = new Set(['text', 'password', 'dropdown']);
const TOOL_FUNCTIONALITIES = new Set(['AI mention search', 'AI tool']);
const SAFE_ENTRY_NAME = /^[a-zA-Z0-9_-](?:[a-zA-Z0-9_.-]*[a-zA-Z0-9_-])?$/;

export function isSafeEntryName(value) {
  return typeof value === 'string'
    && value.length > 0
    && value.length <= 255
    && !value.includes('..')
    && SAFE_ENTRY_NAME.test(value);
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

function normalizeAI(value) {
  if (value === undefined) return undefined;
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw new TypeError('ai must be an object');
  if (value.modelProvider !== undefined && !isSafeEntryName(value.modelProvider)) {
    throw new TypeError('ai.modelProvider must be a valid entrypoint name');
  }
  return { ...value, ...(value.modelProvider ? { modelProvider: value.modelProvider } : {}) };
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
  const ai = data.ai === undefined ? undefined : normalizeAI(data.ai);
  const widgets = data.widgets === undefined ? undefined : normalizeWidgets(data.widgets);
  const hasCapabilities = (Array.isArray(tools) && tools.length > 0)
    || Boolean(resourceProvider.resourceProvider)
    || Boolean(ai && Object.keys(ai).length > 0);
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
