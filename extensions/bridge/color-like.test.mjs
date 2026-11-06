import test from 'node:test';
import assert from 'node:assert/strict';
import React from './node_modules/react/index.js';
import {
  Color, Detail, Grid, List, configureRuntime, renderView,
} from './sdk.mjs';

test('ColorLike appearance variants survive list accessories and metadata', () => {
  configureRuntime({ appearance: 'light', send() {} });
  const light = renderView(() => React.createElement(List, null,
    React.createElement(List.Item, { title: 'Light', accessories: [{
      text: { value: 'READY', color: { light: Color.Green, dark: Color.Red } },
      tag: { value: 'TAG', color: { light: Color.Blue, dark: Color.Orange } },
      color: { light: Color.Purple, dark: Color.Yellow },
    }] }),
  ));
  assert.deepEqual(light.items[0].accessory_data, [{
    text: 'READY', color: Color.Green, tag: { value: 'TAG', color: Color.Blue }, color: Color.Purple,
  }]);
  const metadata = renderView(() => React.createElement(Detail, { markdown: 'Body',
    metadata: React.createElement(Detail.Metadata, null,
      React.createElement(Detail.Metadata.Label, {
        title: 'State', text: { value: 'Ready', color: { light: Color.Green, dark: Color.Red } },
      }),
      React.createElement(Detail.Metadata.TagList, { title: 'Tags' },
        React.createElement(Detail.Metadata.TagList.Item, {
          text: 'Run', color: { light: Color.Blue, dark: Color.Orange },
        }))) }));
  assert.deepEqual(metadata.metadata, [
    { kind: 'label', title: 'State', text: 'Ready', text_color: Color.Green },
    { kind: 'tags', title: 'Tags', tags: ['Run'], tag_items: [{ text: 'Run', color: Color.Blue }] },
  ]);

  configureRuntime({ appearance: 'dark', send() {} });
  const dark = renderView(() => React.createElement(List, null,
    React.createElement(List.Item, {
      title: 'Dark', accessories: [{ text: { value: 'READY', color: { light: Color.Green, dark: Color.Red } } }],
    }),
  ));
  assert.deepEqual(dark.items[0].accessory_data, [{ text: 'READY', color: Color.Red }]);
});

test('ColorLike appearance variants survive Grid content colors', () => {
  configureRuntime({ appearance: 'dark', send() {} });
  const view = renderView(() => React.createElement(Grid, null,
    React.createElement(Grid.Item, {
      title: 'Tile', content: { value: 'tile.png', color: { light: Color.Green, dark: Color.Orange } },
    }),
  ));
  assert.equal(view.items[0].content_color, Color.Orange);
});
