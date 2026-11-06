import test from 'node:test';
import assert from 'node:assert/strict';
import React from './node_modules/react/index.js';
import { Color, Icon, List, ViewSession } from './sdk.mjs';

test('List preserves title/subtitle tooltips and accessory icons in live snapshots', async () => {
  const session = new ViewSession(() => React.createElement(List, null,
    React.createElement(List.Item, {
      title: { value: 'Visible title', tooltip: 'Title explanation' },
      subtitle: { value: 'Visible subtitle', tooltip: 'Subtitle explanation' },
      accessoryIcon: { source: Icon.Checkmark, tintColor: Color.Green },
    })), {}, () => {});
  try {
    await session.start();
    const item = session.snapshot().items[0];
    assert.equal(item.title, 'Visible title');
    assert.equal(item.subtitle, 'Visible subtitle');
    assert.equal(item.titleTooltip, 'Title explanation');
    assert.equal(item.subtitleTooltip, 'Subtitle explanation');
    assert.equal(item.accessory_icon, Icon.Checkmark);
    assert.equal(item.accessory_icon_tint, Color.Green);
  } finally { session.stop(); }
});

test('EmptyView retains its image when filtering removes the last item', async () => {
  const session = new ViewSession(() => React.createElement(List, null,
    React.createElement(List.EmptyView, { title: 'Empty', icon: { source: 'empty.png', fallback: Icon.Circle } }),
    React.createElement(List.Item, { title: 'Only item' })), {}, () => {});
  try {
    await session.start();
    assert.equal(session.snapshot().emptyIcon, undefined);
    await session.search('absent');
    assert.equal(session.snapshot().emptyIcon.icon, 'empty.png');
    assert.equal(session.snapshot().emptyIcon.icon_fallback, Icon.Circle);
  } finally { session.stop(); }
});
