import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import React from './node_modules/react/index.js';
import { Action, ActionPanel, Detail, Form, ViewSession, configureRuntime, LocalStorage, useNavigation } from './sdk.mjs';

async function isolated(run) {
  const directory = await mkdtemp(join(tmpdir(), 'xcast-form-persistence-'));
  const previous = process.env.XCAST_DATA_DIR;
  process.env.XCAST_DATA_DIR = directory;
  configureRuntime({ root: join(directory, 'extension'), command: { name: 'forms' }, send() {} });
  try { await run(directory); }
  finally {
    if (previous === undefined) delete process.env.XCAST_DATA_DIR;
    else process.env.XCAST_DATA_DIR = previous;
    await rm(directory, { recursive: true, force: true });
  }
}

test('Form storeValue restores form and search dropdown values after a worker restart', () => isolated(async () => {
  let submitted;
  function Screen() {
    return React.createElement(Form, { actions: React.createElement(ActionPanel, null,
      React.createElement(Action.SubmitForm, { onSubmit: values => { submitted = values; } })) },
    React.createElement(Form.TextField, { id: 'name', defaultValue: 'initial', storeValue: true }),
    React.createElement(Form.Dropdown, { id: 'region', defaultValue: 'us', storeValue: true },
      React.createElement(Form.Dropdown.Item, { value: 'us', title: 'US' }),
      React.createElement(Form.Dropdown.Item, { value: 'eu', title: 'EU' })));
  }
  const first = new ViewSession(Screen, {}, () => {});
  await first.start();
  await first.field('name', 'Ada');
  await first.field('region', 'eu');
  await first.action('1');
  assert.deepEqual(submitted, { name: 'Ada', region: 'eu' });
  first.stop();

  const second = new ViewSession(Screen, {}, () => {});
  await second.start();
  assert.equal(second.snapshot().fields.find(field => field.id === 'name').value, 'Ada');
  assert.equal(second.snapshot().fields.find(field => field.id === 'region').value, 'eu');
  second.stop();
  const stored = await LocalStorage.allItems();
  assert.equal(typeof stored['@xcast/form/forms/text/name'], 'string');
  assert.equal(typeof stored['@xcast/form/forms/dropdown/region'], 'string');
}));

test('enableDrafts preserves a popped form while non-draft forms reset', () => isolated(async () => {
  async function run(enableDrafts) {
    let navigation;
    const FormPage = () => React.createElement(Form, { enableDrafts, actions: React.createElement(ActionPanel, null,
      React.createElement(Action, { title: 'Back', onAction: () => navigation.pop() })) },
    React.createElement(Form.TextField, { id: 'draft', defaultValue: 'initial' }));
    function Screen() {
      const nav = useNavigation();
      navigation = nav;
      return React.createElement(List, { actions: React.createElement(ActionPanel, null,
        React.createElement(Action, { title: 'Open', onAction: () => navigation.push(React.createElement(FormPage)) })) },
      React.createElement(List.Item, { title: 'Open' }));
    }
    function PublicRoot() {
      const nav = useNavigation();
      navigation = nav;
      return React.createElement(Detail, { markdown: 'root', actions: React.createElement(ActionPanel, null,
        React.createElement(Action, { title: 'Open', onAction: () => nav.push(React.createElement(FormPage)) })) },
      null);
    }
    const session = new ViewSession(PublicRoot, {}, () => {});
    await session.start();
    await session.action('1');
    await session.field('draft', 'changed');
    await session.action('1');
    await session.action('1');
    const value = session.snapshot().fields.find(field => field.id === 'draft').value;
    session.stop();
    return value;
  }
  assert.equal(await run(true), 'changed');
  assert.equal(await run(false), 'initial');
}));

test('enableDrafts restores drafts after a worker restart and clears them after submit', () => isolated(async () => {
  function Screen({ onSubmit }) {
    return React.createElement(Form, {
      enableDrafts: true,
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action.SubmitForm, { onSubmit })),
    }, React.createElement(Form.TextField, { id: 'name', defaultValue: 'initial' }));
  }

  const first = new ViewSession(() => React.createElement(Screen, { onSubmit: () => {} }), {}, () => {});
  await first.start();
  await first.field('name', 'Ada');
  first.stop();

  const second = new ViewSession(() => React.createElement(Screen, { onSubmit: () => {} }), {}, () => {});
  await second.start();
  assert.equal(second.snapshot().fields.find(field => field.id === 'name').value, 'Ada');
  await second.action('1');
  second.stop();

  const third = new ViewSession(() => React.createElement(Screen, { onSubmit: () => {} }), {}, () => {});
  await third.start();
  assert.equal(third.snapshot().fields.find(field => field.id === 'name').value, 'initial');
  third.stop();
}));

test('enableDrafts keeps the draft when submit fails', () => isolated(async () => {
  function Screen() {
    return React.createElement(Form, {
      enableDrafts: true,
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action.SubmitForm, { onSubmit: () => { throw new Error('offline'); } })),
    }, React.createElement(Form.TextField, { id: 'name', defaultValue: 'initial' }));
  }

  const first = new ViewSession(Screen, {}, () => {});
  await first.start();
  await first.field('name', 'Ada');
  await assert.rejects(() => first.action('1'), /offline/);
  first.stop();

  const second = new ViewSession(Screen, {}, () => {});
  await second.start();
  assert.equal(second.snapshot().fields.find(field => field.id === 'name').value, 'Ada');
  second.stop();
}));

test('enableDrafts keeps the draft when onSubmit returns false', () => isolated(async () => {
  function Screen() {
    return React.createElement(Form, {
      enableDrafts: true,
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action.SubmitForm, { onSubmit: () => false })),
    }, React.createElement(Form.TextField, { id: 'name', defaultValue: 'initial' }));
  }

  const first = new ViewSession(Screen, {}, () => {});
  await first.start();
  await first.field('name', 'Ada');
  await first.action('1');
  first.stop();

  const second = new ViewSession(Screen, {}, () => {});
  await second.start();
  assert.equal(second.snapshot().fields.find(field => field.id === 'name').value, 'Ada');
  second.stop();
}));
