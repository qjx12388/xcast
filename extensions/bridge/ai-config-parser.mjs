// Bounded, zero-dependency YAML and JSON5 parsers for untrusted extension AI
// configuration files (`ai.yaml`, `ai.yml`, `ai.json5`) and `SKILL.md` YAML
// frontmatter. Both parsers enforce strict byte, depth, and node caps and
// forbid YAML anchors/aliases/merge keys and prototype-polluting keys.

export const MAX_AI_CONFIG_BYTES = 256 * 1024;
const MAX_PARSE_DEPTH = 32;
const MAX_PARSE_NODES = 8192;
const FORBIDDEN_KEYS = new Set(['__proto__', 'prototype', 'constructor']);

function createBudget(maxDepth = MAX_PARSE_DEPTH, maxNodes = MAX_PARSE_NODES) {
  return { maxDepth, maxNodes, nodes: 0 };
}

function tickNode(budget) {
  budget.nodes += 1;
  if (budget.nodes > budget.maxNodes) {
    throw new RangeError('AI config exceeds maximum parsed node limit');
  }
}

function checkDepth(depth, budget) {
  if (depth > budget.maxDepth) {
    throw new RangeError('AI config exceeds maximum nesting depth');
  }
}

function setSafeProperty(target, key, value) {
  if (FORBIDDEN_KEYS.has(key)) {
    throw new TypeError(`disallowed key "${key}" in AI config`);
  }
  Object.defineProperty(target, key, {
    value,
    enumerable: true,
    writable: true,
    configurable: true,
  });
}

function assertValidSource(source, maxBytes = MAX_AI_CONFIG_BYTES) {
  if (typeof source !== 'string') {
    throw new TypeError('AI config input must be a string');
  }
  if (Buffer.byteLength(source, 'utf8') > maxBytes) {
    throw new RangeError(`AI config exceeds ${maxBytes} byte limit`);
  }
  if (source.includes('\0')) {
    throw new SyntaxError('AI config contains NUL byte');
  }
  return source.startsWith('\uFEFF') ? source.slice(1) : source;
}

// ---------------------------------------------------------------------------
// JSON5 Parser (zero-dep, bounded)
// ---------------------------------------------------------------------------

function isJson5Whitespace(ch) {
  return ch === ' '
    || ch === '\t'
    || ch === '\r'
    || ch === '\n'
    || ch === '\u000B'
    || ch === '\u000C'
    || ch === '\u00A0'
    || ch === '\uFEFF'
    || ch === '\u2028'
    || ch === '\u2029';
}

function isIdentStart(ch) {
  return (ch >= 'A' && ch <= 'Z')
    || (ch >= 'a' && ch <= 'z')
    || ch === '_'
    || ch === '$';
}

function isIdentPart(ch) {
  return isIdentStart(ch) || (ch >= '0' && ch <= '9');
}

function isHexDigit(ch) {
  return (ch >= '0' && ch <= '9')
    || (ch >= 'a' && ch <= 'f')
    || (ch >= 'A' && ch <= 'F');
}

export function parseJson5(raw, maxBytes = MAX_AI_CONFIG_BYTES) {
  const src = assertValidSource(raw, maxBytes);
  const budget = createBudget();
  let pos = 0;

  function skipIgnored() {
    while (pos < src.length) {
      const ch = src[pos];
      if (isJson5Whitespace(ch)) {
        pos += 1;
        continue;
      }
      if (ch === '/' && src[pos + 1] === '/') {
        pos += 2;
        while (pos < src.length && !['\n', '\r', '\u2028', '\u2029'].includes(src[pos])) {
          pos += 1;
        }
        continue;
      }
      if (ch === '/' && src[pos + 1] === '*') {
        pos += 2;
        const end = src.indexOf('*/', pos);
        if (end === -1) throw new SyntaxError('unterminated block comment in JSON5');
        pos = end + 2;
        continue;
      }
      break;
    }
  }

  function parseString() {
    const quote = src[pos];
    pos += 1;
    let out = '';
    while (pos < src.length) {
      const ch = src[pos];
      if (ch === quote) {
        pos += 1;
        return out;
      }
      if (ch === '\n' || ch === '\r') {
        throw new SyntaxError('unescaped newline in JSON5 string');
      }
      if (ch === '\\') {
        pos += 1;
        if (pos >= src.length) throw new SyntaxError('unterminated escape in JSON5 string');
        const esc = src[pos];
        pos += 1;
        if (esc === '\r') {
          if (src[pos] === '\n') pos += 1;
          continue;
        }
        if (esc === '\n' || esc === '\u2028' || esc === '\u2029') {
          continue;
        }
        switch (esc) {
          case '"': out += '"'; break;
          case "'": out += "'"; break;
          case '\\': out += '\\'; break;
          case '/': out += '/'; break;
          case 'b': out += '\b'; break;
          case 'f': out += '\f'; break;
          case 'n': out += '\n'; break;
          case 'r': out += '\r'; break;
          case 't': out += '\t'; break;
          case 'v': out += '\v'; break;
          case '0':
            if (src[pos] >= '0' && src[pos] <= '9') {
              throw new SyntaxError('octal escape is not allowed in JSON5');
            }
            throw new SyntaxError('NUL escape is not allowed in AI config');
          case 'x': {
            const hex = src.slice(pos, pos + 2);
            if (hex.length !== 2 || ![...hex].every(isHexDigit)) {
              throw new SyntaxError('invalid \\x escape in JSON5');
            }
            const code = Number.parseInt(hex, 16);
            if (code === 0) throw new SyntaxError('NUL escape is not allowed in AI config');
            out += String.fromCharCode(code);
            pos += 2;
            break;
          }
          case 'u': {
            const hex = src.slice(pos, pos + 4);
            if (hex.length !== 4 || ![...hex].every(isHexDigit)) {
              throw new SyntaxError('invalid \\u escape in JSON5');
            }
            const code = Number.parseInt(hex, 16);
            if (code === 0) throw new SyntaxError('NUL escape is not allowed in AI config');
            out += String.fromCharCode(code);
            pos += 4;
            break;
          }
          default:
            out += esc;
            break;
        }
      } else {
        out += ch;
        pos += 1;
      }
    }
    throw new SyntaxError('unterminated JSON5 string');
  }

  function parseIdentifierKey() {
    if (!isIdentStart(src[pos])) {
      throw new SyntaxError(`unexpected character "${src[pos] ?? ''}" in JSON5 key`);
    }
    const start = pos;
    pos += 1;
    while (pos < src.length && isIdentPart(src[pos])) pos += 1;
    return src.slice(start, pos);
  }

  function parseNumber() {
    const start = pos;
    if (src[pos] === '+' || src[pos] === '-') pos += 1;
    if (src[pos] === '0' && (src[pos + 1] === 'x' || src[pos + 1] === 'X')) {
      pos += 2;
      const hexStart = pos;
      while (pos < src.length && isHexDigit(src[pos])) pos += 1;
      if (pos === hexStart) throw new SyntaxError('invalid hex number in JSON5');
      const sign = src[start] === '-' ? -1 : 1;
      const val = sign * Number.parseInt(src.slice(hexStart, pos), 16);
      if (!Number.isFinite(val)) throw new SyntaxError('non-finite number in JSON5');
      return val;
    }
    let sawDigit = false;
    while (pos < src.length && src[pos] >= '0' && src[pos] <= '9') {
      sawDigit = true;
      pos += 1;
    }
    if (src[pos] === '.') {
      pos += 1;
      while (pos < src.length && src[pos] >= '0' && src[pos] <= '9') {
        sawDigit = true;
        pos += 1;
      }
    }
    if (!sawDigit) throw new SyntaxError('invalid number in JSON5');
    if (src[pos] === 'e' || src[pos] === 'E') {
      pos += 1;
      if (src[pos] === '+' || src[pos] === '-') pos += 1;
      const expStart = pos;
      while (pos < src.length && src[pos] >= '0' && src[pos] <= '9') pos += 1;
      if (pos === expStart) throw new SyntaxError('invalid exponent in JSON5 number');
    }
    const num = Number(src.slice(start, pos));
    if (!Number.isFinite(num)) throw new SyntaxError('non-finite number in JSON5');
    return num;
  }

  function parseValue(depth) {
    checkDepth(depth, budget);
    tickNode(budget);
    skipIgnored();
    if (pos >= src.length) throw new SyntaxError('unexpected end of JSON5 input');
    const ch = src[pos];
    if (ch === '{') {
      pos += 1;
      const obj = {};
      skipIgnored();
      if (src[pos] === '}') {
        pos += 1;
        return obj;
      }
      while (pos < src.length) {
        skipIgnored();
        if (src[pos] === '}') {
          pos += 1;
          return obj;
        }
        const key = (src[pos] === '"' || src[pos] === "'") ? parseString() : parseIdentifierKey();
        skipIgnored();
        if (src[pos] !== ':') throw new SyntaxError('expected ":" after JSON5 object key');
        pos += 1;
        const value = parseValue(depth + 1);
        setSafeProperty(obj, key, value);
        skipIgnored();
        if (src[pos] === ',') {
          pos += 1;
          continue;
        }
        if (src[pos] === '}') {
          pos += 1;
          return obj;
        }
        throw new SyntaxError('expected "," or "}" in JSON5 object');
      }
      throw new SyntaxError('unterminated JSON5 object');
    }
    if (ch === '[') {
      pos += 1;
      const arr = [];
      skipIgnored();
      if (src[pos] === ']') {
        pos += 1;
        return arr;
      }
      while (pos < src.length) {
        skipIgnored();
        if (src[pos] === ']') {
          pos += 1;
          return arr;
        }
        arr.push(parseValue(depth + 1));
        skipIgnored();
        if (src[pos] === ',') {
          pos += 1;
          continue;
        }
        if (src[pos] === ']') {
          pos += 1;
          return arr;
        }
        throw new SyntaxError('expected "," or "]" in JSON5 array');
      }
      throw new SyntaxError('unterminated JSON5 array');
    }
    if (ch === '"' || ch === "'") return parseString();
    if (src.startsWith('true', pos) && !isIdentPart(src[pos + 4] ?? '')) {
      pos += 4;
      return true;
    }
    if (src.startsWith('false', pos) && !isIdentPart(src[pos + 5] ?? '')) {
      pos += 5;
      return false;
    }
    if (src.startsWith('null', pos) && !isIdentPart(src[pos + 4] ?? '')) {
      pos += 4;
      return null;
    }
    if (ch === '-' || ch === '+' || ch === '.' || (ch >= '0' && ch <= '9')) {
      return parseNumber();
    }
    throw new SyntaxError(`unexpected token "${ch}" in JSON5`);
  }

  skipIgnored();
  if (pos >= src.length) return {};
  const result = parseValue(0);
  skipIgnored();
  if (pos < src.length) {
    throw new SyntaxError('trailing content in JSON5 document');
  }
  return result;
}

// ---------------------------------------------------------------------------
// YAML Parser (zero-dep, bounded, covers Raycast ai.yaml & SKILL.md frontmatter)
// ---------------------------------------------------------------------------

function countIndent(line) {
  let i = 0;
  while (i < line.length) {
    if (line[i] === ' ') i += 1;
    else if (line[i] === '\t') {
      throw new SyntaxError('tabs are not allowed for YAML indentation');
    } else {
      break;
    }
  }
  return i;
}

function isBlankOrComment(line) {
  const trimmed = line.trim();
  return trimmed.length === 0 || trimmed.startsWith('#');
}

function stripYamlInlineComment(text) {
  let inSingle = false;
  let inDouble = false;
  let escaped = false;
  for (let i = 0; i < text.length; i += 1) {
    const ch = text[i];
    if (inDouble) {
      if (escaped) {
        escaped = false;
      } else if (ch === '\\') {
        escaped = true;
      } else if (ch === '"') {
        inDouble = false;
      }
      continue;
    }
    if (inSingle) {
      if (ch === "'") {
        if (text[i + 1] === "'") {
          i += 1;
        } else {
          inSingle = false;
        }
      }
      continue;
    }
    if (ch === '"') {
      inDouble = true;
    } else if (ch === "'") {
      inSingle = true;
    } else if (ch === '#' && (i === 0 || text[i - 1] === ' ' || text[i - 1] === '\t')) {
      return text.slice(0, i).trimEnd();
    }
  }
  return text.trimEnd();
}

function parseDoubleQuotedYaml(raw) {
  if (!raw.startsWith('"') || raw.length < 2 || !raw.endsWith('"')) {
    throw new SyntaxError('unterminated double-quoted YAML string');
  }
  let out = '';
  for (let i = 1; i < raw.length - 1; i += 1) {
    const ch = raw[i];
    if (ch !== '\\') {
      out += ch;
      continue;
    }
    i += 1;
    if (i >= raw.length - 1) throw new SyntaxError('unterminated escape in YAML string');
    const esc = raw[i];
    switch (esc) {
      case '"': out += '"'; break;
      case '\\': out += '\\'; break;
      case '/': out += '/'; break;
      case 'b': out += '\b'; break;
      case 'f': out += '\f'; break;
      case 'n': out += '\n'; break;
      case 'r': out += '\r'; break;
      case 't': out += '\t'; break;
      case 'u': {
        const hex = raw.slice(i + 1, i + 5);
        if (hex.length !== 4 || ![...hex].every(isHexDigit)) {
          throw new SyntaxError('invalid \\u escape in YAML string');
        }
        const code = Number.parseInt(hex, 16);
        if (code === 0) throw new SyntaxError('NUL escape is not allowed in YAML');
        out += String.fromCharCode(code);
        i += 4;
        break;
      }
      default:
        throw new SyntaxError(`unsupported escape \\${esc} in YAML string`);
    }
  }
  return out;
}

function parseSingleQuotedYaml(raw) {
  if (!raw.startsWith("'") || raw.length < 2 || !raw.endsWith("'")) {
    throw new SyntaxError('unterminated single-quoted YAML string');
  }
  let out = '';
  for (let i = 1; i < raw.length - 1; i += 1) {
    if (raw[i] === "'") {
      if (raw[i + 1] === "'") {
        out += "'";
        i += 1;
      } else {
        throw new SyntaxError('unescaped single quote in YAML string');
      }
    } else {
      out += raw[i];
    }
  }
  return out;
}

function rejectDangerousYamlSyntax(token) {
  if (token.startsWith('&') || token.startsWith('*') || token.startsWith('!')) {
    throw new SyntaxError('YAML anchors, aliases, and custom tags are not supported');
  }
}

function parseYamlScalar(raw) {
  const cleaned = stripYamlInlineComment(raw).trim();
  if (cleaned === '') return null;
  if (cleaned.startsWith('"')) return parseDoubleQuotedYaml(cleaned);
  if (cleaned.startsWith("'")) return parseSingleQuotedYaml(cleaned);
  rejectDangerousYamlSyntax(cleaned);
  if (cleaned === 'null' || cleaned === '~' || cleaned === 'Null' || cleaned === 'NULL') return null;
  if (cleaned === 'true' || cleaned === 'True' || cleaned === 'TRUE') return true;
  if (cleaned === 'false' || cleaned === 'False' || cleaned === 'FALSE') return false;
  if (/^-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?$/.test(cleaned)) {
    const num = Number(cleaned);
    if (Number.isFinite(num)) return num;
  }
  return cleaned;
}

function splitYamlKeyValue(content) {
  if (content.startsWith('"') || content.startsWith("'")) {
    const quote = content[0];
    let i = 1;
    let escaped = false;
    while (i < content.length) {
      const ch = content[i];
      if (quote === '"') {
        if (escaped) escaped = false;
        else if (ch === '\\') escaped = true;
        else if (ch === '"') break;
      } else if (ch === "'") {
        if (content[i + 1] === "'") {
          i += 2;
          continue;
        }
        break;
      }
      i += 1;
    }
    if (i >= content.length) return null;
    const rawKey = content.slice(0, i + 1);
    let rest = content.slice(i + 1);
    let ws = 0;
    while (ws < rest.length && rest[ws] === ' ') ws += 1;
    if (rest[ws] !== ':') return null;
    const afterColon = rest.slice(ws + 1);
    if (afterColon.length > 0 && afterColon[0] !== ' ' && afterColon[0] !== '\t') return null;
    const key = quote === '"' ? parseDoubleQuotedYaml(rawKey) : parseSingleQuotedYaml(rawKey);
    return { key, rest: afterColon.trimStart() };
  }
  if (content.startsWith('- ') || content === '-' || content.startsWith('[') || content.startsWith('{')) {
    return null;
  }
  for (let i = 0; i < content.length; i += 1) {
    if (content[i] === ':') {
      const next = content[i + 1];
      if (next === undefined || next === ' ' || next === '\t') {
        const key = content.slice(0, i).trim();
        if (!key) return null;
        if (key === '<<') {
          throw new SyntaxError('YAML merge keys (<<) are not supported');
        }
        rejectDangerousYamlSyntax(key);
        return { key, rest: content.slice(i + 1).trimStart() };
      }
    }
  }
  return null;
}

function parseBlockScalarHeader(text) {
  const cleaned = stripYamlInlineComment(text).trim();
  const match = /^([|>])(?:([+-])([1-9])?|([1-9])([+-])?)?$/.exec(cleaned);
  if (!match) return null;
  const style = match[1];
  const chomp = match[2] ?? match[5] ?? '';
  const indentDigit = match[3] ?? match[4] ?? '';
  return {
    style,
    chomp: chomp === '-' ? 'strip' : (chomp === '+' ? 'keep' : 'clip'),
    explicitIndent: indentDigit ? Number.parseInt(indentDigit, 10) : null,
  };
}

function isSequenceLine(trimmed) {
  return trimmed === '-' || trimmed.startsWith('- ') || trimmed.startsWith('-\t');
}

function parseYamlFlow(text, budget, depth) {
  let pos = 0;

  function skipWs() {
    while (pos < text.length && (text[pos] === ' ' || text[pos] === '\t' || text[pos] === '\n' || text[pos] === '\r')) {
      pos += 1;
    }
  }

  function readQuoted() {
    const quote = text[pos];
    const start = pos;
    pos += 1;
    let escaped = false;
    while (pos < text.length) {
      const ch = text[pos];
      if (quote === '"') {
        if (escaped) escaped = false;
        else if (ch === '\\') escaped = true;
        else if (ch === '"') {
          pos += 1;
          return parseDoubleQuotedYaml(text.slice(start, pos));
        }
      } else if (ch === "'") {
        if (text[pos + 1] === "'") {
          pos += 2;
          continue;
        }
        pos += 1;
        return parseSingleQuotedYaml(text.slice(start, pos));
      }
      pos += 1;
    }
    throw new SyntaxError('unterminated quoted string in YAML flow collection');
  }

  function readPlainUntil(stopChars) {
    const start = pos;
    while (pos < text.length && !stopChars.includes(text[pos])) {
      pos += 1;
    }
    return text.slice(start, pos).trim();
  }

  function parseNode(curDepth) {
    checkDepth(curDepth, budget);
    tickNode(budget);
    skipWs();
    if (pos >= text.length) throw new SyntaxError('unexpected end of YAML flow collection');
    const ch = text[pos];
    if (ch === '[') {
      pos += 1;
      const arr = [];
      skipWs();
      if (text[pos] === ']') {
        pos += 1;
        return arr;
      }
      while (pos < text.length) {
        skipWs();
        if (text[pos] === ']') {
          pos += 1;
          return arr;
        }
        arr.push(parseNode(curDepth + 1));
        skipWs();
        if (text[pos] === ',') {
          pos += 1;
          continue;
        }
        if (text[pos] === ']') {
          pos += 1;
          return arr;
        }
        throw new SyntaxError('expected "," or "]" in YAML flow array');
      }
      throw new SyntaxError('unterminated YAML flow array');
    }
    if (ch === '{') {
      pos += 1;
      const obj = {};
      skipWs();
      if (text[pos] === '}') {
        pos += 1;
        return obj;
      }
      while (pos < text.length) {
        skipWs();
        if (text[pos] === '}') {
          pos += 1;
          return obj;
        }
        let key;
        if (text[pos] === '"' || text[pos] === "'") {
          key = readQuoted();
        } else {
          key = readPlainUntil([':', ',', '}', ']']);
          if (!key) throw new SyntaxError('expected key in YAML flow mapping');
          if (key === '<<') throw new SyntaxError('YAML merge keys (<<) are not supported');
          rejectDangerousYamlSyntax(key);
        }
        skipWs();
        if (text[pos] !== ':') throw new SyntaxError('expected ":" in YAML flow mapping');
        pos += 1;
        const val = parseNode(curDepth + 1);
        setSafeProperty(obj, key, val);
        skipWs();
        if (text[pos] === ',') {
          pos += 1;
          continue;
        }
        if (text[pos] === '}') {
          pos += 1;
          return obj;
        }
        throw new SyntaxError('expected "," or "}" in YAML flow mapping');
      }
      throw new SyntaxError('unterminated YAML flow mapping');
    }
    if (ch === '"' || ch === "'") return readQuoted();
    const raw = readPlainUntil([',', ']', '}']);
    if (!raw) throw new SyntaxError('unexpected empty value in YAML flow collection');
    return parseYamlScalar(raw);
  }

  const value = parseNode(depth);
  skipWs();
  if (pos < text.length) {
    throw new SyntaxError('trailing content after YAML flow collection');
  }
  return value;
}

export function parseYaml(raw, maxBytes = MAX_AI_CONFIG_BYTES) {
  const src = assertValidSource(raw, maxBytes);
  const lines = src.split(/\r\n|\n|\r/);
  const budget = createBudget();
  let index = 0;

  function skipIgnored() {
    while (index < lines.length) {
      const line = lines[index];
      if (isBlankOrComment(line)) {
        index += 1;
        continue;
      }
      const trimmed = line.trim();
      if (countIndent(line) === 0 && (trimmed === '---' || trimmed.startsWith('--- '))) {
        index += 1;
        continue;
      }
      break;
    }
  }

  function isDocEnd(idx) {
    if (idx >= lines.length) return true;
    const line = lines[idx];
    return countIndent(line) === 0 && line.trim() === '...';
  }

  function nextSignificantLine(startIdx = index) {
    let i = startIdx;
    while (i < lines.length) {
      if (isBlankOrComment(lines[i])) {
        i += 1;
        continue;
      }
      if (isDocEnd(i)) return -1;
      return i;
    }
    return -1;
  }

  function consumeFlow(firstFragment) {
    let combined = stripYamlInlineComment(firstFragment).trim();
    let balance = 0;
    let inSingle = false;
    let inDouble = false;
    let escaped = false;

    const scan = (chunk) => {
      for (let i = 0; i < chunk.length; i += 1) {
        const ch = chunk[i];
        if (inDouble) {
          if (escaped) escaped = false;
          else if (ch === '\\') escaped = true;
          else if (ch === '"') inDouble = false;
          continue;
        }
        if (inSingle) {
          if (ch === "'") {
            if (chunk[i + 1] === "'") i += 1;
            else inSingle = false;
          }
          continue;
        }
        if (ch === '"') inDouble = true;
        else if (ch === "'") inSingle = true;
        else if (ch === '[' || ch === '{') balance += 1;
        else if (ch === ']' || ch === '}') balance -= 1;
      }
    };

    scan(combined);
    while (balance > 0 && index < lines.length) {
      const extra = stripYamlInlineComment(lines[index]).trim();
      index += 1;
      if (!extra) continue;
      combined += ` ${extra}`;
      scan(extra);
    }
    if (balance !== 0 || inSingle || inDouble) {
      throw new SyntaxError('unterminated YAML flow collection');
    }
    return combined;
  }

  function consumeBlockScalar(header, parentIndent) {
    const rawLines = [];
    let contentIndent = header.explicitIndent !== null
      ? parentIndent + header.explicitIndent
      : null;

    while (index < lines.length) {
      const line = lines[index];
      if (line.trim().length === 0) {
        rawLines.push(line);
        index += 1;
        continue;
      }
      const ind = countIndent(line);
      if (contentIndent === null) {
        if (ind <= parentIndent) break;
        contentIndent = ind;
      } else if (ind < contentIndent) {
        break;
      }
      rawLines.push(line);
      index += 1;
    }

    if (contentIndent === null) {
      return header.chomp === 'keep' ? '\n'.repeat(rawLines.length) : '';
    }

    const stripped = rawLines.map(line => (line.trim().length === 0 ? '' : line.slice(contentIndent)));
    let trailingBlankCount = 0;
    while (trailingBlankCount < stripped.length && stripped[stripped.length - 1 - trailingBlankCount] === '') {
      trailingBlankCount += 1;
    }
    const core = stripped.slice(0, stripped.length - trailingBlankCount);

    let body;
    if (header.style === '|') {
      body = core.join('\n');
    } else {
      body = '';
      let prevNormal = false;
      let pendingBlanks = 0;
      for (const line of core) {
        if (line === '') {
          pendingBlanks += 1;
          continue;
        }
        const moreIndented = line.startsWith(' ') || line.startsWith('\t');
        if (body.length > 0) {
          if (pendingBlanks > 0) {
            body += '\n'.repeat(pendingBlanks + (moreIndented || !prevNormal ? 1 : 0));
          } else if (moreIndented || !prevNormal) {
            body += '\n';
          } else {
            body += ' ';
          }
        }
        pendingBlanks = 0;
        body += line;
        prevNormal = !moreIndented;
      }
    }

    if (header.chomp === 'strip') return body;
    if (header.chomp === 'keep') {
      return body + '\n'.repeat(1 + trailingBlankCount);
    }
    return core.length === 0 ? '' : `${body}\n`;
  }

  function consumePlainContinuation(firstText, minIndent) {
    let out = stripYamlInlineComment(firstText).trim();
    if (out.startsWith('"') || out.startsWith("'")) {
      return parseYamlScalar(out);
    }
    while (index < lines.length) {
      const line = lines[index];
      if (isBlankOrComment(line)) break;
      if (isDocEnd(index)) break;
      const ind = countIndent(line);
      if (ind < minIndent) break;
      const trimmed = line.slice(ind);
      if (isSequenceLine(trimmed) || splitYamlKeyValue(trimmed)) break;
      out += ` ${stripYamlInlineComment(trimmed).trim()}`;
      index += 1;
    }
    return parseYamlScalar(out);
  }

  function parseInlineOrNestedValue(rest, parentIndent, depth) {
    const cleaned = stripYamlInlineComment(rest).trim();
    if (cleaned === '') {
      const nextIdx = nextSignificantLine();
      if (nextIdx === -1) return null;
      const nextIndent = countIndent(lines[nextIdx]);
      const nextTrimmed = lines[nextIdx].slice(nextIndent);
      if (nextIndent > parentIndent) {
        index = nextIdx;
        return parseBlock(nextIndent, depth + 1);
      }
      if (nextIndent === parentIndent && isSequenceLine(nextTrimmed)) {
        index = nextIdx;
        return parseSequence(parentIndent, depth + 1);
      }
      return null;
    }
    const blockHeader = parseBlockScalarHeader(rest);
    if (blockHeader) {
      return consumeBlockScalar(blockHeader, parentIndent);
    }
    if (cleaned.startsWith('[') || cleaned.startsWith('{')) {
      const flowText = consumeFlow(rest);
      return parseYamlFlow(flowText, budget, depth + 1);
    }
    return consumePlainContinuation(rest, parentIndent + 1);
  }

  function parseMapping(mapIndent, depth, initialEntry = null) {
    checkDepth(depth, budget);
    tickNode(budget);
    const obj = {};
    if (initialEntry) {
      const val = parseInlineOrNestedValue(initialEntry.rest, mapIndent, depth);
      setSafeProperty(obj, initialEntry.key, val);
    }
    while (true) {
      const nextIdx = nextSignificantLine();
      if (nextIdx === -1) break;
      const ind = countIndent(lines[nextIdx]);
      if (ind < mapIndent) break;
      if (ind > mapIndent) {
        throw new SyntaxError(`unexpected YAML indentation at line ${nextIdx + 1}`);
      }
      const content = lines[nextIdx].slice(ind);
      if (isSequenceLine(content)) break;
      const kv = splitYamlKeyValue(content);
      if (!kv) {
        throw new SyntaxError(`expected YAML mapping entry at line ${nextIdx + 1}`);
      }
      index = nextIdx + 1;
      const val = parseInlineOrNestedValue(kv.rest, mapIndent, depth);
      setSafeProperty(obj, kv.key, val);
    }
    return obj;
  }

  function parseSequence(seqIndent, depth) {
    checkDepth(depth, budget);
    tickNode(budget);
    const arr = [];
    while (true) {
      const nextIdx = nextSignificantLine();
      if (nextIdx === -1) break;
      const ind = countIndent(lines[nextIdx]);
      if (ind < seqIndent) break;
      if (ind > seqIndent) {
        throw new SyntaxError(`unexpected YAML sequence indentation at line ${nextIdx + 1}`);
      }
      const content = lines[nextIdx].slice(ind);
      if (!isSequenceLine(content)) break;
      index = nextIdx + 1;
      const afterDash = content.slice(1);
      let extraSpaces = 0;
      while (extraSpaces < afterDash.length && afterDash[extraSpaces] === ' ') {
        extraSpaces += 1;
      }
      const rest = afterDash.slice(extraSpaces);
      const itemIndent = seqIndent + 1 + extraSpaces;
      const cleaned = stripYamlInlineComment(rest).trim();
      if (cleaned === '') {
        const subIdx = nextSignificantLine();
        if (subIdx === -1) {
          arr.push(null);
        } else {
          const subIndent = countIndent(lines[subIdx]);
          if (subIndent > seqIndent) {
            index = subIdx;
            arr.push(parseBlock(subIndent, depth + 1));
          } else {
            arr.push(null);
          }
        }
        continue;
      }
      const blockHeader = parseBlockScalarHeader(rest);
      if (blockHeader) {
        arr.push(consumeBlockScalar(blockHeader, seqIndent));
        continue;
      }
      if (cleaned.startsWith('[') || cleaned.startsWith('{')) {
        const flowText = consumeFlow(rest);
        arr.push(parseYamlFlow(flowText, budget, depth + 1));
        continue;
      }
      if (isSequenceLine(rest)) {
        // Inline nested sequence: `- - item`
        lines[nextIdx] = ' '.repeat(itemIndent) + rest;
        index = nextIdx;
        arr.push(parseSequence(itemIndent, depth + 1));
        continue;
      }
      const kv = splitYamlKeyValue(rest);
      if (kv) {
        arr.push(parseMapping(itemIndent, depth + 1, kv));
        continue;
      }
      arr.push(consumePlainContinuation(rest, itemIndent));
    }
    return arr;
  }

  function parseBlock(indent, depth) {
    checkDepth(depth, budget);
    const nextIdx = nextSignificantLine();
    if (nextIdx === -1) return {};
    index = nextIdx;
    const ind = countIndent(lines[index]);
    if (ind < indent) return null;
    const content = lines[index].slice(ind);
    if (isSequenceLine(content)) {
      return parseSequence(ind, depth);
    }
    if (splitYamlKeyValue(content)) {
      return parseMapping(ind, depth);
    }
    const cleaned = stripYamlInlineComment(content).trim();
    if (cleaned.startsWith('[') || cleaned.startsWith('{')) {
      index += 1;
      const flowText = consumeFlow(content);
      return parseYamlFlow(flowText, budget, depth);
    }
    index += 1;
    return consumePlainContinuation(content, ind + 1);
  }

  skipIgnored();
  if (nextSignificantLine() === -1) return {};
  const result = parseBlock(0, 0);
  const trailing = nextSignificantLine();
  if (trailing !== -1) {
    throw new SyntaxError(`unexpected trailing YAML content at line ${trailing + 1}`);
  }
  return result;
}
