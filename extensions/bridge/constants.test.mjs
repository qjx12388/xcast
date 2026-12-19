import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Color, Icon } from './constants.mjs';
import { Image, ImageMask } from './sdk.mjs';

const iconsDir = join(dirname(fileURLToPath(import.meta.url)), 'icons');

test('Color and Icon expose Raycast 2.18.1 values and SVG assets', () => {
  assert.deepEqual(Color, {
    Blue: 'raycast-blue',
    Brown: { light: '#8b5a2b', dark: '#c68b59', adjustContrast: false },
    Green: 'raycast-green', Magenta: 'raycast-magenta',
    Orange: 'raycast-orange', Purple: 'raycast-purple', Red: 'raycast-red', Yellow: 'raycast-yellow',
    PrimaryText: 'raycast-primary-text', SecondaryText: 'raycast-secondary-text',
  });
  for (const [name, value] of [
    ['Circle', 'circle-16'], ['Document', 'blank-document-16'], ['Gear', 'cog-16'],
    ['CopyClipboard', 'copy-clipboard-16'], ['Xmark', 'xmark-16'],
    ['Avocado', 'avacado-16'], ['Brain', 'brain-16'], ['GitBranch', 'git-branch-16'],
    ['Robot', 'robot-16'], ['WindowTopLeft', 'window-top-left-16'], ['Wrench', 'wrench-16'],
  ]) assert.equal(Icon[name], value);
  assert.equal(Object.keys(Icon).length, 563);
  for (const value of new Set(Object.values(Icon))) {
    const svg = readFileSync(join(iconsDir, `${value}.svg`), 'utf8');
    assert.ok(svg.includes('<svg'), `missing <svg in ${value}.svg`);
  }
  assert.equal(Object.isFrozen(Color), true);
  assert.equal(Object.isFrozen(Icon), true);
});

test('ImageLike object combinations preserve source, fallback, mask and tint', () => {
  assert.deepEqual(Image.Mask, { Circle: 'circle', RoundedRectangle: 'roundedRectangle' });
  assert.equal(ImageMask, Image.Mask);
  const imageLike = {
    source: { light: 'light.png', dark: 'dark.png' },
    fallback: { light: 'fallback-light.png', dark: 'fallback-dark.png' },
    mask: Image.Mask.Circle,
    tintColor: { light: '#ff00ff', dark: '#00ffff', adjustContrast: true },
  };
  assert.equal(imageLike.source.light, 'light.png');
  assert.equal(imageLike.source.dark, 'dark.png');
  assert.equal(imageLike.fallback.dark, 'fallback-dark.png');
  assert.equal(imageLike.mask, 'circle');
  assert.deepEqual(imageLike.tintColor, { light: '#ff00ff', dark: '#00ffff', adjustContrast: true });
});
