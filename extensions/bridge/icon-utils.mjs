import { Color, Icon, environment } from './sdk.mjs';

const colors = {
  [Color.Blue]: '#4a9fff', [Color.Green]: '#4ecb71', [Color.Magenta]: '#d663d8',
  [Color.Orange]: '#f3a449', [Color.Purple]: '#a986ef', [Color.Red]: '#f36b6b',
  [Color.Yellow]: '#e9cf62', [Color.PrimaryText]: '#f2f4f8', [Color.SecondaryText]: '#9da5b5',
};
function xml(value) {
  return String(value).replace(/[&<>"']/g, char => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&apos;' })[char]);
}
const paint = value => xml(colors[value] ?? value);
const asset = svg => `data:image/svg+xml,${encodeURIComponent(svg)}`;

export function getProgressIcon(progress, color = Color.Red, options = {}) {
  const background = options.background || (environment.appearance === 'light' ? 'black' : 'white');
  const opacity = options.backgroundOpacity ?? 0.1;
  let arc = '';
  if (progress > 0 && progress < 1) {
    const angle = (progress * 360 - 90) * Math.PI / 180;
    arc = `<path d="M ${50 + 40 * Math.cos(angle)} ${50 + 40 * Math.sin(angle)} A 40 40 0 ${progress > 0.5 ? 1 : 0} 0 50 10" stroke="${paint(color)}" stroke-width="10" fill="none"/>`;
  }
  return asset(`<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><circle cx="50" cy="50" r="40" stroke-width="10" stroke="${paint(progress < 1 ? background : color)}" opacity="${xml(progress < 1 ? opacity : 1)}" fill="none"/>${arc}</svg>`);
}

export function getFavicon(url, options = {}) {
  try {
    const parsed = typeof url === 'string' ? new URL(url.startsWith('http') ? url : `https://${url}`) : url;
    if (!parsed?.hostname) return Icon.Link;
    const hostname = encodeURIComponent(parsed.hostname);
    const fallback = options.fallback ?? Icon.Link;
    const mask = options.mask;
    const size = encodeURIComponent(options.size ?? 64);
    switch (process.env.FAVICON_PROVIDER ?? 'duckduckgo') {
      case 'none': case 'apple': return { source: fallback, mask };
      case 'google': return { source: `https://www.google.com/s2/favicons?sz=${size}&domain=${hostname}`, fallback, mask };
      case 'raycast': case 'legacy': return { source: `https://api.ray.so/favicon?url=${hostname}&size=${size}`, fallback, mask };
      case 'duckDuckGo':
      case 'duckduckgo':
      default: return { source: `https://icons.duckduckgo.com/ip3/${hostname}.ico`, fallback, mask };
    }
  } catch { return Icon.Link; }
}

const avatarColors = ['#DC829A', '#D64854', '#D47600', '#D36CDD', '#52A9E4', '#7871E8', '#70920F',
  '#43B93A', '#EB6B3E', '#26B795', '#D85A9B', '#A067DC', '#BD9500', '#5385D9'];

function shiftedColor(hex, delta) {
  if (!/^#(?:[\da-f]{3}|[\da-f]{6})$/i.test(hex)) throw new Error(`Malformed hex color: ${hex}`);
  const digits = hex.length === 4 ? [...hex.slice(1)].map(char => char + char).join('') : hex.slice(1);
  const [r, g, b] = [0, 2, 4].map(index => parseInt(digits.slice(index, index + 2), 16) / 255);
  const max = Math.max(r, g, b), min = Math.min(r, g, b), range = max - min;
  const lightness = (max + min) / 2;
  const saturation = range === 0 ? 0 : range / (1 - Math.abs(2 * lightness - 1));
  let hue = range === 0 ? 0 : max === r ? ((g - b) / range) % 6 : max === g ? (b - r) / range + 2 : (r - g) / range + 4;
  hue = (Math.round(hue * 60) + 360) % 360;
  return `hsl(${hue},${+(saturation * 100).toFixed(1)}%,${Math.max(0, Math.min(100, +(lightness * 100).toFixed(1) + delta))}%)`;
}

export function getAvatarIcon(name, options = {}) {
  const words = name.trim().split(' ');
  const initials = [...words[0]][0] ?? '';
  const letters = initials + (words.length > 1 ? [...words.at(-1)][0] ?? '' : '');
  const sum = [...letters].reduce((total, letter) => total + letter.charCodeAt(0), 0);
  const background = options.background || avatarColors[sum % avatarColors.length];
  const gradient = options.gradient !== false;
  const defs = gradient ? `<defs><linearGradient id="avatar" x1="0.25" x2="0.75" y1="0" y2="1"><stop offset="0%" stop-color="${paint(shiftedColor(background, 12))}"/><stop offset="50%" stop-color="${paint(background)}"/><stop offset="100%" stop-color="${paint(shiftedColor(background, -12))}"/></linearGradient></defs>` : '';
  const text = letters ? `<text x="50" y="80" font-size="49" font-family="Inter, sans-serif" text-anchor="middle" fill="white">${xml(letters.toUpperCase())}</text>` : '';
  return asset(`<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">${defs}<circle cx="50" cy="50" r="50" fill="${gradient ? 'url(#avatar)' : paint(background)}"/>${text}</svg>`);
}
