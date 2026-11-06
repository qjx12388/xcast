import test from 'node:test';
import assert from 'node:assert/strict';
import React from './node_modules/react/index.js';
import { Action, ActionPanel, Detail, List, ViewSession } from './sdk.mjs';

test('custom detail and metadata components render hooks and update dynamically', async () => {
  const views = [];
  function MetadataSlot({ value }) {
    const [suffix] = React.useState('');
    return React.createElement(Detail.Metadata, null,
      React.createElement(Detail.Metadata.Label, { title: 'Status', text: `${value}${suffix}` }));
  }
  function Screen() {
    const [value, setValue] = React.useState('Initial');
    return React.createElement(List, null,
      React.createElement(List.Item, { title: 'Record', detail: React.createElement(List.Item.Detail, {
        markdown: `# ${value}`, metadata: React.createElement(MetadataSlot, { value }),
      }), actions: React.createElement(ActionPanel, null,
        React.createElement(Action, { title: 'Update', onAction: () => setValue('Updated') })) }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.deepEqual(views.at(-1).items[0].detail, {
      markdown: '# Initial', metadata: [{ kind: 'label', title: 'Status', text: 'Initial' }],
    });
    await session.action('1');
    assert.deepEqual(views.at(-1).items[0].detail, {
      markdown: '# Updated', metadata: [{ kind: 'label', title: 'Status', text: 'Updated' }],
    });
  } finally { session.stop(); }
});

test('custom search accessory renders dropdown options and callback state', async () => {
  const views = [];
  function Accessory() {
    const [value, setValue] = React.useState('all');
    return React.createElement(List.Dropdown, { tooltip: 'Category', value, onChange: setValue },
      React.createElement(List.Dropdown.Item, { value: 'all', title: 'All' }),
      React.createElement(List.Dropdown.Item, { value: 'books', title: 'Books' }));
  }
  function Screen() {
    return React.createElement(List, { searchBarAccessory: React.createElement(Accessory) },
      React.createElement(List.Item, { title: 'Result' }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.deepEqual(views.at(-1).searchBarAccessory, { tooltip: 'Category', value: 'all', options: [
      { value: 'all', title: 'All' }, { value: 'books', title: 'Books' },
    ] });
    await session.selectDropdown('books');
    assert.equal(views.at(-1).searchBarAccessory.value, 'books');
  } finally { session.stop(); }
});

test('custom list root actions render and coexist with item actions', async () => {
  const views = [];
  function RootActions({ onRun }) {
    const [title] = React.useState('Root action');
    return React.createElement(ActionPanel, null,
      React.createElement(Action, { title, onAction: onRun }));
  }
  let runs = 0;
  function Screen() {
    return React.createElement(List, {
      actions: React.createElement(RootActions, { onRun: () => { runs += 1; } }),
    }, React.createElement(List.Item, {
      title: 'Result', actions: React.createElement(ActionPanel, null,
        React.createElement(Action, { title: 'Item action', onAction: () => {} })),
    }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.equal(views.at(-1).actions[0].title, 'Root action');
    assert.equal(views.at(-1).items[0].actions[0].title, 'Item action');
    await session.action('1');
    assert.equal(runs, 1);
  } finally { session.stop(); }
});

test('custom empty-view actions render through the live React slot', async () => {
  let runs = 0;
  function EmptyActions() {
    return React.createElement(ActionPanel, null,
      React.createElement(Action, { title: 'Retry', onAction: () => { runs += 1; } }));
  }
  function Screen() {
    return React.createElement(List, null,
      React.createElement(List.EmptyView, {
        title: 'Nothing', actions: React.createElement(EmptyActions),
      }));
  }
  const session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    assert.equal(session.snapshot().empty, 'Nothing');
    assert.equal(session.snapshot().actions[0].title, 'Retry');
    await session.action('1');
    assert.equal(runs, 1);
  } finally { session.stop(); }
});

test('action style and autoFocus survive the host action snapshot', async () => {
  const views = [];
  function Screen() {
    return React.createElement(List, {
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action, {
          title: 'Delete', style: Action.Style.Destructive, autoFocus: true, onAction: () => {},
        })),
    }, React.createElement(List.Item, { title: 'Record' }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.deepEqual(views.at(-1).actions.map(({ title, style, autoFocus }) => ({ title, style, autoFocus })), [
      { title: 'Delete', style: 'destructive', autoFocus: true },
    ]);
  } finally { session.stop(); }
});

test('list accessories preserve Raycast metadata and legacy text values', async () => {
  const views = [];
  function Screen() {
    return React.createElement(List, null,
      React.createElement(List.Item, {
        title: 'Record',
        accessories: [
          'legacy',
          { icon: 'Circle', text: 'Ready', tooltip: 'Current state', color: '#00ff00' },
          { tag: { value: 'New', color: '#ff00ff' } },
        ],
      }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    const item = views.at(-1).items[0];
    assert.deepEqual(item.accessories, ['legacy', 'Ready', 'New']);
    assert.deepEqual(item.accessory_data, [
      { text: 'legacy' },
      { icon: 'Circle', text: 'Ready', tooltip: 'Current state', color: '#00ff00' },
      { tag: { value: 'New', color: '#ff00ff' } },
    ]);
  } finally { session.stop(); }
});
