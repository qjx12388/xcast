import test from 'node:test';
import assert from 'node:assert/strict';
import { Color, Icon } from './constants.mjs';
import { Image, ImageMask } from './sdk.mjs';

test('Color and Icon expose Raycast 2.10.1 values', () => {
  assert.deepEqual(Color, {
    Blue: 'raycast-blue', Green: 'raycast-green', Magenta: 'raycast-magenta',
    Orange: 'raycast-orange', Purple: 'raycast-purple', Red: 'raycast-red', Yellow: 'raycast-yellow',
    PrimaryText: 'raycast-primary-text', SecondaryText: 'raycast-secondary-text',
  });
  for (const [name, value] of [
    ['Circle', 'circle-16'], ['Document', 'blank-document-16'], ['Gear', 'cog-16'],
    ['CopyClipboard', 'copy-clipboard-16'], ['Xmark', 'xmark-16'],
  ]) assert.equal(Icon[name], value);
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
