import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, mkdir, symlink, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawn } from 'node:child_process';
import React from './node_modules/react/index.js';
import { FormValidation, useCachedPromise, useCachedState, useForm, useLocalStorage, usePromise } from './utils.mjs';
import { LocalStorage } from './sdk.mjs';
import { Action, ActionPanel, ActionPanelItem, ActionPanelSection, ActionPanelSubmenu, AI, Alert, AlertActionStyle, BrowserExtension, Cache, Clipboard, Color, CopyToClipboardAction, Detail, Form, FormCheckbox, FormDatePicker, FormDropdown, FormDropdownItem, FormDropdownSection, FormSeparator, FormTagPicker, FormTagPickerItem, FormTextArea, FormTextField, Grid, Icon, Image, ImageMask, Keyboard, LaunchType, List, ListItem, ListSection, MenuBarExtra, OAuth, OpenAction, OpenInBrowserAction, OpenWithAction, PasteAction, PopToRootType, PushAction, ShowInFinderAction, SubmitFormAction, Toast, ToastStyle, TrashAction, WindowManagement, captureException, captureMemorySnapshot, clearSearchBar, closeMainWindow, configureRuntime, confirmAlert, environment, getApplications, getDefaultApplication, getFrontmostApplication, getSelectedFinderItems, getSelectedText, getPreferenceValues, handleHostResult, handleToastAction, launchCommand, open, openCommandPreferences, openExtensionPreferences, popToRoot, preferences, randomId, render, renderView, showHUD, showInFinder, showToast, specialKeys, trash, unstable_AI, updateCommandMetadata, useActionPanel, useId, useUnstableAI, ViewSession } from './sdk.mjs';

test('BrowserExtension validates options and uses host calls', async () => {
  const calls = [];
  configureRuntime({ send(message) { calls.push(message); queueMicrotask(() => handleHostResult({ call_id: message.call_id, ok: true, value: message.method === 'browser_get_tabs' ? [] : '<main>ok</main>' })); } });
  assert.deepEqual(await BrowserExtension.getTabs(), []);
  assert.equal(await BrowserExtension.getContent({ cssSelector: 'main' }), '<main>ok</main>');
  assert.deepEqual(calls.map(call => call.method), ['browser_get_tabs', 'browser_get_content']);
  await assert.rejects(BrowserExtension.getContent({ format: 'markdown', cssSelector: 'main' }), TypeError);
  await assert.rejects(BrowserExtension.getContent({ tabId: -1 }), TypeError);
  assert.equal(environment.canAccess(BrowserExtension), process.env.XCAST_BROWSER_AVAILABLE === '1');
});

test('deprecated runtime exports retain their public identities and values', () => {
  assert.equal(ListItem, List.Item);
  assert.equal(ListSection, List.Section);
  assert.equal(OpenAction, Action.Open);
  assert.equal(OpenInBrowserAction, Action.OpenInBrowser);
  assert.equal(PasteAction, Action.Paste);
  assert.equal(PushAction, Action.Push);
  assert.equal(ShowInFinderAction, Action.ShowInFinder);
  assert.equal(SubmitFormAction, Action.SubmitForm);
  assert.equal(ToastStyle, Toast.Style);
  assert.deepEqual(Toast.Style, { Success: 'SUCCESS', Failure: 'FAILURE', Animated: 'ANIMATED' });
  assert.equal(unstable_AI, AI);
  configureRuntime({ manifest: { preferences: [{ name: 'region', default: 'west' }] }, command: { preferences: [] } });
  assert.equal(preferences.region, 'west');
  assert.deepEqual({ ...preferences }, { region: 'west' });
  assert.throws(() => render(null), TypeError);
});

test('preference editors request distinct host scopes', async () => {
  const calls = [];
  configureRuntime({ send(message) { calls.push(message); queueMicrotask(() => handleHostResult({ call_id: message.call_id, ok: true })); } });
  await openCommandPreferences();
  await openExtensionPreferences();
  assert.deepEqual(calls.map(({ method, payload }) => ({ method, payload })), [
    { method: 'open_preferences', payload: { scope: 'command' } },
    { method: 'open_preferences', payload: { scope: 'extension' } },
  ]);
});

test('List and Grid sections retain headings after filtering', async () => {
  for (const Component of [List, Grid]) {
    const session = new ViewSession(() => React.createElement(Component, null,
      React.createElement(Component.Section, { title: 'First', subtitle: 'Group A' },
        React.createElement(Component.Item, { title: 'Alpha' }),
        React.createElement(Component.Item, { title: 'Beta' })),
      React.createElement(Component.Section, { title: 'Second' },
        React.createElement(Component.Item, { title: 'Gamma' }))), {}, () => {});
    try {
      await session.start();
      assert.deepEqual(session.snapshot().items.map(({ section, sectionTitle, sectionSubtitle }) =>
        [section, sectionTitle, sectionSubtitle]),
      [[1, 'First', 'Group A'], [1, 'First', 'Group A'], [2, 'Second', '']]);
      await session.search('Gamma');
      assert.equal(session.snapshot().items[0].sectionTitle, 'Second');
      assert.equal(session.snapshot().items.length, 1);
    } finally { session.stop(); }
  }
});

test('List and Grid selection callbacks receive stable IDs and null for empty results', async () => {
  for (const Component of [List, Grid]) {
    const selections = [];
    const session = new ViewSession(() => React.createElement(Component, { onSelectionChange: id => selections.push(id) },
      React.createElement(Component.Item, { id: 'explicit', title: 'Alpha' }),
      React.createElement(Component.Item, { title: 'Beta' })), {}, () => {});
    try {
      await session.start();
      assert.deepEqual(session.snapshot().items.map(item => item.id), ['explicit', 'auto:1']);
      await session.selectItem('explicit');
      await session.selectItem('explicit');
      await session.selectItem('auto:1');
      await session.search('missing');
      await session.selectItem(null);
      await session.selectItem(null);
      assert.deepEqual(selections, ['explicit', 'auto:1', null]);
      await assert.rejects(session.selectItem('missing'), /unknown selected item/);
    } finally { session.stop(); }
  }
});

test('CreateQuicklink and CreateSnippet open prefilled native editors', async () => {
  const events = [];
  configureRuntime({ send: event => events.push(event) });
  const session = new ViewSession(() => React.createElement(List, null,
    React.createElement(List.Item, { title: 'Save', actions: React.createElement(ActionPanel, null,
      React.createElement(Action.CreateQuicklink, { quicklink: { link: 'https://example.com', name: 'Example' } }),
      React.createElement(Action.CreateSnippet, { snippet: { text: 'hello', name: 'Greeting' } })) })), {}, () => {});
  try {
    await session.start();
    assert.deepEqual(session.snapshot().items[0].actions.map(action => action.title),
      ['Create Quicklink', 'Create Snippet']);
    await session.action(session.snapshot().items[0].actions[0].id);
    await session.action(session.snapshot().items[0].actions[1].id);
    assert.deepEqual(events.filter(event => event.type === 'create_entry'), [
      { type: 'create_entry', kind: 'quicklink', name: 'Example', value: 'https://example.com' },
      { type: 'create_entry', kind: 'snippet', name: 'Greeting', value: 'hello' },
    ]);
  } finally { session.stop(); }
});

test('CreateQuicklink normalizes an Application object for the host protocol', async () => {
  const events = [];
  configureRuntime({ send: event => events.push(event) });
  const view = React.createElement(List, null,
    React.createElement(List.Item, {
      title: 'Save',
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action.CreateQuicklink, {
          quicklink: {
            link: 'https://example.com', name: 'Example',
            application: { name: 'Safari', path: '/Applications/Safari.app', bundleId: 'com.apple.Safari' },
          },
        }),
      ),
    }),
  );
  const session = new ViewSession(() => view, {}, () => {});
  try {
    await session.start();
    await session.action(session.snapshot().items[0].actions[0].id);
    assert.deepEqual(events.filter(event => event.type === 'create_entry'), [{
      type: 'create_entry', kind: 'quicklink', name: 'Example', value: 'https://example.com',
      application: '/Applications/Safari.app',
    }]);
  } finally { session.stop(); }
});

test('updateCommandMetadata forwards subtitle updates and clearing to the host', async () => {
  const calls = [];
  configureRuntime({ send(message) { calls.push(message); queueMicrotask(() => handleHostResult({ call_id: message.call_id, ok: true })); } });
  await updateCommandMetadata({ subtitle: 'Running' });
  await updateCommandMetadata({ subtitle: null });
  assert.deepEqual(calls.map(({ method, payload }) => ({ method, payload })), [
    { method: 'update_command_metadata', payload: { subtitle: 'Running' } },
    { method: 'update_command_metadata', payload: { subtitle: null } },
  ]);
  await assert.rejects(updateCommandMetadata({ subtitle: 4 }), TypeError);
});

test('deprecated randomId and specialKeys exports remain importable', () => {
  assert.match(randomId(), /^[0-9a-f-]{36}$/);
  assert.notEqual(randomId(), randomId());
  assert.equal(specialKeys.arrowDown, 'arrowDown');
  assert.equal(specialKeys.escape, 'escape');
  assert.equal(Object.keys(specialKeys).length, 16);
});

test('ActionPanel.Submenu opens nested actions and Escape returns to its parent', async () => {
  assert.equal(ActionPanelSubmenu, ActionPanel.Submenu);
  const calls = [];
  const session = new ViewSession(() => React.createElement(List, null,
    React.createElement(List.Item, { title: 'First', actions: React.createElement(ActionPanel, null,
      React.createElement(ActionPanel.Submenu, { title: 'Tools', onOpen: () => calls.push('open') },
        React.createElement(Action, { title: 'Run', onAction: () => calls.push('run') }),
        React.createElement(ActionPanel.Submenu, { title: 'More' },
          React.createElement(Action, { title: 'Nested', onAction: () => calls.push('nested') })))) }),
    React.createElement(List.Item, { title: 'Second', actions: React.createElement(ActionPanel, null,
      React.createElement(Action, { title: 'Other', onAction: () => calls.push('other') })) })), {}, () => {});
  try {
    await session.start();
    assert.deepEqual(session.snapshot().items.map(item => item.actions[0].title), ['Tools', 'Other']);
    await session.action(session.snapshot().items[0].actions[0].id);
    assert.deepEqual(session.submenu, { owner: 'item:0', depth: 1, path: ['Tools'] });
    assert.equal(session.snapshot().submenuOpen, true);
    assert.deepEqual(session.snapshot().submenuPath, ['Tools']);
    assert.deepEqual(session.snapshot().items[0].actions.map(action => action.title), ['Run', 'More']);
    assert.equal(session.snapshot().items[1].actions[0].title, 'Other');
    await session.action(session.snapshot().items[0].actions[1].id);
    assert.deepEqual(session.snapshot().submenuPath, ['Tools', 'More']);
    assert.equal(session.snapshot().items[0].actions[0].title, 'Nested');
    await session.action(session.snapshot().items[0].actions[0].id);
    assert.deepEqual(calls, ['open', 'nested']);
    await session.pop();
    assert.deepEqual(session.snapshot().items[0].actions.map(action => action.title), ['Run', 'More']);
    await session.pop();
    assert.equal(session.snapshot().submenuOpen, undefined);
    assert.equal(session.snapshot().submenuPath, undefined);
    assert.equal(session.snapshot().items[0].actions[0].title, 'Tools');
  } finally { session.stop(); }
});

test('changing selected item closes its action submenu', async () => {
  const session = new ViewSession(() => React.createElement(List, null,
    React.createElement(List.Item, { id: 'first', title: 'First', actions: React.createElement(ActionPanel.Submenu, { title: 'Tools' },
      React.createElement(Action, { title: 'Run', onAction() {} })) }),
    React.createElement(List.Item, { id: 'second', title: 'Second', actions: React.createElement(ActionPanel.Submenu, { title: 'Other' },
      React.createElement(Action, { title: 'Open', onAction() {} })) })), {}, () => {});
  try {
    await session.start();
    await session.selectItem('first');
    await session.action(session.snapshot().items[0].actions[0].id);
    assert.deepEqual(session.snapshot().submenuPath, ['Tools']);
    await session.selectItem('second');
    assert.equal(session.snapshot().submenuOpen, undefined);
    await session.selectItem('first');
    assert.equal(session.snapshot().items[0].actions[0].title, 'Tools');
  } finally { session.stop(); }
});

test('ActionPanel.Submenu onOpen can populate nested actions through React state', async () => {
  function Screen() {
    const [loaded, setLoaded] = React.useState(false);
    return React.createElement(List, null, React.createElement(List.Item, {
      title: 'Item', actions: React.createElement(ActionPanel, null,
        React.createElement(ActionPanel.Submenu, { title: 'Load', onOpen: () => setLoaded(true) },
          loaded && React.createElement(Action, { title: 'Loaded', onAction() {} }))),
    }));
  }
  const session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    await session.action(session.snapshot().items[0].actions[0].id);
    assert.equal(session.snapshot().items[0].actions[0].title, 'Loaded');
  } finally { session.stop(); }
});

test('Action.OpenWith lists capable apps and opens with the selected app', async () => {
  assert.equal(OpenWithAction, Action.OpenWith);
  const calls = [];
  const opened = [];
  configureRuntime({ send: message => calls.push(message) });
  const session = new ViewSession(() => React.createElement(List, null,
    React.createElement(List.Item, { title: 'Document', actions: React.createElement(Action.OpenWith,
      { path: '/tmp/document.txt', onOpen: path => opened.push(path) }) })), {}, () => {});
  try {
    await session.start();
    const submenu = session.action(session.snapshot().items[0].actions[0].id);
    assert.equal(calls.at(-1).method, 'get_applications');
    assert.deepEqual(calls.at(-1).payload, { path: '/tmp/document.txt' });
    assert.equal(session.snapshot().submenuOpen, undefined);
    handleHostResult({ call_id: calls.at(-1).call_id, ok: true, value: [
      { name: 'TextEdit', path: '/System/Applications/TextEdit.app' },
      { name: 'Other', path: '/Applications/Other.app' },
    ] });
    await submenu;
    assert.equal(session.snapshot().submenuOpen, true);
    assert.deepEqual(session.snapshot().items[0].actions.map(action => action.title), ['TextEdit', 'Other']);
    const openAction = session.action(session.snapshot().items[0].actions[1].id);
    assert.equal(calls.at(-1).method, 'open');
    assert.deepEqual(calls.at(-1).payload, { target: '/tmp/document.txt', application: '/Applications/Other.app' });
    assert.deepEqual(opened, []);
    handleHostResult({ call_id: calls.at(-1).call_id, ok: true, value: null });
    await openAction;
    assert.deepEqual(opened, ['/tmp/document.txt']);
    await session.pop();
    assert.equal(session.snapshot().items[0].actions[0].title, 'Open With');
  } finally { session.stop(); }
});

test('Action.OpenWith accepts a file URL path', async () => {
  const calls = [];
  configureRuntime({ send: message => calls.push(message) });
  const session = new ViewSession(() => React.createElement(List, null,
    React.createElement(List.Item, { title: 'Document', actions: React.createElement(Action.OpenWith,
      { path: new URL('file:///tmp/a%20b.txt') }) })), {}, () => {});
  try {
    await session.start();
    const submenu = session.action(session.snapshot().items[0].actions[0].id);
    assert.deepEqual(calls.at(-1).payload, { path: '/tmp/a b.txt' });
    handleHostResult({ call_id: calls.at(-1).call_id, ok: true,
      value: [{ name: 'TextEdit', path: '/System/Applications/TextEdit.app' }] });
    await submenu;
    assert.equal(session.snapshot().items[0].actions[0].title, 'TextEdit');
  } finally { session.stop(); }
});

test('application and Finder queries use the host protocol', async () => {
  const calls = [];
  configureRuntime({ send: message => calls.push(message) });
  for (const [invoke, method, value] of [
    [() => getApplications(), 'get_applications', [{ name: 'Finder', path: '/System/Library/CoreServices/Finder.app' }]],
    [() => getFrontmostApplication(), 'get_frontmost_application', { name: 'Finder', path: '/System/Library/CoreServices/Finder.app' }],
    [() => getSelectedFinderItems(), 'get_selected_finder_items', [{ path: '/tmp/example' }]],
  ]) {
    const result = invoke();
    assert.equal(calls.at(-1).method, method);
    handleHostResult({ call_id: calls.at(-1).call_id, ok: true, value });
    assert.deepEqual(await result, value);
  }
  const lookup = getApplications('/tmp/example');
  assert.deepEqual(calls.at(-1).payload, { path: '/tmp/example' });
  handleHostResult({ call_id: calls.at(-1).call_id, ok: true, value: [] });
  assert.deepEqual(await lookup, []);
  const defaultApp = getDefaultApplication('/etc/hosts');
  assert.equal(calls.at(-1).method, 'get_default_application');
  assert.deepEqual(calls.at(-1).payload, { path: '/etc/hosts' });
  handleHostResult({ call_id: calls.at(-1).call_id, ok: true, value: { name: 'TextEdit', path: '/System/Applications/TextEdit.app' } });
  assert.equal((await defaultApp).name, 'TextEdit');
});

test('window management queries and bounds changes use the host protocol', async () => {
  const calls = [];
  configureRuntime({ send: message => calls.push(message) });
  for (const [invoke, method, value] of [
    [() => WindowManagement.getActiveWindow(), 'window_get_active', { id: '123:0' }],
    [() => WindowManagement.getWindowsOnActiveDesktop(), 'window_get_windows', [{ id: '123:0' }]],
    [() => WindowManagement.getDesktops(), 'window_get_desktops', [{ id: 'screen:5' }]],
  ]) {
    const result = invoke();
    assert.equal(calls.at(-1).method, method);
    handleHostResult({ call_id: calls.at(-1).call_id, ok: true, value });
    assert.deepEqual(await result, value);
  }
  const changed = WindowManagement.setWindowBounds({ id: '123:0', bounds: { position: { x: 100 } } });
  assert.equal(calls.at(-1).method, 'window_set_bounds');
  assert.deepEqual(calls.at(-1).payload, { id: '123:0', bounds: { position: { x: 100 } } });
  handleHostResult({ call_id: calls.at(-1).call_id, ok: true, value: null });
  await changed;
  const fullscreen = WindowManagement.setWindowBounds({ id: '123:0', bounds: 'fullscreen' });
  assert.deepEqual(calls.at(-1).payload, { id: '123:0', bounds: 'fullscreen' });
  handleHostResult({ call_id: calls.at(-1).call_id, ok: true, value: null });
  await fullscreen;
  const moved = WindowManagement.setWindowBounds({ id: '123:0', desktopId: 'space:7' });
  assert.deepEqual(calls.at(-1).payload, { id: '123:0', desktopId: 'space:7' });
  handleHostResult({ call_id: calls.at(-1).call_id, ok: true, value: null });
  await moved;
  await assert.rejects(WindowManagement.setWindowBounds({ bounds: {} }), /window id required/);
  await assert.rejects(WindowManagement.setWindowBounds({ id: '123:0' }), /window bounds or desktop id required/);
});

test('file host APIs convert Buffer and file URL paths before sending', async () => {
  const calls = [];
  configureRuntime({ send: message => {
    calls.push(message);
    queueMicrotask(() => handleHostResult({ call_id: message.call_id, ok: true, value: null }));
  } });
  await showInFinder(new URL('file:///tmp/a%20b'));
  await getApplications(Buffer.from('/tmp/a b'));
  await getDefaultApplication(new URL('file:///etc/hosts'));
  await trash([Buffer.from('/tmp/a b'), new URL('file:///tmp/c')]);
  assert.deepEqual(calls.map(({ method, payload }) => [method, payload]), [
    ['show_in_finder', { path: '/tmp/a b' }],
    ['get_applications', { path: '/tmp/a b' }],
    ['get_default_application', { path: '/etc/hosts' }],
    ['trash', { paths: ['/tmp/a b', '/tmp/c'] }],
  ]);
});

test('trash sends one or more paths through the host', async () => {
  const calls = [];
  configureRuntime({ send: message => calls.push(message) });
  const request = trash(['/tmp/one', '/tmp/two']);
  assert.equal(calls.at(-1).method, 'trash');
  assert.deepEqual(calls.at(-1).payload.paths, ['/tmp/one', '/tmp/two']);
  handleHostResult({ call_id: calls.at(-1).call_id, ok: true, value: ['/tmp/.Trash/one', '/tmp/.Trash/two'] });
  assert.equal(await request, undefined);
  await assert.rejects(trash([null]), /path must be a string, Buffer, or file URL/);
});

test('Action.Trash waits for host success before onTrash', async () => {
  const calls = [];
  const trashed = [];
  configureRuntime({ send: message => calls.push(message) });
  const session = new ViewSession(() => React.createElement(List, null,
    React.createElement(List.Item, { title: 'File', actions: React.createElement(Action.Trash,
      { paths: '/tmp/file', onTrash: paths => trashed.push(paths) }) })), {}, () => {});
  await session.start();
  assert.equal(TrashAction, Action.Trash);
  const action = session.action(session.snapshot().items[0].actions[0].id);
  assert.equal(calls.at(-1).method, 'trash');
  assert.deepEqual(trashed, []);
  handleHostResult({ call_id: calls.at(-1).call_id, ok: true, value: null });
  await action;
  assert.deepEqual(trashed, ['/tmp/file']);
  session.stop();
});

test('public deprecated component aliases point to working components', () => {
  assert.equal(AlertActionStyle, Alert.ActionStyle);
  assert.equal(Action.Style.Destructive, 'destructive');
  assert.equal(ActionPanelItem, Action);
  assert.equal(ActionPanelSection, ActionPanel.Section);
  assert.equal(CopyToClipboardAction, Action.CopyToClipboard);
  for (const [alias, component] of [
    [FormCheckbox, Form.Checkbox], [FormDatePicker, Form.DatePicker],
    [FormDropdown, Form.Dropdown], [FormDropdownItem, Form.Dropdown.Item],
    [FormDropdownSection, Form.Dropdown.Section], [FormSeparator, Form.Separator],
    [FormTagPicker, Form.TagPicker], [FormTagPickerItem, Form.TagPicker.Item],
    [FormTextArea, Form.TextArea], [FormTextField, Form.TextField],
  ]) assert.equal(alias, component);
});

test('Icon and Color expose the public Raycast 2.18.1 enum values', () => {
  assert.equal(Icon.Circle, 'circle-16');
  assert.equal(Icon.Window, 'app-window-16');
  assert.equal(Color.Blue, 'raycast-blue');
  assert.equal(Object.keys(Icon).length, 563);
});

test('Toast supports updating and hiding a visible notification', async () => {
  const events = [];
  configureRuntime({ send: event => events.push(event) });
  const toast = await showToast(Toast.Style.Animated, 'Loading');
  assert.ok(toast instanceof Toast);
  toast.message = 'Almost done';
  toast.style = Toast.Style.Success;
  toast.title = 'Done';
  await toast.hide();
  assert.deepEqual(events.map(event => event.type),
    ['toast', 'toast', 'toast', 'toast', 'toast_hide']);
  assert.deepEqual(events.at(-2), { type: 'toast', id: toast.id, style: 'SUCCESS', title: 'Done', message: 'Almost done', display: 'Done — Almost done' });
  assert.deepEqual(events.at(-1), { type: 'toast_hide', id: toast.id, display: 'Done — Almost done' });
  await assert.rejects(showToast({}), /title is required/);
});

test('Toast action invokes the live callback and rejects hidden actions', async () => {
  const events = [];
  configureRuntime({ send: event => events.push(event) });
  const clicked = [];
  const toast = await showToast({ title: 'Ready', primaryAction: {
    title: 'Open', onAction: value => clicked.push(value),
  }, secondaryAction: { title: 'Dismiss', onAction: value => value.hide() } });
  assert.equal(events.at(-1).primaryAction.title, 'Open');
  assert.equal(events.at(-1).secondaryAction.title, 'Dismiss');
  await handleToastAction(toast.id, 'primary');
  assert.deepEqual(clicked, [toast]);
  await handleToastAction(toast.id, 'secondary');
  assert.equal(events.at(-1).type, 'toast_hide');
  await assert.rejects(handleToastAction(toast.id, 'primary'), /no longer visible/);
});

test('confirmAlert returns the host choice and invokes only its action', async () => {
  const calls = [];
  const actions = [];
  configureRuntime({ send: message => calls.push(message) });
  assert.equal(Alert.ActionStyle.Destructive, 'destructive');
  const options = { title: 'Delete?', message: 'This item',
    primaryAction: { title: 'Delete', style: Alert.ActionStyle.Destructive, onAction: () => actions.push('delete') },
    dismissAction: { title: 'Keep', onAction: () => actions.push('keep') } };
  const accepted = confirmAlert(options);
  assert.deepEqual(calls.at(-1).payload,
    { title: 'Delete?', message: 'This item', primaryTitle: 'Delete', dismissTitle: 'Keep', rememberUserChoice: false, primaryStyle: 'destructive', dismissStyle: 'cancel' });
  handleHostResult({ call_id: calls.at(-1).call_id, ok: true, value: true });
  assert.equal(await accepted, true);
  const declined = confirmAlert(options);
  handleHostResult({ call_id: calls.at(-1).call_id, ok: true, value: false });
  assert.equal(await declined, false);
  assert.deepEqual(actions, ['delete', 'keep']);
  const remembered = confirmAlert({ ...options, rememberUserChoice: true });
  assert.equal(calls.at(-1).payload.rememberUserChoice, true);
  handleHostResult({ call_id: calls.at(-1).call_id, ok: true, value: false });
  assert.equal(await remembered, false);
  const withIcon = confirmAlert({ ...options, icon: { source: 'assets/alert.png', fallback: Icon.Circle, tintColor: Color.Orange } });
  assert.equal(calls.at(-1).payload.icon, 'assets/alert.png');
  assert.equal(calls.at(-1).payload.iconFallback, Icon.Circle);
  assert.equal(calls.at(-1).payload.iconTint, Color.Orange);
  handleHostResult({ call_id: calls.at(-1).call_id, ok: true, value: true });
  assert.equal(await withIcon, true);
});

test('List and Grid snapshots preserve built-in and extension icon sources', () => {
  const list = renderView(() => React.createElement(List, null,
    React.createElement(List.Item, { title: 'Built in', icon: Icon.Circle }),
    React.createElement(List.Item, { title: 'Custom', icon: { source: 'assets/custom.png', fallback: Icon.Circle, mask: Image.Mask.Circle, tintColor: Color.Orange } }),
    React.createElement(List.Item, { title: 'File icon', icon: { fileIcon: '/tmp/example.txt' } })));
  const grid = renderView(() => React.createElement(Grid, null,
    React.createElement(Grid.Item, { title: 'Tile', icon: { source: { light: 'light.png', dark: 'dark.png' }, fallback: { light: 'fallback-light.png', dark: 'fallback-dark.png' }, mask: Image.Mask.RoundedRectangle } })));
  assert.equal(ImageMask, Image.Mask);
  assert.equal(list.items[0].icon, Icon.Circle);
  assert.equal(list.items[1].icon, 'assets/custom.png');
  assert.equal(list.items[1].icon_mask, 'circle');
  assert.equal(list.items[1].icon_fallback, Icon.Circle);
  assert.equal(list.items[1].icon_tint, Color.Orange);
  assert.equal(list.items[2].icon, 'file-icon:/tmp/example.txt');
  assert.equal(grid.items[0].icon, 'dark.png');
  assert.equal(grid.items[0].icon_mask, 'roundedRectangle');
  assert.equal(grid.items[0].icon_fallback, 'fallback-dark.png');
});

test('ImageLike light/dark variants follow the host appearance', () => {
  configureRuntime({ appearance: 'light', send() {} });
  const light = renderView(() => React.createElement(List, null,
    React.createElement(List.Item, { title: 'Light', icon: {
      source: { light: 'light.png', dark: 'dark.png' },
      fallback: { light: 'fallback-light.png', dark: 'fallback-dark.png' },
      tintColor: { light: '#fff', dark: '#000' },
    } })));
  assert.equal(light.items[0].icon, 'light.png');
  assert.equal(light.items[0].icon_fallback, 'fallback-light.png');
  assert.equal(light.items[0].icon_tint, '#fff');
  configureRuntime({ appearance: 'dark', send() {} });
  const dark = renderView(() => React.createElement(List, null,
    React.createElement(List.Item, { title: 'Dark', icon: {
      source: { light: 'light.png', dark: 'dark.png' },
      fallback: { light: 'fallback-light.png', dark: 'fallback-dark.png' },
      tintColor: { light: '#fff', dark: '#000' },
    } })));
  assert.equal(dark.items[0].icon, 'dark.png');
  assert.equal(dark.items[0].icon_fallback, 'fallback-dark.png');
  assert.equal(dark.items[0].icon_tint, '#000');
});

test('Grid content and columns survive the live React snapshot', async () => {
  const session = new ViewSession(() => React.createElement(Grid, { columns: 2 },
    React.createElement(Grid.Item, { id: 'image', title: 'Image', content: { source: 'tile.png', fallback: Icon.Circle, mask: Image.Mask.Circle, tintColor: Color.Red }, accessory: { icon: { source: Icon.Star, tintColor: '#123456' } } }),
    React.createElement(Grid.Item, { id: 'color', title: 'Color', content: { value: { color: Color.Blue }, tooltip: 'Blue' } })), {}, () => {});
  try {
    await session.start();
    const view = session.snapshot();
    assert.equal(view.columns, 2);
    assert.deepEqual(view.items.map(item => item.id), ['image', 'color']);
    assert.deepEqual([view.items[0].content, view.items[0].content_fallback, view.items[0].content_mask, view.items[0].accessory_icon],
      ['tile.png', Icon.Circle, 'circle', Icon.Star]);
    assert.equal(view.items[1].content_color, Color.Blue);
    assert.equal(view.items[0].content_tint, Color.Red);
    assert.equal(view.items[0].accessory_icon_tint, '#123456');
  } finally { session.stop(); }
});

test('List/Grid controlled search, selection, and deprecated Grid itemSize survive snapshots', async () => {
  const list = new ViewSession(() => React.createElement(List, {
    searchText: 'second', selectedItemId: 'second',
  }, React.createElement(List.Item, { id: 'first', title: 'First' }),
  React.createElement(List.Item, { id: 'second', title: 'Second' })), {}, () => {});
  try {
    await list.start();
    assert.equal(list.snapshot().searchText, 'second');
    assert.equal(list.snapshot().selectedItemId, 'second');
    assert.equal(list.snapshot().selectedIndex, 0);
    assert.equal(list.snapshot().selectionRevision, 1);
    await list.search('runtime');
    assert.equal(list.snapshot().searchText, 'runtime');
    assert.equal(list.snapshot().selectedItemId, undefined);
  } finally { list.stop(); }

  const grid = new ViewSession(() => React.createElement(Grid, { itemSize: 'small' },
    React.createElement(Grid.Item, { id: 'tile', title: 'Tile' })), {}, () => {});
  try {
    const view = (await grid.start(), grid.snapshot());
    assert.equal(view.columns, 8);
    assert.equal(view.itemSize, 'small');
  } finally { grid.stop(); }
});

test('controlled List props follow later React prop changes after user interaction', async () => {
  const views = [];
  function Screen() {
    const [searchText, setSearchText] = React.useState('alpha');
    const [selectedItemId, setSelectedItemId] = React.useState('alpha');
    const actions = React.createElement(ActionPanel, null,
      React.createElement(Action, { title: 'Change Controlled Props', onAction: () => {
        setSearchText('beta'); setSelectedItemId('beta');
      } }));
    return React.createElement(List, { filtering: false, searchText, selectedItemId,
      onSearchTextChange: () => {}, onSelectionChange: () => {}, },
      React.createElement(List.Item, { id: 'alpha', title: 'Alpha', actions }),
      React.createElement(List.Item, { id: 'beta', title: 'Beta' }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.equal(views.at(-1).searchText, 'alpha');
    assert.equal(views.at(-1).selectedItemId, 'alpha');
    await session.search('typed by user');
    await session.selectItem('beta');
    assert.equal(views.at(-1).searchText, 'typed by user');
    assert.equal(views.at(-1).selectedItemId, 'beta');
    await session.action(views.at(-1).items[0].actions[0].id);
    assert.equal(views.at(-1).searchText, 'beta');
    assert.equal(views.at(-1).selectedItemId, 'beta');
    assert.ok(views.at(-1).selectionRevision >= 2);
  } finally { session.stop(); }
});

test('selection snapshots carry a monotonic revision across host and controlled updates', async () => {
  const views = [];
  function Screen() {
    const [selectedItemId, setSelectedItemId] = React.useState('one');
    return React.createElement(List, { selectedItemId, onSelectionChange: id => setSelectedItemId(id) },
      React.createElement(List.Item, { id: 'one', title: 'One' }),
      React.createElement(List.Item, { id: 'two', title: 'Two' }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    const initial = views.at(-1).selectionRevision;
    await session.selectItem('two');
    assert.equal(views.at(-1).selectedItemId, 'two');
    assert.ok(views.at(-1).selectionRevision > initial);
  } finally { session.stop(); }
});

test('selection revision is acknowledged at the top-level view protocol', async () => {
  const messages = [];
  const session = new ViewSession(() => React.createElement(List, {selectedItemId: 'one'},
    React.createElement(List.Item, {id: 'one', title: 'One'})), {}, message => messages.push(message));
  try {
    await session.start();
    const message = messages.at(-1);
    assert.equal(message.type, 'view');
    assert.equal(message.selectionRevision, message.view.selectionRevision);
  } finally { session.stop(); }
});

test('Grid section layout overrides survive the live React snapshot', async () => {
  const session = new ViewSession(() => React.createElement(Grid, { columns: 5, aspectRatio: '1', fit: 'contain', inset: 'zero' },
    React.createElement(Grid.Section, { title: 'Wide', columns: 2, aspectRatio: '16/9', fit: 'fill', inset: 'sm' },
      React.createElement(Grid.Item, { id: 'first', title: 'First' }),
      React.createElement(Grid.Item, { id: 'second', title: 'Second' })),
    React.createElement(Grid.Section, { title: 'Narrow', columns: 8 },
      React.createElement(Grid.Item, { id: 'third', title: 'Third' }))), {}, () => {});
  try {
    await session.start();
    const view = session.snapshot();
    assert.equal(view.columns, 5);
    assert.equal(view.aspectRatio, '1');
    assert.equal(view.fit, 'contain');
    assert.equal(view.inset, 'zero');
    assert.deepEqual(view.items.map(item => item.sectionColumns), [2, 2, 8]);
    assert.equal(view.items[0].sectionAspectRatio, '16/9');
    assert.equal(view.items[0].sectionFit, 'fill');
    assert.equal(view.items[0].sectionInset, 'sm');
  } finally { session.stop(); }
});

test('Action icons are included in the live view snapshot', async () => {
  const views = [];
  function Screen() {
    return React.createElement(List, null,
      React.createElement(List.Item, {
        title: 'Item', icon: { source: 'assets/avatar.png', mask: Image.Mask.RoundedRectangle },
        actions: React.createElement(ActionPanel, { title: 'Item commands' },
          React.createElement(Action, { title: 'Run', icon: Icon.Circle, onAction() {} }),
          React.createElement(Action.CopyToClipboard, { content: 'value', icon: { source: 'assets/custom.png', fallback: Icon.Circle, mask: Image.Mask.Circle, tintColor: Color.Green } }),
          React.createElement(Action, { title: 'File icon', icon: { fileIcon: '/tmp/example.txt' }, onAction() {} }))
      }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.equal(views.at(-1).items[0].icon_mask, 'roundedRectangle');
    assert.equal(views.at(-1).items[0].actions[0].icon, Icon.Circle);
    assert.equal(views.at(-1).items[0].actions[1].icon, 'assets/custom.png');
    assert.equal(views.at(-1).items[0].actions[1].icon_mask, 'circle');
    assert.equal(views.at(-1).items[0].actions[1].icon_fallback, Icon.Circle);
    assert.equal(views.at(-1).items[0].actions[1].icon_tint, Color.Green);
    assert.equal(views.at(-1).items[0].actions[2].icon, 'file-icon:/tmp/example.txt');
    assert.equal(views.at(-1).items[0].actionPanelTitle, 'Item commands');
  } finally { session.stop(); }
});

test('ImageLike wrappers and relative accessory dates retain official semantics', async () => {
  const session = new ViewSession(() => React.createElement(List, null,
    React.createElement(List.Item, {
      title: 'Wrapped',
      icon: { value: Icon.Circle, tooltip: 'circle help' },
      accessories: [
        { date: { value: new Date(), color: Color.Green } },
        { tag: { value: new Date(Date.now() - 86400000), color: Color.Blue } },
      ],
    })), {}, () => {});
  try {
    await session.start();
    const item = session.snapshot().items[0];
    assert.equal(item.icon, Icon.Circle);
    assert.equal(item.icon_tooltip, 'circle help');
    assert.equal(item.accessory_data[0].date, 'now');
    assert.equal(item.accessory_data[0].color, Color.Green);
    assert.equal(item.accessory_data[1].tag.value, '1d');
  } finally { session.stop(); }
});

test('Grid ImageLike tooltips survive both rendering paths', async () => {
  const Command = () => React.createElement(Grid, null,
    React.createElement(Grid.Item, { title: 'Wrapped grid',
      content: { value: Icon.Circle, tooltip: 'content help' },
      accessory: { icon: { value: Icon.Star, tooltip: 'accessory help' } },
    }));
  const check = view => {
    assert.equal(view.items[0].content_tooltip, 'content help');
    assert.equal(view.items[0].accessory_icon_tooltip, 'accessory help');
    assert.equal(view.items[0].accessory_icon, Icon.Star);
  };
  check(renderView(Command));
  const session = new ViewSession(Command, {}, () => {});
  try { await session.start(); check(session.snapshot()); }
  finally { session.stop(); }
});

test('Action shortcuts survive the view snapshot and remain bound to live callbacks', async () => {
  const views = [];
  let count = 0;
  function Screen() {
    return React.createElement(List, null,
      React.createElement(List.Item, { title: 'Item', actions: React.createElement(ActionPanel, null,
        React.createElement(Action, { title: 'New', shortcut: Keyboard.Shortcut.Common.New,
          onAction: () => { count++; } }),
        React.createElement(Action, { title: 'Move',
          shortcut: { macOS: { modifiers: ['opt'], key: 'arrowUp' }, Windows: { modifiers: ['ctrl'], key: 'arrowUp' } },
          onAction: () => { count++; } })) }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.deepEqual(views.at(-1).items[0].actions.map(action => action.shortcut),
      [{ modifiers: ['cmd'], key: 'n' }, { modifiers: ['opt'], key: 'arrowUp' }]);
    await session.action(views.at(-1).items[0].actions[1].id);
    assert.equal(count, 1);
  } finally { session.stop(); }
});

test('Form.LinkAccessory opens its current target through the host', async () => {
  const messages = [];
  configureRuntime({ send: message => messages.push(message) });
  const session = new ViewSession(() => React.createElement(Form, {
    searchBarAccessory: React.createElement(Form.LinkAccessory, {
      text: 'Help', target: 'https://example.com/help',
    }),
  }, React.createElement(Form.TextField, { id: 'name' })), {}, message => messages.push(message));
  try {
    await session.start();
    assert.deepEqual(messages.at(-1).view.searchBarAccessory,
      { text: 'Help', target: 'https://example.com/help' });
    const opening = session.openLinkAccessory();
    const call = messages.at(-1);
    assert.equal(call.method, 'open');
    assert.equal(call.payload.target, 'https://example.com/help');
    handleHostResult({ call_id: call.call_id, ok: true, value: null });
    await opening;
  } finally { session.stop(); }
});

test('Cache persists by extension and namespace, evicts least recently used data, and notifies subscribers', async () => {
  const directory = await mkdtemp(join(tmpdir(), 'xcast-cache-'));
  const previous = process.env.XCAST_DATA_DIR;
  process.env.XCAST_DATA_DIR = directory;
  configureRuntime({ root: join(directory, 'extension') });
  try {
    const cache = new Cache({ namespace: 'items', capacity: 6 });
    const changes = [];
    const unsubscribe = cache.subscribe((key, data) => changes.push([key, data]));
    cache.set('1', 'abc');
    cache.set('2', 'def');
    assert.equal(cache.get('1'), 'abc');
    cache.set('3', 'ghi');
    assert.equal(cache.has('2'), false);
    assert.equal(cache.has('1'), true);
    assert.equal(new Cache({ namespace: 'items' }).get('3'), 'ghi');
    assert.equal(new Cache({ namespace: 'other' }).isEmpty, true);
    assert.equal(cache.remove('1'), true);
    assert.equal(cache.remove('missing'), false);
    cache.clear({ notifySubscribers: false });
    assert.deepEqual(changes, [['1', 'abc'], ['2', 'def'], ['3', 'ghi'], ['1', undefined]]);
    cache.set('__proto__', 'safe');
    assert.equal(cache.get('__proto__'), 'safe');
    cache.clear();
    unsubscribe();
    cache.set('after', 'unsubscribe');
    assert.deepEqual(changes.at(-1), [undefined, undefined]);
    assert.throws(() => new Cache({ capacity: -1 }), /capacity/);
    const custom = new Cache({ directory: 'custom' });
    custom.set('key', 'value');
    assert.equal(new Cache({ directory: 'custom' }).get('key'), 'value');
    assert.throws(() => new Cache({ directory: '/tmp' }), /support directory/);
    assert.throws(() => new Cache({ directory: '../escape' }), /support directory/);
    await symlink(directory, join(custom.storageDirectory, '..', 'linked'));
    assert.throws(() => new Cache({ directory: 'custom/linked/child' }), /symbolic links/);
  } finally {
    if (previous === undefined) delete process.env.XCAST_DATA_DIR;
    else process.env.XCAST_DATA_DIR = previous;
    await rm(directory, { recursive: true, force: true });
  }
});

test('diagnostics report exceptions and heap measurements to the extension log', () => {
  const original = console.error;
  const previous = process.env.XCAST_MEMORY_REPORTING;
  const lines = [];
  console.error = (...args) => lines.push(args);
  try {
    captureException(new Error('sample failure'));
    captureMemorySnapshot('disabled');
    assert.equal(lines.length, 1);
    process.env.XCAST_MEMORY_REPORTING = '1';
    captureMemorySnapshot('after load');
    assert.match(lines[0][1], /sample failure/);
    assert.equal(JSON.parse(lines[1][1]).label, 'after load');
    assert.ok(JSON.parse(lines[1][1]).heapUsed >= 0);
    assert.throws(() => captureMemorySnapshot(123), /label/);
  } finally {
    console.error = original;
    if (previous === undefined) delete process.env.XCAST_MEMORY_REPORTING;
    else process.env.XCAST_MEMORY_REPORTING = previous;
  }
});

test('AI.ask streams host chunks and returns the complete answer', async () => {
  const calls = [];
  const chunks = [];
  configureRuntime({ send: message => calls.push(message) });
  const answer = AI.ask('Hello', { model: { id: 'test-model' } });
  answer.on('data', chunk => chunks.push(chunk));
  assert.equal(calls.at(-1).method, 'ai_ask');
  assert.deepEqual(calls.at(-1).payload, { prompt: 'Hello', model: 'test-model' });
  handleHostResult({ type: 'host_chunk', call_id: calls.at(-1).call_id, value: 'Wor' });
  handleHostResult({ type: 'host_chunk', call_id: calls.at(-1).call_id, value: 'ld' });
  handleHostResult({ type: 'host_result', call_id: calls.at(-1).call_id, ok: true, value: 'World' });
  assert.equal(await answer, 'World');
  assert.deepEqual(chunks, ['Wor', 'ld']);
  assert.throws(() => AI.ask(''), /prompt/);
});

test('AI.ask maps Raycast creativity levels and aborts its public promise', async () => {
  const calls = [];
  configureRuntime({ send: message => calls.push(message) });
  const controller = new AbortController();
  const answer = AI.ask('Brainstorm', { creativity: 'high', signal: controller.signal });
  assert.deepEqual(calls.at(-1).payload, { prompt: 'Brainstorm', creativity: 1.2 });
  controller.abort(new Error('cancelled'));
  await assert.rejects(answer, /cancelled/);
});

test('AI.experimental_decide validates questions and normalizes structured answers', async () => {
  const calls = [];
  configureRuntime({ send: message => calls.push(message) });
  const answer = AI.experimental_decide({ state: { urgent: true }, questions: {
    urgent: { type: 'noul', instructions: 'Is this urgent?' },
    category: { type: 'choice', instructions: 'Choose one', criteria: { bug: 'A bug', other: null } },
  }});
  assert.equal(calls.at(-1).method, 'ai_ask');
  handleHostResult({ type: 'host_result', call_id: calls.at(-1).call_id, ok: true,
    value: JSON.stringify({ urgent: { type: 'noul', noul: 0.9 }, category: {
      type: 'choice', choice: 'bug', confidence: 0.8, probabilities: { bug: 0.8, other: 0.2 },
    } }) });
  assert.deepEqual(await answer, {
    urgent: { type: 'noul', noul: 0.9 },
    category: { type: 'choice', choice: 'bug', confidence: 0.8, probabilities: { bug: 0.8, other: 0.2 } },
  });
  await assert.rejects(AI.experimental_decide({ state: {}, questions: {
    broken: { type: 'choice', instructions: 'x', criteria: {} },
  }}), /criteria/);
});

test('async action publishes React updates before its host request finishes', async () => {
  const calls = [];
  const views = [];
  configureRuntime({ send: message => calls.push(message) });
  function Screen() {
    const [title, setTitle] = React.useState('Ready');
    return React.createElement(List, null, React.createElement(List.Item, {
      title, actions: React.createElement(ActionPanel, null, React.createElement(Action, {
        title: 'Ask', onAction: async () => {
          const answer = AI.ask('Hello');
          answer.on('data', chunk => setTitle(previous => previous === 'Ready' ? chunk : previous + chunk));
          await answer;
        },
      })),
    }));
  }
  const session = new ViewSession(Screen, {}, message => { if (message.type === 'view') views.push(message.view); });
  try {
    await session.start();
    const action = session.action('1');
    const callId = calls.at(-1).call_id;
    handleHostResult({ type: 'host_chunk', call_id: callId, value: 'First ' });
    await session.flush();
    assert.equal(views.at(-1).items[0].title, 'First ');
    handleHostResult({ type: 'host_chunk', call_id: callId, value: 'Second' });
    await session.flush();
    assert.equal(views.at(-1).items[0].title, 'First Second');
    handleHostResult({ type: 'host_result', call_id: callId, ok: true, value: 'First Second' });
    await action;
  } finally { session.stop(); }
});

test('launchCommand forwards launch properties and waits for host acceptance', async () => {
  const calls = [];
  configureRuntime({ send: message => calls.push(message) });
  const launched = launchCommand({ name: 'destination', type: LaunchType.UserInitiated,
    arguments: { query: 'hello' }, context: { source: 'fixture' } });
  assert.equal(calls[0].method, 'launch_command');
  assert.deepEqual(calls[0].payload.arguments, { query: 'hello' });
  assert.deepEqual(calls[0].payload.context, { source: 'fixture' });
  handleHostResult({ call_id: calls[0].call_id, ok: true, value: null });
  await launched;
  assert.equal(calls[1].type, 'launch_command');
  assert.equal(calls[1].launch.name, 'destination');
  const nullable = launchCommand({ name: 'destination', type: LaunchType.Background, context: null });
  handleHostResult({ call_id: calls[2].call_id, ok: true, value: null });
  await nullable;
  await assert.rejects(launchCommand({ name: 'destination', type: 'invalid' }), /launch type/);
});

test('launchCommand forwards cross-extension identity and fallback text only after host approval', async () => {
  const calls = [];
  configureRuntime({ send: message => calls.push(message) });
  const options = { name: 'search', type: LaunchType.UserInitiated, extensionName: 'notes',
    ownerOrAuthorName: 'alice', arguments: { query: 'hello' }, fallbackText: 'prefilled', context: { n: 7 } };
  const launched = launchCommand(options);
  assert.equal(calls.length, 1);
  assert.deepEqual(calls[0].payload, { ...options, draftValues: undefined });
  handleHostResult({ call_id: calls[0].call_id, ok: false, error: 'command launch was cancelled' });
  await assert.rejects(launched, /cancelled/);
  assert.equal(calls.length, 1, 'cancelled permission must not dispatch');
  for (const extra of [{ extensionName: 'notes' }, { extensionName: '' }, { fallbackText: 7 }]) {
    await assert.rejects(launchCommand({ name: 'search', type: LaunchType.Background, ...extra }), TypeError);
  }
});

test('OAuth PKCE binds state, exchanges a code and uses host token storage', async () => {
  const calls = [];
  configureRuntime({ send: message => calls.push(message) });
  const client = new OAuth.PKCEClient({ providerName: 'Example', redirectMethod: OAuth.RedirectMethod.App });
  const request = await client.authorizationRequest({ endpoint: 'https://example.com/authorize', clientId: 'client', scope: 'read' });
  const url = new URL(request.toURL());
  assert.equal(url.searchParams.get('code_challenge_method'), 'S256');
  assert.equal(url.searchParams.get('state'), request.state);
  assert.equal(url.searchParams.get('redirect_uri'), request.redirectURI);
  const authorized = client.authorize(request);
  assert.equal(calls.at(-1).method, 'oauth_authorize');
  handleHostResult({ call_id: calls.at(-1).call_id, ok: true, value: { authorizationCode: 'code' } });
  assert.equal((await authorized).authorizationCode, 'code');
  const exchanged = client.exchangeCode({ endpoint: 'https://example.com/token', authorizationCode: 'code' });
  assert.equal(calls.at(-1).payload.codeVerifier, request.codeVerifier);
  handleHostResult({ call_id: calls.at(-1).call_id, ok: true, value: { access_token: 'token' } });
  const stored = client.setTokens(await exchanged);
  assert.equal(calls.at(-1).method, 'oauth_set_tokens');
  handleHostResult({ call_id: calls.at(-1).call_id, ok: true, value: null });
  await stored;
  const tokens = client.getTokens();
  handleHostResult({ call_id: calls.at(-1).call_id, ok: true, value: { accessToken: 'token', updatedAt: Date.now(), expiresIn: 3600 } });
  assert.equal((await tokens).isExpired(), false);
  const removed = client.removeTokens();
  handleHostResult({ call_id: calls.at(-1).call_id, ok: true, value: null });
  await removed;
});

test('MenuBarExtra publishes sections and dispatches item clicks', async () => {
  const views = [];
  const clicks = [];
  const session = new ViewSession(() => React.createElement(MenuBarExtra, { title: 'XCast' },
    React.createElement(MenuBarExtra.Section, { title: 'Tasks' },
      React.createElement(MenuBarExtra.Item, { title: 'Refresh', onAction: event => clicks.push(event.type) }),
      React.createElement(MenuBarExtra.Item, { title: 'Disabled' }))), {}, message => views.push(message.view));
  try {
    await session.start();
    assert.equal(views.at(-1).kind, 'menu-bar');
    assert.equal(views.at(-1).items[0].items[0].title, 'Refresh');
    assert.equal(views.at(-1).items[0].items[1].disabled, true);
    await session.action(views.at(-1).items[0].items[0].id);
    assert.deepEqual(clicks, ['left-click']);
  } finally { session.stop(); }
});

test('MenuBarExtra republishes React state after a native item click', async () => {
  const views = [];
  function Menu() {
    const [count, setCount] = React.useState(0);
    return React.createElement(MenuBarExtra, { title: `XCast ${count}` },
      React.createElement(MenuBarExtra.Item, { title: 'Increase', onAction: () => setCount(count + 1) }));
  }
  const session = new ViewSession(Menu, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.equal(views.at(-1).title, 'XCast 0');
    await session.action(views.at(-1).items[0].id);
    assert.equal(views.at(-1).title, 'XCast 1');
  } finally { session.stop(); }
});

test('MenuBarExtra serializes root and item presentation metadata', async () => {
  const views = [];
  const session = new ViewSession(() => React.createElement(MenuBarExtra, {
    title: 'XCast', icon: 'circle-16', isLoading: true,
  }, React.createElement(MenuBarExtra.Item, {
    title: 'Refresh', icon: 'arrow-clockwise', disabled: true,
    shortcut: { macOS: { modifiers: ['cmd', 'shift'], key: 'r' } },
  })), {}, message => views.push(message.view));
  try {
    await session.start();
    const item = views.at(-1).items[0];
    assert.equal(views.at(-1).icon, 'circle-16');
    assert.equal(views.at(-1).isLoading, true);
    assert.equal(item.disabled, true);
    assert.deepEqual(item.shortcut, { modifiers: ['cmd', 'shift'], key: 'r' });
    assert.equal(item.icon, 'arrow-clockwise');
  } finally { session.stop(); }
});

test('MenuBarExtra serializes item tooltip and alternate action', async () => {
  const views = [];
  const events = [];
  const session = new ViewSession(() => React.createElement(MenuBarExtra, { title: 'XCast' },
    React.createElement(MenuBarExtra.Item, {
      title: 'Refresh', tooltip: 'Refresh data',
      shortcut: { macOS: { modifiers: ['cmd'], key: 'r' } },
      onAction: event => events.push(`main:${event.type}`),
      alternate: React.createElement(MenuBarExtra.Item, {
        title: 'Refresh quietly', tooltip: 'Refresh without notifications', shortcut: { modifiers: ['opt'], key: 'r' },
        onAction: event => events.push(`alternate:${event.type}`),
      }),
    })), {}, message => views.push(message.view));
  try {
    await session.start();
    const item = views.at(-1).items[0];
    assert.equal(item.tooltip, 'Refresh data');
    assert.equal(item.alternate.tooltip, 'Refresh without notifications');
    assert.equal(item.alternate.shortcut, undefined);
    await session.action(item.id);
    await session.action(item.alternate.id);
    await session.action(item.id, 'right-click');
    assert.deepEqual(events, ['main:left-click', 'alternate:left-click', 'main:right-click']);
  } finally { session.stop(); }
});

test('window close APIs wait for host success and forward root options', async () => {
  const calls = [];
  configureRuntime({ send: message => calls.push(message) });
  assert.equal(PopToRootType.Immediate, 'immediate');
  const closed = closeMainWindow({ clearRootSearch: true, popToRootType: PopToRootType.Suspended });
  assert.equal(calls[0].method, 'close_main_window');
  assert.equal(calls.length, 1);
  handleHostResult({ call_id: calls[0].call_id, ok: true, value: null });
  await closed;
  assert.deepEqual(calls[1], { type: 'window_closed', clearRootSearch: true, popToRootType: 'suspended' });
  const hud = showHUD('Done', { popToRootType: PopToRootType.Immediate });
  assert.equal(calls[2].method, 'close_main_window');
  handleHostResult({ call_id: calls[2].call_id, ok: true, value: null });
  await hud;
  assert.equal(typeof calls[3].id, 'string');
  assert.deepEqual(calls[3], { type: 'hud', id: calls[3].id, title: 'Done', clearRootSearch: false, popToRootType: 'immediate' });
  await assert.rejects(closeMainWindow({ popToRootType: 'unknown' }), /invalid popToRootType/);
  assert.equal(calls.length, 4);
  const failed = showHUD('Hidden');
  handleHostResult({ call_id: calls[4].call_id, ok: false, error: 'window unavailable' });
  await assert.rejects(failed, /window unavailable/);
  assert.equal(calls.length, 5);
});

test('popToRoot removes pushed pages and clearSearchBar updates the host input', async () => {
  const events = [];
  const views = [];
  configureRuntime({ send: message => events.push(message) });
  function Screen() {
    return React.createElement(List, null, React.createElement(List.Item, { title: 'Root',
      actions: React.createElement(Action.Push, { target: React.createElement(Detail, { markdown: 'Child' }),
        onPop: () => events.push({ type: 'popped' }) }) }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    await session.action('1');
    assert.equal(views.at(-1).kind, 'detail');
    await popToRoot({ clearSearchBar: true });
    assert.equal(views.at(-1).kind, 'list');
    assert.deepEqual(events.map(event => event.type), ['popped', 'search_clear_request']);
    await clearSearchBar();
    assert.deepEqual(events.at(-1), { type: 'search_clear_request', forceScrollToTop: true });
    await clearSearchBar({ forceScrollToTop: false });
    assert.deepEqual(events.at(-1), { type: 'search_clear_request', forceScrollToTop: false });
    await assert.rejects(clearSearchBar({ forceScrollToTop: 'no' }), /forceScrollToTop must be a boolean/);
  } finally { session.stop(); }
});

test('List keywords filter results and text accessories appear in the snapshot', async () => {
  const views = [];
  function Screen() {
    return React.createElement(List, null, React.createElement(List.Item, {
      title: 'Release', keywords: ['deployment'],
      accessories: [{ text: 'Ready' }, { tag: { value: 'Team' } }],
    }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.deepEqual(views.at(-1).items[0].accessories, ['Ready', 'Team']);
    await session.search('deployment');
    assert.equal(views.at(-1).items[0].title, 'Release');
    await session.search('missing');
    assert.deepEqual(views.at(-1).items, []);
  } finally { session.stop(); }
  assert.equal(useUnstableAI(), undefined);
});

test('search snapshots carry the host revision even when controlled callbacks replace text', async () => {
  const views = [];
  function Screen() {
    const [value, setValue] = React.useState('');
    return React.createElement(List, {
      searchText: value,
      onSearchTextChange: text => setValue(text === 'typed' ? 'normalized' : text),
    }, React.createElement(List.Item, { title: 'Result' }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message));
  try {
    await session.start();
    session.searchRevision = 7;
    await session.search('typed');
    const snapshot = views.at(-1);
    assert.equal(snapshot.type, 'view');
    assert.equal(snapshot.searchRevision, 7);
    assert.equal(snapshot.view.searchText, 'normalized');
  } finally { session.stop(); }
});

test('Grid, Detail, and Form forward isLoading to host snapshots', async () => {
  for (const [Component, props] of [
    [Grid, {}],
    [Detail, { markdown: 'Loading detail' }],
    [Form, {}],
  ]) {
    const session = new ViewSession(() => React.createElement(Component, { ...props, isLoading: true }), {}, () => {});
    try {
      await session.start();
      assert.equal(session.snapshot().isLoading, true);
    } finally { session.stop(); }
  }
});

test('EmptyView description and actions remain available after filtering removes all items', async () => {
  const views = [];
  let invoked = 0;
  function Screen() {
    return React.createElement(List, null,
      React.createElement(List.Item, { title: 'Visible' }),
      React.createElement(List.EmptyView, { title: 'Nothing found', description: 'Try another query',
        actions: React.createElement(Action, { title: 'Retry', onAction: () => { invoked += 1; } }) }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.equal(views.at(-1).empty, undefined);
    await session.search('missing');
    assert.deepEqual(views.at(-1).items, []);
    assert.equal(views.at(-1).empty, 'Nothing found');
    assert.equal(views.at(-1).emptyDescription, 'Try another query');
    assert.equal(views.at(-1).actions[0].title, 'Retry');
    await session.action(views.at(-1).actions[0].id);
    assert.equal(invoked, 1);
  } finally { session.stop(); }
});

test('List item detail and Detail metadata survive React updates and filtering', async () => {
  const views = [];
  function Screen() {
    const [label, setLabel] = React.useState('Initial');
    return React.createElement(List, { isShowingDetail: true },
      React.createElement(List.Item, { title: 'First', detail: React.createElement(List.Item.Detail, {
        markdown: `# ${label}`, metadata: React.createElement(List.Item.Detail.Metadata, null,
          React.createElement(List.Item.Detail.Metadata.Label, { title: 'Status', text: label }),
          React.createElement(List.Item.Detail.Metadata.Separator),
          React.createElement(List.Item.Detail.Metadata.TagList, { title: 'Tags' },
            React.createElement(List.Item.Detail.Metadata.TagList.Item, { text: 'One' }))),
      }), actions: React.createElement(Action, { title: 'Update', onAction: () => setLabel('Updated') }) }),
      React.createElement(List.Item, { title: 'Second' }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.equal(views.at(-1).isShowingDetail, true);
    assert.deepEqual(views.at(-1).items[0].detail, { markdown: '# Initial', metadata: [
      { kind: 'label', title: 'Status', text: 'Initial' }, { kind: 'separator' },
      { kind: 'tags', title: 'Tags', tags: ['One'] },
    ] });
    await session.action('1');
    assert.equal(views.at(-1).items[0].detail.markdown, '# Updated');
    await session.search('Second');
    assert.equal(views.at(-1).items[0].detail, undefined);
  } finally { session.stop(); }
  const standalone = renderView(() => React.createElement(Detail, { markdown: 'Body',
    metadata: React.createElement(Detail.Metadata, null,
      React.createElement(Detail.Metadata.Link, { title: 'Website', target: 'https://example.com' })) }));
  assert.deepEqual(standalone.metadata, [{ kind: 'link', title: 'Website', text: 'https://example.com', target: 'https://example.com' }]);
});

test('Detail metadata preserves label colors/icons and invokes TagList item actions', async () => {
  const views = [];
  let clicked = 0;
  const session = new ViewSession(() => React.createElement(Detail, {
    markdown: 'Body',
    metadata: React.createElement(Detail.Metadata, null,
      React.createElement(Detail.Metadata.Label, {
        title: 'State', icon: { source: Icon.Circle, fallback: Icon.Star, mask: Image.Mask.Circle, tintColor: Color.Red },
        text: { value: 'Ready', color: Color.Green },
      }),
      React.createElement(Detail.Metadata.TagList, { title: 'Tags' },
        React.createElement(Detail.Metadata.TagList.Item, { text: 'Plain' }),
        React.createElement(Detail.Metadata.TagList.Item, {
          text: 'Run', icon: { source: Icon.Circle, fallback: Icon.Star, mask: Image.Mask.Circle, tintColor: Color.Red }, color: Color.Blue, onAction: () => { clicked += 1; },
        })),
    ),
  }), {}, message => views.push(message.view));
  try {
    await session.start();
    assert.deepEqual(views.at(-1).metadata, [
      { kind: 'label', title: 'State', text: 'Ready', text_color: Color.Green,
        icon: Icon.Circle, icon_mask: Image.Mask.Circle, icon_fallback: Icon.Star, icon_tint: Color.Red },
      { kind: 'tags', title: 'Tags', tags: ['Plain', 'Run'], tag_items: [
        { text: 'Plain' },
        { text: 'Run', icon: Icon.Circle, icon_mask: Image.Mask.Circle, icon_fallback: Icon.Star,
          icon_tint: Color.Red, color: Color.Blue, action: '1' },
      ] },
    ]);
    await session.action('1');
    assert.equal(clicked, 1);
  } finally { session.stop(); }
});

test('List.Item.Detail registers TagList item actions', async () => {
  const views = [];
  let clicked = 0;
  const detail = React.createElement(List.Item.Detail, {
    markdown: 'Body',
    metadata: React.createElement(List.Item.Detail.Metadata, null,
      React.createElement(List.Item.Detail.Metadata.TagList, { title: 'Actions' },
        React.createElement(List.Item.Detail.Metadata.TagList.Item, {
          text: 'CLICK',
          onAction: () => { clicked += 1; },
        }))),
  });
  const session = new ViewSession(() => React.createElement(List, { isShowingDetail: true },
    React.createElement(List.Item, { title: 'Item', detail })),
  {}, message => views.push(message.view));
  try {
    await session.start();
    assert.deepEqual(views.at(-1).items[0].detail.metadata, [
      { kind: 'tags', title: 'Actions', tags: ['CLICK'], tag_items: [{ text: 'CLICK', action: '1' }] },
    ]);
    await session.action('1');
    assert.equal(clicked, 1);
  } finally { session.stop(); }
});

test('List accessory text objects preserve their value and color', () => {
  const view = renderView(() => React.createElement(List, null,
    React.createElement(List.Item, {
      title: 'Accessory',
      accessories: [{ text: { value: 'READY', color: Color.Green } }],
    }),
  ));
  assert.deepEqual(view.items[0].accessory_data, [{ text: 'READY', color: Color.Green }]);
  assert.deepEqual(view.items[0].accessories, ['READY']);
});

test('List and Grid search dropdown changes options through React callbacks', async () => {
  for (const Component of [List, Grid]) {
    const views = [];
    function Screen() {
      const [filter, setFilter] = React.useState('all');
      return React.createElement(Component, { searchBarAccessory: React.createElement(Component.Dropdown,
        { tooltip: 'Category', value: filter, onChange: setFilter },
        React.createElement(Component.Dropdown.Section, null,
          React.createElement(Component.Dropdown.Item, { value: 'all', title: 'All' }),
          React.createElement(Component.Dropdown.Item, { value: 'books', title: 'Books' }))) },
      React.createElement(Component.Item, { title: filter }));
    }
    const session = new ViewSession(Screen, {}, message => views.push(message.view));
    try {
      await session.start();
      assert.deepEqual(views.at(-1).searchBarAccessory, { tooltip: 'Category', value: 'all', options: [
        { value: 'all', title: 'All' }, { value: 'books', title: 'Books' },
      ] });
      await session.selectDropdown('books');
      assert.equal(views.at(-1).items[0].title, 'books');
      assert.equal(views.at(-1).searchBarAccessory.value, 'books');
      await assert.rejects(session.selectDropdown('missing'), /unknown search dropdown option/);
    } finally { session.stop(); }
  }
});

test('search dropdown preserves throttle, icon and keywords metadata', async () => {
  const session = new ViewSession(() => React.createElement(List, {
    searchBarAccessory: React.createElement(List.Dropdown, { tooltip: 'Category', throttle: true },
      React.createElement(List.Dropdown.Item, {
        value: 'all', title: 'All', icon: Icon.Circle, keywords: ['everything']
      })),
  }, React.createElement(List.Item, { title: 'Item' })), {}, () => {});
  try {
    await session.start();
    assert.deepEqual(session.snapshot().searchBarAccessory, {
      tooltip: 'Category', throttle: true, value: 'all',
      options: [{ value: 'all', title: 'All', icon: Icon.Circle, keywords: ['everything'] }],
    });
  } finally { session.stop(); }
});

test('useId stays stable and useActionPanel updates active actions', async () => {
  const ids = [];
  const views = [];
  const events = [];
  function Screen() {
    const id = useId();
    ids.push(id);
    const panel = useActionPanel();
    return React.createElement(List, null, React.createElement(List.Item, { title: id,
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action, { title: 'Change actions', onAction: () => panel.update(
          React.createElement(ActionPanel, null,
            React.createElement(Action, { title: 'Updated', onAction: () => events.push('updated') }))) })) }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.equal(views.at(-1).items[0].actions[0].title, 'Change actions');
    await session.action('1');
    assert.equal(views.at(-1).items[0].actions[0].title, 'Updated');
    await session.action('1');
    assert.deepEqual(events, ['updated']);
    assert.equal(new Set(ids).size, 1);
  } finally { session.stop(); }
});

test('custom action components render with hooks and action-panel context', async () => {
  const views = [];
  const events = [];
  function CustomActions() {
    const panel = useActionPanel();
    return React.createElement(ActionPanel, null,
      React.createElement(Action, { title: 'Change from custom component', onAction: () => panel.update(
        React.createElement(ActionPanel, null,
          React.createElement(Action, { title: 'Updated custom action', onAction: () => events.push('updated') }))) }));
  }
  function Screen() {
    return React.createElement(List, null, React.createElement(List.Item, {
      title: 'Item', actions: React.createElement(CustomActions) }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.equal(views.at(-1).items[0].actions[0].title, 'Change from custom component');
    await session.action('1');
    assert.equal(views.at(-1).items[0].actions[0].title, 'Updated custom action');
    await session.action('1');
    assert.deepEqual(events, ['updated']);
  } finally { session.stop(); }
});

test('useCachedState persists across sessions and synchronizes mounted components', async () => {
  const data = await mkdtemp(join(tmpdir(), 'xcast-cached-state-'));
  const previous = process.env.XCAST_DATA_DIR;
  process.env.XCAST_DATA_DIR = data;
  configureRuntime({ root: join(data, 'extension') });
  const views = [];
  function Counter({ label }) {
    const [count, setCount] = useCachedState('counter', 0, { cacheNamespace: 'test' });
    return React.createElement(List.Item, { title: `${label}:${count}`, actions: React.createElement(ActionPanel, null,
      React.createElement(Action, { title: `Increment ${label}`, onAction: () => setCount(value => value + 1) })) });
  }
  function Screen() { return React.createElement(List, null,
    React.createElement(Counter, { label: 'first' }), React.createElement(Counter, { label: 'second' })); }
  try {
    for (let run = 0; run < 2; run++) {
      const session = new ViewSession(Screen, {}, message => views.push(message.view));
      try {
        await session.start();
        assert.deepEqual(views.at(-1).items.map(item => item.title),
          run === 0 ? ['first:0', 'second:0'] : ['first:1', 'second:1']);
        if (run === 0) {
          await session.action('1');
          assert.deepEqual(views.at(-1).items.map(item => item.title), ['first:1', 'second:1']);
        }
      } finally { session.stop(); }
    }
    assert.equal(new Cache({ namespace: 'other' }).get('counter'), undefined);
  } finally {
    if (previous === undefined) delete process.env.XCAST_DATA_DIR;
    else process.env.XCAST_DATA_DIR = previous;
    await rm(data, { recursive: true, force: true });
  }
});

test('useLocalStorage loads JSON values, persists updates, and removes them', async () => {
  const data = await mkdtemp(join(tmpdir(), 'xcast-local-storage-hook-'));
  const previous = process.env.XCAST_DATA_DIR;
  process.env.XCAST_DATA_DIR = data;
  configureRuntime({ root: join(data, 'extension') });
  function Screen() {
    const { value, setValue, removeValue, isLoading } = useLocalStorage('todos', ['initial']);
    return React.createElement(List, null, React.createElement(List.Item, {
      title: isLoading ? 'Loading' : value?.join(',') ?? 'undefined',
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action, { title: 'Set', onAction: () => setValue(['saved', 'value']) }),
        React.createElement(Action, { title: 'Remove', onAction: removeValue })),
    }));
  }
  async function waitForTitle(session, title) {
    for (let attempt = 0; attempt < 50; attempt++) {
      if (session.snapshot().items[0].title === title) return;
      await new Promise(resolve => setTimeout(resolve, 10));
    }
    assert.equal(session.snapshot().items[0].title, title);
  }
  try {
    const first = new ViewSession(Screen, {}, () => {});
    try {
      await first.start();
      await waitForTitle(first, 'initial');
      await first.action(first.snapshot().items[0].actions[0].id);
      await waitForTitle(first, 'saved,value');
    } finally { first.stop(); }
    const second = new ViewSession(Screen, {}, () => {});
    try {
      await second.start();
      await waitForTitle(second, 'saved,value');
      await second.action(second.snapshot().items[0].actions[1].id);
      await waitForTitle(second, 'undefined');
    } finally { second.stop(); }
    assert.equal(await LocalStorage.getItem('todos'), undefined);
  } finally {
    if (previous === undefined) delete process.env.XCAST_DATA_DIR;
    else process.env.XCAST_DATA_DIR = previous;
    await rm(data, { recursive: true, force: true });
  }
});

test('usePromise tracks arguments, ignores stale results, revalidates and rolls back failed mutations', async () => {
  const pending = [];
  const callbacks = [];
  let hook;
  function Screen() {
    const [query, setQuery] = React.useState('first');
    const abortable = React.useRef();
    hook = usePromise(value => new Promise(resolve => pending.push({ value, resolve, signal: abortable.current?.signal })), [query], {
      abortable,
      onWillExecute: args => callbacks.push(`start:${args[0]}`),
      onData: data => callbacks.push(`data:${data}`),
      onError: error => callbacks.push(`error:${error.message}`),
    });
    return React.createElement(List, { isLoading: hook.isLoading }, React.createElement(List.Item, {
      title: hook.data ?? 'empty',
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action, { title: 'Next', onAction: () => setQuery('second') }),
        React.createElement(Action, { title: 'Reload', onAction: hook.revalidate })),
    }));
  }
  async function until(predicate) {
    for (let i = 0; i < 100 && !predicate(); i++) await new Promise(resolve => setTimeout(resolve, 5));
    assert.ok(predicate(), 'expected asynchronous hook update');
  }
  const session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    await until(() => pending.length === 1);
    assert.equal(hook.isLoading, true);
    await session.action(session.snapshot().items[0].actions[0].id);
    await until(() => pending.length === 2);
    assert.equal(pending[0].signal.aborted, true);
    assert.equal(pending[1].signal.aborted, false);
    pending[0].resolve('stale');
    await new Promise(resolve => setTimeout(resolve, 0));
    assert.equal(hook.data, undefined);
    pending[1].resolve('fresh');
    await until(() => hook.data === 'fresh');
    assert.deepEqual(callbacks, ['start:first', 'start:second', 'data:fresh']);
    const rejected = Promise.reject(new Error('mutation failed'));
    await assert.rejects(hook.mutate(rejected, { optimisticUpdate: data => `${data}!` }), /mutation failed/);
    await until(() => hook.data === 'fresh');
    const reloading = session.action(session.snapshot().items[0].actions[1].id);
    await until(() => pending.length === 3);
    assert.equal(hook.data, 'fresh');
    pending[2].resolve('revalidated');
    await reloading;
    await until(() => hook.data === 'revalidated');
    assert.equal(await hook.mutate(Promise.resolve('updated'), { optimisticUpdate: data => `${data}!` }), 'updated');
    await until(() => pending.length === 4);
    assert.equal(hook.data, 'revalidated!');
    pending[3].resolve('final');
    await until(() => hook.data === 'final');
  } finally { session.stop(); }
});

test('usePromise respects execute=false and can skip revalidation after mutation', async () => {
  let calls = 0;
  let hook;
  function Screen() {
    const [execute, setExecute] = React.useState(false);
    hook = usePromise(async () => ++calls, [], { execute });
    return React.createElement(List, null, React.createElement(List.Item, {
      title: hook.data === undefined ? 'Waiting' : String(hook.data),
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action, { title: 'Start', onAction: () => setExecute(true) })),
    }));
  }
  const session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    assert.equal(hook.isLoading, false);
    assert.equal(calls, 0);
    await session.action(session.snapshot().items[0].actions[0].id);
    for (let i = 0; i < 50 && hook.data !== 1; i++) await new Promise(resolve => setTimeout(resolve, 5));
    assert.equal(hook.data, 1);
    assert.equal(await hook.mutate(Promise.resolve('saved'), { shouldRevalidateAfter: false }), 'saved');
    assert.equal(calls, 1);
  } finally { session.stop(); }
});

test('paginated usePromise accumulates pages, passes cursor and last item, and resets on revalidate', async () => {
  const requests = [];
  let hook;
  function Screen() {
    hook = usePromise(() => async ({ page, lastItem, cursor }) => {
      requests.push({ page, lastItem, cursor });
      return { data: [page + 1], hasMore: page < 1, cursor: `cursor-${page}` };
    });
    return React.createElement(List, { pagination: hook.pagination },
      (hook.data ?? []).map(value => React.createElement(List.Item, { key: value, title: String(value) })));
  }
  const session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    for (let i = 0; i < 50 && !hook.data; i++) await new Promise(resolve => setTimeout(resolve, 5));
    assert.deepEqual(hook.data, [1]);
    assert.deepEqual(session.snapshot().pagination, { hasMore: true });
    await session.loadMore();
    assert.deepEqual(hook.data, [1, 2]);
    assert.deepEqual(requests, [
      { page: 0, lastItem: undefined, cursor: undefined },
      { page: 1, lastItem: 1, cursor: 'cursor-0' },
    ]);
    assert.deepEqual(session.snapshot().pagination, { hasMore: false });
    await session.loadMore();
    assert.equal(requests.length, 2);
    assert.deepEqual(await hook.revalidate(), [1]);
    for (let i = 0; i < 50 && requests.length < 3; i++) await new Promise(resolve => setTimeout(resolve, 5));
    assert.deepEqual(requests[2], { page: 0, lastItem: undefined, cursor: undefined });
    for (let i = 0; i < 50 && hook.data?.length !== 1; i++) await new Promise(resolve => setTimeout(resolve, 5));
    assert.deepEqual(hook.data, [1]);
  } finally { session.stop(); }
});

test('useCachedPromise restores stale data across command runs and separates argument caches', async () => {
  const data = await mkdtemp(join(tmpdir(), 'xcast-cached-promise-'));
  const previous = process.env.XCAST_DATA_DIR;
  process.env.XCAST_DATA_DIR = data;
  configureRuntime({ root: join(data, 'extension'), command: { name: 'cached' } });
  const pending = [];
  let hook;
  function Screen() {
    const [query, setQuery] = React.useState('one');
    hook = useCachedPromise(value => new Promise(resolve => pending.push({ value, resolve })), [query], {
      initialData: 'initial',
    });
    return React.createElement(List, null, React.createElement(List.Item, {
      title: hook.data,
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action, { title: 'Next', onAction: () => setQuery('two') })),
    }));
  }
  async function until(predicate) {
    for (let i = 0; i < 50 && !predicate(); i++) await new Promise(resolve => setTimeout(resolve, 5));
    assert.ok(predicate(), 'expected cached promise update');
  }
  try {
    const first = new ViewSession(Screen, {}, () => {});
    try {
      await first.start();
      await until(() => pending.length === 1);
      assert.equal(hook.data, 'initial');
      pending[0].resolve('saved-one');
      await until(() => hook.data === 'saved-one');
      await first.action(first.snapshot().items[0].actions[0].id);
      await until(() => pending.length === 2);
      assert.equal(hook.data, 'initial');
      pending[1].resolve('saved-two');
      await until(() => hook.data === 'saved-two');
    } finally { first.stop(); }
    const second = new ViewSession(Screen, {}, () => {});
    try {
      await second.start();
      assert.equal(hook.data, 'saved-one');
      await until(() => pending.length === 3);
      pending[2].resolve('fresh-one');
      await until(() => hook.data === 'fresh-one');
      await second.action(second.snapshot().items[0].actions[0].id);
      await until(() => pending.length === 4);
      assert.equal(hook.data, 'saved-two');
    } finally { second.stop(); }
  } finally {
    if (previous === undefined) delete process.env.XCAST_DATA_DIR;
    else process.env.XCAST_DATA_DIR = previous;
    await rm(data, { recursive: true, force: true });
  }
});

test('useForm validates, focuses the first error, tracks values and resets', async () => {
  const messages = [];
  const submissions = [];
  let form;
  function Screen() {
    form = useForm({
      initialValues: { name: '', agree: false },
      validation: { name: FormValidation.Required, agree: value => value ? undefined : 'Please agree' },
      onSubmit: values => { submissions.push(values); },
    });
    return React.createElement(Form, { actions: React.createElement(ActionPanel, null,
      React.createElement(Action.SubmitForm, { title: 'Save', onSubmit: form.handleSubmit })) },
    React.createElement(Form.TextField, { title: 'Name', ...form.itemProps.name }),
    React.createElement(Form.Checkbox, { title: 'Agree', ...form.itemProps.agree }));
  }
  async function until(predicate) {
    for (let i = 0; i < 100 && !predicate(); i++) await new Promise(resolve => setTimeout(resolve, 5));
    assert.ok(predicate(), 'expected asynchronous form ref update');
  }
  const session = new ViewSession(Screen, {}, message => messages.push(message));
  try {
    await session.start();
    await session.action('1');
    assert.equal(submissions.length, 0);
    assert.equal(session.snapshot().fields[0].error, 'The item is required');
    assert.ok(messages.some(message => message.type === 'focus_request' && message.field_id === 'name'));
    await session.field('name', 'Ada');
    assert.equal(session.snapshot().fields[0].error, undefined);
    await session.field('agree', true);
    assert.deepEqual(form.values, { name: 'Ada', agree: true });
    await session.action('1');
    assert.deepEqual(submissions, [{ name: 'Ada', agree: true }]);
    form.setValidationError('name', 'Custom error');
    await session.flush();
    assert.equal(session.snapshot().fields[0].error, 'Custom error');
    form.reset();
    // reset() clears errors and resets field refs. Ref reset callbacks may
    // subsequently update the form state to each field's native default.
    await until(() => messages.filter(message => message.type === 'field_reset').length >= 2);
    await session.flush();
    assert.deepEqual(form.values, { name: '', agree: false });
    assert.equal(session.snapshot().fields[0].value, '');
    form.setValue('name', previous => previous + 'Grace');
    await session.flush();
    assert.equal(form.values.name, 'Grace');
    assert.equal(session.snapshot().fields[0].error, undefined);
  } finally { session.stop(); }
});

test('worker resolves @raycast/utils in an extension command', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-utils-import-'));
  const data = await mkdtemp(join(tmpdir(), 'xcast-utils-data-'));
  try {
    await mkdir(join(root, 'dist'));
    await writeFile(join(root, 'package.json'), JSON.stringify({
      name: 'fixture', commands: [{ name: 'screen', mode: 'view' }],
    }));
    await writeFile(join(root, 'dist/package.json'), '{"type":"module"}');
    await writeFile(join(root, 'dist/screen.js'), `
      import React from 'react';
      import { List } from '@raycast/api';
      import { useCachedState } from '@raycast/utils';
      export default function Screen() {
        const [value] = useCachedState('value', 'utils import accepted');
        return React.createElement(List, null, React.createElement(List.Item, { title: value }));
      }
    `);
    const child = spawn(process.execPath, [new URL('./worker.mjs', import.meta.url).pathname, root], {
      env: { ...process.env, XCAST_DATA_DIR: data },
    });
    let buffer = '';
    const messages = [];
    child.stdout.setEncoding('utf8').on('data', chunk => {
      buffer += chunk;
      while (buffer.includes('\n')) {
        const index = buffer.indexOf('\n');
        const message = JSON.parse(buffer.slice(0, index));
        buffer = buffer.slice(index + 1);
        messages.push(message);
        if (message.type === 'ready') child.stdin.write(JSON.stringify({ type: 'invoke', request_id: '1', command: 'screen' }) + '\n');
        if (message.type === 'result') child.stdin.end();
      }
    });
    await new Promise((resolve, reject) => { child.on('close', resolve); child.on('error', reject); });
    assert.equal(messages.find(message => message.type === 'result')?.ok, true);
    assert.equal(messages.find(message => message.type === 'view')?.view.items[0].title, 'utils import accepted');
  } finally {
    await rm(root, { recursive: true, force: true });
    await rm(data, { recursive: true, force: true });
  }
});

test('worker associates queued search controls with ordered snapshot revisions', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-search-revision-'));
  const data = await mkdtemp(join(tmpdir(), 'xcast-search-revision-data-'));
  try {
    await mkdir(join(root, 'dist'));
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'fixture', commands: [{ name: 'screen', mode: 'view' }] }));
    await writeFile(join(root, 'dist/package.json'), '{"type":"module"}');
    await writeFile(join(root, 'dist/screen.js'), `
      import React from 'react'; import { List } from '@raycast/api';
      export default function Screen() { const [value, setValue] = React.useState('');
        return React.createElement(List, { searchText: value, onSearchTextChange: text => setValue(text === 'typed' ? 'normalized' : text) }, React.createElement(List.Item, { title: value })); }
    `);
    const child = spawn(process.execPath, [new URL('./worker.mjs', import.meta.url).pathname, root], { env: { ...process.env, XCAST_DATA_DIR: data } });
    let buffer = ''; const views = []; let sent = false;
    child.stdout.setEncoding('utf8').on('data', chunk => {
      buffer += chunk;
      while (buffer.includes('\n')) {
        const index = buffer.indexOf('\n'); const message = JSON.parse(buffer.slice(0, index)); buffer = buffer.slice(index + 1);
        if (message.type === 'ready') child.stdin.write(JSON.stringify({ type: 'invoke', request_id: '1', command: 'screen' }) + '\n');
        if (message.type === 'view') {
          views.push(message);
          if (!sent) { sent = true; child.stdin.write(JSON.stringify({ type: 'search', request_id: '2', text: 'typed', search_revision: 1 }) + '\n'); child.stdin.write(JSON.stringify({ type: 'search', request_id: '3', text: 'typed-again', search_revision: 2 }) + '\n'); }
          if (message.searchRevision === 2) { child.stdin.write(JSON.stringify({ type: 'close', request_id: '4' }) + '\n'); child.stdin.end(); }
        }
      }
    });
    await new Promise((resolve, reject) => { child.on('close', resolve); child.on('error', reject); });
    assert.deepEqual(views.filter(view => view.searchRevision > 0).map(view => view.searchRevision), [1, 2]);
    assert.equal(views.find(view => view.searchRevision === 1).view.searchText, 'normalized');
    assert.equal(views.find(view => view.searchRevision === 2).view.searchText, 'typed-again');
  } finally { await rm(root, { recursive: true, force: true }); await rm(data, { recursive: true, force: true }); }
});

test('preference defaults merge with command defaults and configured values', () => {
  configureRuntime({ root: '/tmp/xcast-fixture', manifest: { preferences: [
    { name: 'region', default: 'west' }, { name: 'count', default: '1' }] },
  command: { preferences: [{ name: 'count', default: '5' }] } });
  const previous = process.env.XCAST_EXTENSION_PREFERENCES;
  try {
    delete process.env.XCAST_EXTENSION_PREFERENCES;
    assert.deepEqual(getPreferenceValues(), { region: 'west', count: '5' });
    process.env.XCAST_EXTENSION_PREFERENCES = '{"region":"east"}';
    assert.deepEqual(getPreferenceValues(), { region: 'east', count: '5' });
  } finally {
    if (previous === undefined) delete process.env.XCAST_EXTENSION_PREFERENCES;
    else process.env.XCAST_EXTENSION_PREFERENCES = previous;
  }
});

test('preference values can arrive in the invoke runtime without environment plaintext', () => {
  const previous = process.env.XCAST_EXTENSION_PREFERENCES;
  try {
    process.env.XCAST_EXTENSION_PREFERENCES = '{"region":"stale-env"}';
    configureRuntime({ root: '/tmp/xcast-fixture', preferences: { region: 'secure-east' },
      manifest: { preferences: [
        { name: 'region', default: 'west' }, { name: 'count', default: '1' }] },
      command: { preferences: [{ name: 'count', default: '5' }] } });
    assert.deepEqual(getPreferenceValues(), { region: 'secure-east', count: '5' });
  } finally {
    if (previous === undefined) delete process.env.XCAST_EXTENSION_PREFERENCES;
    else process.env.XCAST_EXTENSION_PREFERENCES = previous;
  }
});

test('environment exposes command paths and metadata', () => {
  configureRuntime({ root: '/tmp/xcast-fixture', manifest: { name: 'sample', author: 'Ada' },
    command: { name: 'search', mode: 'view' } });
  assert.equal(environment.entryPointName, 'search');
  assert.equal(environment.entryPointMode, 'view');
  assert.equal(environment.ownerOrAuthorName, 'Ada');
  assert.equal(environment.assetsPath, '/tmp/xcast-fixture/assets');
  assert.match(environment.supportPath, /extensions\/[a-f0-9]{64}$/);
  assert.equal(environment.canAccess(WindowManagement), true);
  assert.equal(environment.canAccess({}), false);
});

test('environment.launchType follows each runtime invocation', () => {
  configureRuntime({ manifest: { name: 'sample', author: 'Ada' }, command: { name: 'search', mode: 'view' }, launchType: 'userInitiated' });
  assert.equal(environment.launchType, 'userInitiated');
  configureRuntime({ manifest: { name: 'sample', author: 'Ada' }, command: { name: 'search', mode: 'view' }, launchType: 'background' });
  assert.equal(environment.launchType, 'background');
  configureRuntime({ manifest: { name: 'sample', author: 'Ada' }, command: { name: 'search', mode: 'view' }, launchType: 'userInitiated' });
  assert.equal(environment.launchType, 'userInitiated');
});

test('environment appearance, text size, version, and development mode follow host runtime values', () => {
  configureRuntime({ manifest: { name: 'sample', author: 'Ada' }, command: { name: 'search', mode: 'view' },
    appearance: 'light', textSize: 'large', raycastVersion: '9.9.9', isDevelopment: false });
  assert.equal(environment.appearance, 'light');
  assert.equal(environment.theme, 'light');
  assert.equal(environment.textSize, 'large');
  assert.equal(environment.raycastVersion, '9.9.9');
  assert.equal(environment.isDevelopment, false);
});

test('environment.canAccess(AI) reflects host capability without exposing credentials', () => {
  const previous = process.env.XCAST_AI_AVAILABLE;
  try {
    delete process.env.XCAST_AI_AVAILABLE;
    assert.equal(environment.canAccess(AI), false);
    process.env.XCAST_AI_AVAILABLE = '1';
    assert.equal(environment.canAccess(AI), true);
    assert.equal(environment.canAccess(unstable_AI), true);
    process.env.XCAST_AI_AVAILABLE = '0';
    assert.equal(environment.canAccess(AI), false);
  } finally {
    if (previous === undefined) delete process.env.XCAST_AI_AVAILABLE;
    else process.env.XCAST_AI_AVAILABLE = previous;
  }
});

test('clipboard read and clear use host calls', async () => {
  const calls = [];
  configureRuntime({ send: message => {
    calls.push(message);
    queueMicrotask(() => handleHostResult({ call_id: message.call_id, ok: true,
      value: message.method === 'clipboard_read' ? { text: 'hello' } : null }));
  } });
  assert.deepEqual(await Clipboard.read(), { text: 'hello' });
  await Clipboard.clear();
  assert.deepEqual(calls.map(call => call.method), ['clipboard_read', 'clipboard_clear']);
});

test('clipboard file and HTML preserve their public content shape', async () => {
  const calls = [];
  configureRuntime({ send: message => {
    calls.push(message);
    queueMicrotask(() => handleHostResult({ call_id: message.call_id, ok: true,
      value: message.method === 'clipboard_read' ? { text: 'Example', html: '<b>Example</b>' } : null }));
  } });
  await Clipboard.copy({ file: '/tmp/example.txt' });
  await Clipboard.copy({ html: '<b>Example</b>', text: 'Example' });
  assert.deepEqual(await Clipboard.read(), { text: 'Example', html: '<b>Example</b>' });
  assert.equal(await Clipboard.readText(), 'Example');
  assert.deepEqual(await Clipboard.read({ offset: 1 }), { text: 'Example', html: '<b>Example</b>' });
  assert.equal(calls.at(-1).payload.offset, 1);
  for (const offset of [-1, 0.5, '1', 6, NaN, null]) await assert.rejects(Clipboard.read({ offset }), /offset must be an integer/);
  assert.deepEqual(calls.slice(0, 2).map(call => call.payload), [
    { file: '/tmp/example.txt' }, { html: '<b>Example</b>', text: 'Example' },
  ]);
});

test('clipboard accepts every Node PathLike file form', async () => {
  const calls = [];
  configureRuntime({ send: message => {
    calls.push(message);
    queueMicrotask(() => handleHostResult({ call_id: message.call_id, ok: true, value: null }));
  } });
  await Clipboard.copy({ file: Buffer.from('/tmp/example.txt') });
  await Clipboard.paste({ file: new URL('file:///tmp/a%20b.txt') });
  assert.deepEqual(calls.map(call => call.payload), [
    { file: '/tmp/example.txt' },
    { file: '/tmp/a b.txt', closeMainWindow: true },
  ]);
  await assert.rejects(Clipboard.copy({ file: new URL('https://example.com/a') }), /scheme file/);
  await assert.rejects(Clipboard.copy({ file: 42 }), /path must be a string, Buffer, or file URL/);
  await Clipboard.copy({ file: Buffer.from([0x2f, 0xff]) });
  await Clipboard.copy({ file: new URL('file:///tmp/%FF') });
  assert.deepEqual(calls.slice(-2).map(call => call.payload.file), [
    { base64: 'L/8=' }, { base64: 'L3RtcC//' },
  ]);
});

test('open accepts an HTTPS URL object', async () => {
  const calls = [];
  configureRuntime({ send: message => {
    calls.push(message);
    queueMicrotask(() => handleHostResult({ call_id: message.call_id, ok: true, value: null }));
  } });
  await open(new URL('https://example.com/path'));
  assert.deepEqual(calls[0].payload, { target: 'https://example.com/path' });
});

test('clipboard decodes binary file paths from the host', async () => {
  configureRuntime({ send: message => queueMicrotask(() => handleHostResult({
    call_id: message.call_id, ok: true, value: { file: { base64: 'L3RtcC//' } },
  })) });
  const result = await Clipboard.read();
  assert.deepEqual(result.file, Buffer.from([0x2f, 0x74, 0x6d, 0x70, 0x2f, 0xff]));
});

test('copy action accepts a number and calls onCopy after the host responds', async () => {
  const calls = [];
  configureRuntime({ send: message => {
    calls.push(message);
    queueMicrotask(() => handleHostResult({ call_id: message.call_id, ok: true, value: null }));
  } });
  const copied = [];
  function Screen() {
    return React.createElement(List, null, React.createElement(List.Item, { title: 'Number',
      actions: React.createElement(Action.CopyToClipboard, { content: 42, onCopy: value => copied.push(value) }) }));
  }
  const session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    await session.action('1');
    assert.deepEqual(calls.map(call => [call.method, call.payload]), [['clipboard_copy', { text: '42' }]]);
    assert.deepEqual(copied, [42]);
  } finally { session.stop(); }
});

test('Clipboard.paste and Action.Paste delegate to host and await successful paste', async () => {
  const calls = [];
  const pasted = [];
  configureRuntime({ send: message => {
    calls.push(message);
    queueMicrotask(() => handleHostResult({ call_id: message.call_id, ok: true, value: null }));
  } });
  await Clipboard.paste(42, { closeMainWindow: false });
  function Screen() {
    return React.createElement(List, null, React.createElement(List.Item, { title: 'Paste',
      actions: React.createElement(Action.Paste, { content: 'hello', onPaste: value => pasted.push(value) }) }));
  }
  const session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    await session.action('1');
    assert.deepEqual(calls.map(call => [call.method, call.payload]), [
      ['clipboard_paste', { text: '42', closeMainWindow: false }],
      ['clipboard_paste', { text: 'hello', closeMainWindow: true }],
    ]);
    assert.deepEqual(pasted, ['hello']);
  } finally { session.stop(); }
});

test('Action.ToggleQuickLook uses the selected item quickLook path', async () => {
  const calls = [];
  configureRuntime({ send: message => {
    calls.push(message);
    queueMicrotask(() => handleHostResult({ call_id: message.call_id, ok: true, value: null }));
  } });
  const session = new ViewSession(() => React.createElement(List, null,
    React.createElement(List.Item, { id: 'file', title: 'Preview', quickLook: { path: '/tmp/example.txt', name: 'Example' },
      actions: React.createElement(ActionPanel, null, React.createElement(Action.ToggleQuickLook)) })), {}, () => {});
  try {
    await session.start();
    const view = session.snapshot();
    assert.deepEqual(view.items[0].quick_look, { path: '/tmp/example.txt', name: 'Example' });
    assert.equal(view.items[0].actions[0].title, 'Quick Look');
    await session.action(view.items[0].actions[0].id);
    assert.deepEqual(calls.map(call => [call.method, call.payload]), [['quick_look', { path: '/tmp/example.txt' }]]);
  } finally { session.stop(); }
});

test('Quick Look accepts Raycast PathLike URLs and normalizes them once', async () => {
  const calls = [];
  configureRuntime({ send: message => {
    calls.push(message);
    queueMicrotask(() => handleHostResult({ call_id: message.call_id, ok: true, value: null }));
  } });
  const session = new ViewSession(() => React.createElement(List, null,
    React.createElement(List.Item, {
      id: 'url-file', title: 'URL Preview',
      quickLook: { path: new URL('file:///tmp/url-preview.txt'), name: 'URL Preview' },
      actions: React.createElement(ActionPanel, null, React.createElement(Action.ToggleQuickLook)),
    })), {}, () => {});
  try {
    await session.start();
    const view = session.snapshot();
    assert.deepEqual(view.items[0].quick_look, { path: '/tmp/url-preview.txt', name: 'URL Preview' });
    await session.action(view.items[0].actions[0].id);
    assert.deepEqual(calls.map(call => [call.method, call.payload]), [['quick_look', { path: '/tmp/url-preview.txt' }]]);
  } finally { session.stop(); }
});

test('Action.InstallMCPServer uses the host-owned installation path', async () => {
  const calls = [];
  configureRuntime({ send: message => {
    calls.push(message);
    queueMicrotask(() => handleHostResult({ call_id: message.call_id, ok: true, value: { installed: true } }));
  } });
  const server = { name: 'Demo', transport: 'stdio', command: 'npx', args: ['-y', 'demo'] };
  const session = new ViewSession(() => React.createElement(List, null,
    React.createElement(List.Item, { title: 'MCP', actions: React.createElement(ActionPanel, null,
      React.createElement(Action.InstallMCPServer, { server })) })), {}, () => {});
  try {
    await session.start();
    await session.action(session.snapshot().items[0].actions[0].id);
    assert.deepEqual(calls.filter(call => call.type === 'host_call').map(call => [call.method, call.payload]), [['install_mcp_server', { server }]]);
  } finally { session.stop(); }
});

test('open and Finder actions call host before callbacks', async () => {
  const calls = [];
  configureRuntime({ send: message => {
    calls.push(message);
    queueMicrotask(() => handleHostResult({ call_id: message.call_id, ok: true, value: null }));
  } });
  const events = [];
  function Screen() {
    return React.createElement(List, null, React.createElement(List.Item, { title: 'File',
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action.Open, { title: 'Open', target: '/tmp/a', onOpen: path => events.push(path) }),
        React.createElement(Action.ShowInFinder, { path: '/tmp/a', onShow: path => events.push(path) })) }));
  }
  const session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    await session.action('1');
    await session.action('2');
    assert.deepEqual(calls.map(call => [call.method, call.payload]), [
      ['open', { target: '/tmp/a' }],
      ['show_in_finder', { path: '/tmp/a' }],
    ]);
    assert.deepEqual(events, ['/tmp/a', '/tmp/a']);
  } finally { session.stop(); }
});

test('navigation onPop runs when the pushed page is removed', async () => {
  const events = [];
  function Screen() {
    return React.createElement(List, null, React.createElement(List.Item, { title: 'Root',
      actions: React.createElement(Action.Push, { title: 'Next', target: React.createElement(Detail, { markdown: 'Next' }),
        onPush: () => events.push('push'), onPop: () => events.push('pop') }) }));
  }
  const session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    await session.action('1');
    await session.pop();
    assert.deepEqual(events, ['push', 'pop']);
  } finally { session.stop(); }
});

test('Action.Push commits the target page before onPush and returns parent state through onPop', async () => {
  const events = [];
  function PushedPage() {
    return React.createElement(Detail, { markdown: '# Pushed' });
  }
  function Screen() {
    const [state, setState] = React.useState('ROOT');
    return React.createElement(List, null, React.createElement(List.Item, {
      title: state,
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action.Push, {
          title: 'Push',
          target: React.createElement(PushedPage),
          onPush: () => { events.push(`push:${state}`); setState('PUSHED'); },
          onPop: () => { events.push(`pop:${state}`); setState('RETURNED'); },
        })),
    }));
  }
  const session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    assert.equal(session.snapshot().items[0].title, 'ROOT');
    await session.action(session.snapshot().items[0].actions[0].id);
    assert.equal(session.snapshot().kind, 'detail');
    assert.equal(session.snapshot().markdown, '# Pushed');
    assert.deepEqual(events, ['push:ROOT']);
    await session.pop();
    assert.equal(session.snapshot().items[0].title, 'RETURNED');
    assert.deepEqual(events, ['push:ROOT', 'pop:ROOT']);
  } finally { session.stop(); }
});

test('initial view snapshots include grid, detail, and empty states', () => {
  assert.deepEqual(renderView(() => React.createElement(Grid, null,
    React.createElement(Grid.Item, { title: 'Tile' }))),
  { kind: 'grid', items: [{ title: 'Tile', subtitle: '' }] });
  assert.deepEqual(renderView(() => React.createElement(Detail, { markdown: '# Heading' })),
    { kind: 'detail', items: [], markdown: '# Heading' });
  assert.deepEqual(renderView(() => React.createElement(List, null,
    React.createElement(List.EmptyView, { title: 'Nothing found' }))),
  { kind: 'list', items: [], empty: 'Nothing found' });
});

test('declarative list actions are included in a view snapshot', () => {
  const actions = React.createElement(ActionPanel, null,
    React.createElement(Action.OpenInBrowser, { url: 'https://example.com', title: 'Visit' }),
    React.createElement(Action.CopyToClipboard, { content: 'hello' }));
  assert.deepEqual(renderView(() => React.createElement(List, null,
    React.createElement(List.Item, { title: 'Result', actions }))), {
      kind: 'list', items: [{ title: 'Result', subtitle: '', actions: [
        { type: 'open', title: 'Visit', target: 'https://example.com' },
        { type: 'copy', title: 'Copy to Clipboard', content: 'hello' },
      ] }],
    });
});

test('view session updates React state and navigates with callback actions', async () => {
  const views = [];
  function Screen() {
    const [count, setCount] = React.useState(0);
    return React.createElement(List, null, React.createElement(List.Item, {
      title: String(count),
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action, { title: 'Increment', onAction: () => setCount(value => value + 1) }),
        React.createElement(Action.Push, { title: 'Details', target: React.createElement(Detail, { markdown: 'More' }) })),
    }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.equal(views.at(-1).items[0].title, '0');
    await session.action('1');
    assert.equal(views.at(-1).items[0].title, '1');
    await session.action('2');
    assert.equal(views.at(-1).kind, 'detail');
    assert.equal(views.at(-1).markdown, 'More');
    await session.pop();
    assert.equal(views.at(-1).items[0].title, '1');
  } finally {
    session.stop();
  }
});

test('List search callback updates the active React view', async () => {
  const views = [];
  function Screen() {
    const [query, setQuery] = React.useState('');
    return React.createElement(List, {
      searchBarPlaceholder: 'Find items', onSearchTextChange: setQuery,
    }, React.createElement(List.Item, { title: query || 'All items' }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.equal(views.at(-1).searchBarPlaceholder, 'Find items');
    await session.search('alpha');
    assert.equal(views.at(-1).items[0].title, 'alpha');
  } finally {
    session.stop();
  }
});

test('List filters titles and subtitles unless filtering is disabled', async () => {
  const views = [];
  function Screen({ filtering }) {
    return React.createElement(List, { filtering },
      React.createElement(List.Item, { title: 'Alpha', subtitle: 'First', actions:
        React.createElement(ActionPanel, null, React.createElement(Action, { title: 'Open', onAction: () => {} })) }),
      React.createElement(List.Item, { title: 'Beta', subtitle: 'Second' }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    await session.search('SECOND');
    assert.deepEqual(views.at(-1).items.map(item => item.title), ['Beta']);
    await session.search('alp');
    assert.deepEqual(views.at(-1).items.map(item => item.title), ['Alpha']);
    assert.equal(views.at(-1).items[0].actions[0].title, 'Open');
    await session.search('missing');
    assert.deepEqual(views.at(-1).items, []);
    await session.search('');
    assert.deepEqual(views.at(-1).items.map(item => item.title), ['Alpha', 'Beta']);
  } finally { session.stop(); }

  const unfiltered = new ViewSession(Screen, { filtering: false }, message => views.push(message.view));
  try {
    await unfiltered.start();
    await unfiltered.search('missing');
    assert.deepEqual(views.at(-1).items.map(item => item.title), ['Alpha', 'Beta']);
  } finally { unfiltered.stop(); }
});

test('Grid delegates filtering to search callback by default', async () => {
  const views = [];
  const queries = [];
  function Screen() {
    return React.createElement(Grid, { searchBarPlaceholder: 'Find tiles', onSearchTextChange: value => queries.push(value) },
      React.createElement(Grid.Item, { title: 'North' }),
      React.createElement(Grid.Item, { title: 'South' }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    await session.search('south');
    assert.deepEqual(queries, ['south']);
    assert.equal(views.at(-1).kind, 'grid');
    assert.equal(views.at(-1).searchBarPlaceholder, 'Find tiles');
    assert.deepEqual(views.at(-1).items.map(item => item.title), ['North', 'South']);
  } finally { session.stop(); }
});

test('List and Grid throttle search callbacks and keep the latest query', async () => {
  const listQueries = [];
  function ListScreen() {
    return React.createElement(List, { throttle: true,
      onSearchTextChange: value => listQueries.push(value) },
    React.createElement(List.Item, { title: 'Result' }));
  }
  const listSession = new ViewSession(ListScreen, {}, () => {});
  try {
    await listSession.start();
    await Promise.all([listSession.search('a'), listSession.search('ab'), listSession.search('abc')]);
    assert.deepEqual(listQueries, ['abc']);
  } finally { listSession.stop(); }

  const gridQueries = [];
  function GridScreen() {
    return React.createElement(Grid, { throttle: true,
      onSearchTextChange: value => gridQueries.push(value) },
    React.createElement(Grid.Item, { title: 'Result' }));
  }
  const gridSession = new ViewSession(GridScreen, {}, () => {});
  try {
    await gridSession.start();
    await Promise.all([gridSession.search('x'), gridSession.search('xy')]);
    assert.deepEqual(gridQueries, ['xy']);
  } finally { gridSession.stop(); }
});

test('Grid filters with explicit filtering despite a search callback', async () => {
  const views = [];
  function Screen() {
    return React.createElement(Grid, { filtering: true, onSearchTextChange: () => {} },
      React.createElement(Grid.Item, { title: 'North' }), React.createElement(Grid.Item, { title: 'South' }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    await session.search('south');
    assert.deepEqual(views.at(-1).items.map(item => item.title), ['South']);
  } finally { session.stop(); }
});

test('Form text fields submit current values and emit controlled updates', async () => {
  const views = [];
  let submitted;
  function Screen() {
    const [name, setName] = React.useState('');
    return React.createElement(Form, {
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action.SubmitForm, { title: 'Save', onSubmit: values => { submitted = values; } })),
    },
      React.createElement(Form.TextField, { id: 'name', title: 'Name', value: name, onChange: setName }),
      React.createElement(Form.TextArea, { id: 'note', title: 'Note', defaultValue: 'draft' }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.equal(views.at(-1).kind, 'form');
    assert.equal(views.at(-1).fields[1].value, 'draft');
    await session.field('name', 'Ada');
    await session.field('note', 'published\nsecond line');
    assert.equal(views.at(-1).fields[0].value, 'Ada');
    await session.action('1');
    assert.deepEqual(submitted, { name: 'Ada', note: 'published\nsecond line' });
  } finally {
    session.stop();
  }
});

test('Form date picker sends Date values to callbacks and rejects invalid dates', async () => {
  const views = [];
  const changes = [];
  let submitted;
  function Screen() {
    return React.createElement(Form, {
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action.SubmitForm, { title: 'Save', onSubmit: values => { submitted = values; } })),
    }, React.createElement(Form.DatePicker, {
      id: 'due', title: 'Due', type: Form.DatePicker.Type.Date,
      defaultValue: new Date(2026, 10, 2), onChange: value => changes.push(value),
    }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.equal(views.at(-1).fields[0].value, '2026-11-02');
    assert.equal(views.at(-1).fields[0].placeholder, 'YYYY-MM-DD');
    await session.field('due', '2026-12-03');
    assert.equal(changes[0]?.getFullYear(), 2026);
    assert.equal(changes[0]?.getMonth(), 11);
    assert.equal(changes[0]?.getDate(), 3);
    await session.action('1');
    assert.equal(submitted.due instanceof Date, true);
    assert.equal(submitted.due.getDate(), 3);
    await session.field('due', '2026-02-30');
    assert.equal(changes.at(-1), null);
    await assert.rejects(session.action('1'), /invalid date for field due/);
    assert.equal(submitted.due.getDate(), 3);
  } finally { session.stop(); }
});

test('Action.PickDate exposes native picker metadata and calls back on confirmation', async () => {
  const picked = [];
  const min = new Date(2026, 10, 2, 9, 0);
  const max = new Date(2026, 10, 2, 17, 0);
  assert.equal(Action.PickDate.Type.DateTime, Form.DatePicker.Type.DateTime);
  assert.equal(Action.PickDate.isFullDay(new Date(2026, 10, 2)), true);
  const session = new ViewSession(() => React.createElement(List, null,
    React.createElement(List.Item, { title: 'Schedule', actions: React.createElement(Action.PickDate,
      { title: 'Choose appointment', min, max, onChange: date => picked.push(date) }) })), {}, () => {});
  try {
    await session.start();
    const action = session.snapshot().items[0].actions[0];
    assert.deepEqual(action.native_date_picker, {
      type: 'date_time', min: '2026-11-02 09:00:00', max: '2026-11-02 17:00:00',
    });
    await session.action(action.id, 'pick-date', '2026-11-02 09:00:00');
    assert.equal(picked.length, 1);
    assert.equal(picked[0] instanceof Date, true);
    assert.equal(picked[0].getHours(), 9);
    assert.equal(session.snapshot().kind, 'list');
  } finally { session.stop(); }
});

test('Action.PickDate date mode preserves date-only bounds and null cancellation', async () => {
  const picked = [];
  const session = new ViewSession(() => React.createElement(List, null,
    React.createElement(List.Item, { title: 'Schedule', actions: React.createElement(Action.PickDate,
      { title: 'Choose day', type: Action.PickDate.Type.Date,
        min: new Date(2026, 10, 2, 15), max: new Date(2026, 10, 2, 16),
        onChange: date => picked.push(date) }) })), {}, () => {});
  try {
    await session.start();
    const action = session.snapshot().items[0].actions[0];
    assert.deepEqual(action.native_date_picker, {
      type: 'date', min: '2026-11-02', max: '2026-11-02',
    });
    await session.action(action.id, 'pick-date', '2026-11-02');
    assert.equal(picked[0]?.getDate(), 2);
    await session.action(action.id, 'pick-date', null);
    assert.equal(picked[1], null);
  } finally { session.stop(); }
});

test('Form date picker defaults to date-time and enforces inclusive bounds', async () => {
  const views = [];
  const changes = [];
  let submitted;
  function Screen() {
    return React.createElement(Form, { actions: React.createElement(ActionPanel, null,
      React.createElement(Action.SubmitForm, { title: 'Save', onSubmit: values => { submitted = values; } })) },
    React.createElement(Form.DatePicker, { id: 'start', title: 'Start',
      defaultValue: new Date(2026, 10, 2, 9, 15, 30),
      min: new Date(2026, 10, 2, 9, 0), max: new Date(2026, 10, 2, 17, 0),
      onChange: value => changes.push(value) }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.equal(Form.DatePicker.Type.DateTime, 'date_time');
    assert.equal(Form.DatePicker.isFullDay(new Date(2026, 10, 2)), true);
    assert.equal(Form.DatePicker.isFullDay(new Date(2026, 10, 2, 9)), false);
    assert.equal(views.at(-1).fields[0].dateType, 'date_time');
    assert.equal(views.at(-1).fields[0].value, '2026-11-02 09:15:30');
    assert.equal(views.at(-1).fields[0].placeholder, 'YYYY-MM-DD HH:mm:ss');
    await session.field('start', '2026-11-02 09:00');
    assert.equal(changes.at(-1)?.getHours(), 9);
    await session.action('1');
    assert.equal(submitted.start.getHours(), 9);
    await session.field('start', '2026-11-02 17:00:01');
    await assert.rejects(session.action('1'), /date out of range for field start/);
    await session.field('start', '2026-11-02 25:00');
    assert.equal(changes.at(-1), null);
    await assert.rejects(session.action('1'), /invalid date for field start/);
  } finally { session.stop(); }
});

test('Form password field keeps its value in the submit payload', async () => {
  let submitted;
  function Screen() {
    return React.createElement(Form, { actions: React.createElement(ActionPanel, null,
      React.createElement(Action.SubmitForm, { title: 'Sign in', onSubmit: values => { submitted = values; } })) },
    React.createElement(Form.PasswordField, { id: 'password', title: 'Password' }));
  }
  const session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    await session.field('password', 'secret-value');
    await session.action('1');
    assert.deepEqual(submitted, { password: 'secret-value' });
  } finally { session.stop(); }
});

test('Form checkbox changes and submits a boolean value', async () => {
  const views = [];
  let submitted;
  function Screen() {
    const [enabled, setEnabled] = React.useState(false);
    return React.createElement(Form, { actions: React.createElement(ActionPanel, null,
      React.createElement(Action.SubmitForm, { title: 'Save', onSubmit: values => { submitted = values; } })) },
      React.createElement(Form.Checkbox, { id: 'enabled', title: 'Enabled', value: enabled, onChange: setEnabled }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.equal(views.at(-1).fields[0].value, false);
    await session.field('enabled', true);
    assert.equal(views.at(-1).fields[0].value, true);
    await session.action('1');
    assert.deepEqual(submitted, { enabled: true });
  } finally {
    session.stop();
  }
});

test('Form dropdown exposes options and submits selected value', async () => {
  const views = [];
  let submitted;
  let changed;
  function Screen() {
    return React.createElement(Form, { actions: React.createElement(ActionPanel, null,
      React.createElement(Action.SubmitForm, { title: 'Save', onSubmit: values => { submitted = values; } })) },
      React.createElement(Form.Dropdown, { id: 'region', title: 'Region', onChange: value => { changed = value; } },
        React.createElement(Form.Dropdown.Section, null,
          React.createElement(Form.Dropdown.Item, { value: 'us', title: 'United States' }),
          React.createElement(Form.Dropdown.Item, { value: 'cn', title: 'China' }))));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.deepEqual(views.at(-1).fields[0].options, [
      { value: 'us', title: 'United States' }, { value: 'cn', title: 'China' },
    ]);
    assert.equal(views.at(-1).fields[0].value, 'us');
    await session.field('region', 'cn');
    assert.equal(changed, 'cn');
    assert.equal(views.at(-1).fields[0].value, 'cn');
    await session.action('1');
    assert.deepEqual(submitted, { region: 'cn' });
  } finally {
    session.stop();
  }
});

test('Form controls preserve Raycast dropdown metadata and textarea markdown mode', async () => {
  const session = new ViewSession(() => React.createElement(Form, null,
    React.createElement(Form.Dropdown, { id: 'region', throttle: true },
      React.createElement(Form.Dropdown.Item, {
        value: 'us', title: 'United States', icon: Icon.Circle, keywords: ['america', 'north']
      })),
    React.createElement(Form.TextArea, { id: 'note', enableMarkdown: true, defaultValue: '**hello**' }),
  ), {}, () => {});
  try {
    await session.start();
    const fields = session.snapshot().fields;
    assert.equal(fields[0].throttle, true);
    assert.deepEqual(fields[0].options[0], {
      value: 'us', title: 'United States', icon: Icon.Circle, keywords: ['america', 'north']
    });
    assert.equal(fields[1].enableMarkdown, true);
  } finally { session.stop(); }
});

test('Form dropdown honors defaultValue', async () => {
  const views = [];
  function Screen() {
    return React.createElement(Form, null,
      React.createElement(Form.Dropdown, { id: 'region', defaultValue: 'cn' },
        React.createElement(Form.Dropdown.Item, { value: 'us', title: 'United States' }),
        React.createElement(Form.Dropdown.Item, { value: 'cn', title: 'China' })));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.equal(views.at(-1).fields[0].value, 'cn');
  } finally {
    session.stop();
  }
});

test('Form TagPicker preserves array values through callbacks and submission', async () => {
  const views = [];
  let changed;
  let submitted;
  function Screen() {
    const [tags, setTags] = React.useState(['red']);
    return React.createElement(Form, { actions: React.createElement(ActionPanel, null,
      React.createElement(Action.SubmitForm, { onSubmit: values => { submitted = values; } })) },
      React.createElement(Form.TagPicker, { id: 'colors', title: 'Colors', value: tags, onChange: value => {
        changed = value;
        setTags(value);
      } },
        React.createElement(Form.TagPicker.Item, { value: 'red', title: 'Red' }),
        React.createElement(Form.TagPicker.Item, { value: 'blue', title: 'Blue' })));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.deepEqual(views.at(-1).fields[0].value, ['red']);
    assert.deepEqual(views.at(-1).fields[0].options, [
      { value: 'red', title: 'Red' }, { value: 'blue', title: 'Blue' },
    ]);
    await session.field('colors', ['red', 'blue']);
    assert.deepEqual(changed, ['red', 'blue']);
    assert.deepEqual(views.at(-1).fields[0].value, ['red', 'blue']);
    await session.action('1');
    assert.deepEqual(submitted, { colors: ['red', 'blue'] });
    await assert.rejects(session.field('colors', 'blue'), /string array/);
    await assert.rejects(session.field('colors', ['green']), /unknown Form.TagPicker option/);
  } finally { session.stop(); }
});

test('Form TagPicker honors defaultValue and unchecked items', async () => {
  const views = [];
  let submitted;
  const session = new ViewSession(() => React.createElement(Form, {
    actions: React.createElement(ActionPanel, null,
      React.createElement(Action.SubmitForm, { onSubmit: values => { submitted = values; } })),
  }, React.createElement(Form.TagPicker, { id: 'tags', defaultValue: ['second'] },
    React.createElement(Form.TagPicker.Item, { value: 'first', title: 'First' }),
    React.createElement(Form.TagPicker.Item, { value: 'second', title: 'Second' }))), {},
  message => views.push(message.view));
  try {
    await session.start();
    assert.deepEqual(views.at(-1).fields[0].value, ['second']);
    await session.field('tags', []);
    await session.action('1');
    assert.deepEqual(submitted, { tags: [] });
  } finally { session.stop(); }
});

test('Form FilePicker preserves path arrays and single-selection rules', async () => {
  const views = [];
  let changed;
  let submitted;
  function Screen() {
    const [files, setFiles] = React.useState(['/tmp/first.txt']);
    return React.createElement(Form, { actions: React.createElement(ActionPanel, null,
      React.createElement(Action.SubmitForm, { onSubmit: values => { submitted = values; } })) },
      React.createElement(Form.FilePicker, { id: 'files', title: 'Files', value: files,
        canChooseDirectories: true, allowMultipleSelection: false,
        showHiddenFiles: true,
        onChange: value => { changed = value; setFiles(value); } }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.deepEqual(views.at(-1).fields[0].value, ['/tmp/first.txt']);
    assert.equal(views.at(-1).fields[0].allowMultipleSelection, false);
    assert.equal(views.at(-1).fields[0].canChooseDirectories, true);
    assert.equal(views.at(-1).fields[0].showHiddenFiles, true);
    await session.field('files', ['/tmp/second.txt']);
    assert.deepEqual(changed, ['/tmp/second.txt']);
    await session.action('1');
    assert.deepEqual(submitted, { files: ['/tmp/second.txt'] });
    const wire = { base64: 'L3RtcC//' };
    const binary = Buffer.from([0x2f, 0x74, 0x6d, 0x70, 0x2f, 0xff]);
    await session.field('files', [wire]);
    await assert.rejects(session.field('files', [{ base64: '!!!' }]), /invalid encoded path/);
    assert.deepEqual(changed, [binary]);
    assert.deepEqual(views.at(-1).fields[0].value, [wire]);
    await session.action('1');
    assert.deepEqual(submitted, { files: [binary] });
    await assert.rejects(session.field('files', ['/tmp/a', '/tmp/b']), /only one selection/);
    await assert.rejects(session.field('files', '/tmp/a'), /string array/);
  } finally { session.stop(); }
});

test('Form description and separator preserve order without entering submit values', async () => {
  const views = [];
  let submitted;
  function Screen() {
    return React.createElement(Form, { actions: React.createElement(ActionPanel, null,
      React.createElement(Action.SubmitForm, { onSubmit: values => { submitted = values; } })) },
      React.createElement(Form.Description, { title: 'Intro', text: 'Read this first' }),
      React.createElement(Form.TextField, { id: 'name', title: 'Name', defaultValue: 'Ada' }),
      React.createElement(Form.Separator),
      React.createElement(Form.Description, { text: 'End note' }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.deepEqual(views.at(-1).fields.map(field => field.kind),
      ['description', 'text', 'separator', 'description']);
    assert.equal(views.at(-1).fields[0].text, 'Read this first');
    await session.action('1');
    assert.deepEqual(submitted, { name: 'Ada' });
  } finally { session.stop(); }
});

test('Form with only display rows submits an empty value object', async () => {
  let submitted;
  const session = new ViewSession(() => React.createElement(Form, {
    actions: React.createElement(ActionPanel, null,
      React.createElement(Action.SubmitForm, { onSubmit: values => { submitted = values; } })),
  }, React.createElement(Form.Description, { text: 'No fields' }),
  React.createElement(Form.Separator)), {}, () => {});
  try {
    await session.start();
    await session.action('1');
    assert.deepEqual(submitted, {});
  } finally { session.stop(); }
});

test('Form field metadata survives updates without entering submit values', async () => {
  let submitted;
  function Screen() {
    const [error, setError] = React.useState('Required');
    return React.createElement(Form, { actions: React.createElement(ActionPanel, null,
      React.createElement(Action.SubmitForm, { onSubmit: values => { submitted = values; } })) },
      React.createElement(Form.TextField, { id: 'first', title: 'First', info: 'Help text' }),
      React.createElement(Form.TextField, { id: 'second', title: 'Second', autoFocus: true,
        error, onChange: value => setError(value ? undefined : 'Required') }));
  }
  const session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    assert.deepEqual(session.snapshot().fields.map(field => [field.id, field.info, field.error, field.autoFocus]), [
      ['first', 'Help text', undefined, undefined],
      ['second', undefined, 'Required', true],
    ]);
    await session.field('second', 'Ada');
    assert.equal(session.snapshot().fields[1].error, undefined);
    await session.action('1');
    assert.deepEqual(submitted, { first: '', second: 'Ada' });
  } finally { session.stop(); }
});

test('Form focus callbacks receive current values in blur then focus order', async () => {
  const events = [];
  function Screen() {
    return React.createElement(Form, null,
      React.createElement(Form.TextField, { id: 'first', defaultValue: 'Ada',
        onFocus: event => events.push(event), onBlur: event => events.push(event) }),
      React.createElement(Form.TextField, { id: 'second', autoFocus: true,
        onFocus: event => events.push(event), onBlur: event => events.push(event) }));
  }
  const session = new ViewSession(Screen, {}, () => {});
  try {
    await session.start();
    assert.deepEqual(events, [{ type: 'focus', target: { id: 'second', value: '' } }]);
    await session.field('second', 'Grace');
    await session.focus('first');
    await session.focus('first');
    assert.deepEqual(events.slice(1), [
      { type: 'blur', target: { id: 'second', value: 'Grace' } },
      { type: 'focus', target: { id: 'first', value: 'Ada' } },
    ]);
  } finally { session.stop(); }
});

test('FilePicker focus and blur expose binary paths as Buffer', async () => {
  const events = [];
  const session = new ViewSession(() => React.createElement(Form, null,
    React.createElement(Form.FilePicker, { id: 'files', onFocus: event => events.push(event), onBlur: event => events.push(event) }),
    React.createElement(Form.TextField, { id: 'other' })), {}, () => {});
  try {
    await session.start();
    await session.field('files', [{ base64: 'L3RtcC//' }]);
    await session.focus('other');
    events.length = 0;
    await session.focus('files');
    await session.focus('other');
    const path = Buffer.from([0x2f, 0x74, 0x6d, 0x70, 0x2f, 0xff]);
    assert.deepEqual(events, [
      { type: 'focus', target: { id: 'files', value: [path] } },
      { type: 'blur', target: { id: 'files', value: [path] } },
    ]);
  } finally { session.stop(); }
});

test('Form refs focus fields and reset values to defaults', async () => {
  const ref = React.createRef();
  const events = [];
  function Screen() {
    return React.createElement(Form, null,
      React.createElement(Form.TextField, { id: 'first', defaultValue: 'Ada' }),
      React.createElement(Form.TextField, { id: 'second', defaultValue: 'Grace', ref,
        onFocus: event => events.push(event) }));
  }
  const session = new ViewSession(Screen, {}, message => events.push(message));
  try {
    await session.start();
    await session.field('second', 'Marie');
    ref.current.focus();
    await new Promise(resolve => setTimeout(resolve, 0));
    assert.equal(session.focusedField, '1:second');
    assert.ok(events.some(event => event.type === 'focus_request' && event.field_id === 'second'));
    assert.ok(events.some(event => event.type === 'focus' && event.target.value === 'Marie'));
    ref.current.reset();
    for (let i = 0; i < 100 && !events.some(event => event.type === 'field_reset' && event.field_id === 'second'); i++) {
      await new Promise(resolve => setTimeout(resolve, 5));
    }
    assert.equal(session.getFormValues().second, 'Grace');
    assert.ok(events.some(event => event.type === 'field_reset' && event.field_id === 'second'));
  } finally { session.stop(); }
});

test('Form reset queued by an action is safe when the session exits immediately', async () => {
  let form;
  function Screen() {
    form = useForm({ initialValues: { value: 'changed' }, onSubmit: () => {} });
    return React.createElement(Form, { actions: React.createElement(ActionPanel, null,
      React.createElement(Action, { title: 'Reset', onAction: () => form.reset() })) },
    React.createElement(Form.TextField, { title: 'Value', ...form.itemProps.value }));
  }
  const session = new ViewSession(Screen, {}, () => {});
  await session.start();
  await session.action('1');
  session.stop();
  await new Promise(resolve => setTimeout(resolve, 10));
});

test('Form reset does not apply to a navigated page with the same field id', async () => {
  let form;
  let session;
  const events = [];
  function NextPage() {
    return React.createElement(Form, null,
      React.createElement(Form.TextField, { id: 'value', title: 'Value', defaultValue: 'new page' }));
  }
  function Screen() {
    form = useForm({ initialValues: { value: 'old page' }, onSubmit: () => {} });
    return React.createElement(Form, { actions: React.createElement(ActionPanel, null,
      React.createElement(Action, { title: 'Reset and navigate', onAction: () => {
        form.reset();
        session.navigation.push(React.createElement(NextPage));
      } })) },
    React.createElement(Form.TextField, { title: 'Value', ...form.itemProps.value }));
  }
  session = new ViewSession(Screen, {}, event => events.push(event));
  try {
    await session.start();
    await session.action('1');
    await session.resetFieldQueue;
    await session.flush();
    assert.equal(session.snapshot().fields[0].value, 'new page');
    assert.equal(events.some(event => event.type === 'field_reset'), false);
  } finally { session.stop(); }
});

test('Form reset uses page identity across same-depth pop and push', async () => {
  let session;
  let middleForm;
  const events = [];
  function Replacement() {
    return React.createElement(Form, null,
      React.createElement(Form.TextField, { id: 'value', title: 'Value', defaultValue: 'replacement' }));
  }
  function Middle() {
    middleForm = useForm({ initialValues: { value: 'middle' }, onSubmit: () => {} });
    return React.createElement(Form, { actions: React.createElement(ActionPanel, null,
      React.createElement(Action, { title: 'Reset and replace', onAction: () => {
        middleForm.reset();
        session.navigation.pop();
        session.navigation.push(React.createElement(Replacement));
      } })) },
    React.createElement(Form.TextField, { title: 'Value', ...middleForm.itemProps.value }));
  }
  function Root() {
    return React.createElement(List, null, React.createElement(List.Item, { title: 'Root',
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action, { title: 'Open middle', onAction: () => session.navigation.push(React.createElement(Middle)) })) }));
  }
  session = new ViewSession(Root, {}, event => events.push(event));
  try {
    await session.start();
    await session.action('1');
    await session.action('1');
    await session.resetFieldQueue;
    await session.flush();
    assert.equal(session.snapshot().fields[0].value, 'replacement');
    assert.equal(events.some(event => event.type === 'field_reset'), false);
  } finally { session.stop(); }
});

test('extension logs stay off the JSON-lines channel', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-worker-'));
  try {
    await mkdir(join(root, 'dist'));
    await writeFile(join(root, 'package.json'), JSON.stringify({
      name: 'fixture', commands: [{ name: 'hello', mode: 'no-view' }],
    }));
    await writeFile(join(root, 'dist/hello.js'),
      'export default async () => { console.log("extension log"); };\n');
    await writeFile(join(root, 'dist/package.json'), '{"type":"module"}');
    const child = spawn(process.execPath, [new URL('./worker.mjs', import.meta.url).pathname, root]);
    let stdout = '';
    let stderr = '';
    child.stdout.setEncoding('utf8').on('data', chunk => { stdout += chunk; });
    child.stderr.setEncoding('utf8').on('data', chunk => { stderr += chunk; });
    await new Promise((resolve, reject) => {
      const deadline = setTimeout(() => { child.kill(); reject(new Error('worker did not become ready')); }, 15000);
      child.stdout.on('data', () => {
        if (stdout.includes('\n')) { clearTimeout(deadline); resolve(); }
      });
      child.on('error', err => { clearTimeout(deadline); reject(err); });
    });
    child.stdin.end(JSON.stringify({ type: 'invoke', request_id: '1', command: 'hello' }) + '\n');
    await new Promise((resolve, reject) => {
      child.on('close', resolve);
      child.on('error', reject);
    });
    const messages = stdout.trim().split('\n').map(line => JSON.parse(line));
    assert.equal(messages.length, 2);
    assert.deepEqual(messages.map(message => message.type), ['ready', 'result']);
    assert.equal(messages[1].ok, true);
    assert.match(stderr, /extension log/);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

for (const format of ['module', 'commonjs']) {
  test(`${format} command imports the API and persists LocalStorage`, async () => {
    const root = await mkdtemp(join(tmpdir(), 'xcast-sdk-'));
    const data = await mkdtemp(join(tmpdir(), 'xcast-sdk-data-'));
    try {
      await mkdir(join(root, 'dist'));
      await writeFile(join(root, 'package.json'), JSON.stringify({
        name: 'fixture', commands: [{ name: 'hello', mode: 'no-view' }],
      }));
      const source = format === 'module'
        ? `import { LocalStorage, showHUD, showToast, Toast, Icon, Color, environment } from '@raycast/api';
           export default async () => {
             if (Icon.Circle !== 'circle-16' || Color.Blue !== 'raycast-blue') throw new Error('enum import failed');
             await Promise.all([LocalStorage.setItem('one', 1), LocalStorage.setItem('two', true)]);
             await showHUD(environment.commandName);
             await showToast({ style: Toast.Style.Success, title: String(await LocalStorage.getItem('one')) });
           };`
        : `const { LocalStorage, showHUD, showToast, Toast, Icon, Color, environment } = require('@raycast/api');
           module.exports = async () => {
             if (Icon.Circle !== 'circle-16' || Color.Blue !== 'raycast-blue') throw new Error('enum import failed');
             await Promise.all([LocalStorage.setItem('one', 1), LocalStorage.setItem('two', true)]);
             await showHUD(environment.commandName);
             await showToast({ style: Toast.Style.Success, title: String(await LocalStorage.getItem('one')) });
           };`;
      await writeFile(join(root, 'dist/hello.js'), source);
      await writeFile(join(root, 'dist/package.json'), JSON.stringify({ type: format }));
      const child = spawn(process.execPath, [new URL('./worker.mjs', import.meta.url).pathname, root], {
        env: { ...process.env, XCAST_DATA_DIR: data },
      });
      let stdout = '';
      let buffered = '';
      child.stdout.setEncoding('utf8').on('data', chunk => {
        stdout += chunk;
        buffered += chunk;
        while (buffered.includes('\n')) {
          const end = buffered.indexOf('\n');
          const message = JSON.parse(buffered.slice(0, end));
          buffered = buffered.slice(end + 1);
          if (message.type === 'host_call') {
            child.stdin.write(JSON.stringify({ type: 'host_result', call_id: message.call_id, ok: true, value: null }) + '\n');
          } else if (message.type === 'result') child.stdin.end();
        }
      });
      await new Promise((resolve, reject) => {
        const deadline = setTimeout(() => { child.kill(); reject(new Error('worker did not become ready')); }, 15000);
        child.stdout.on('data', () => {
          if (stdout.includes('\n')) { clearTimeout(deadline); resolve(); }
        });
        child.on('error', err => { clearTimeout(deadline); reject(err); });
      });
      child.stdin.write(JSON.stringify({ type: 'invoke', request_id: '1', command: 'hello' }) + '\n');
      await new Promise((resolve, reject) => { child.on('close', resolve); child.on('error', reject); });
      const messages = stdout.trim().split('\n').map(line => JSON.parse(line));
      assert.deepEqual(messages.map(message => message.type), ['ready', 'host_call', 'hud', 'toast', 'result']);
      assert.equal(messages[2].title, 'hello');
      assert.equal(messages[3].title, '1');
      assert.equal(messages[4].ok, true, messages[4].error);
      const { readFile, readdir } = await import('node:fs/promises');
      const [folder] = await readdir(join(data, 'extensions'));
      const stored = JSON.parse(await readFile(join(data, 'extensions', folder, 'storage.json'), 'utf8'));
      assert.deepEqual(stored, { one: 1, two: true });
    } finally {
      await rm(root, { recursive: true, force: true });
      await rm(data, { recursive: true, force: true });
    }
  });
}

test('sandboxed command completes a host-mediated clipboard request', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-host-'));
  try {
    await mkdir(join(root, 'dist'));
    await writeFile(join(root, 'package.json'), JSON.stringify({
      name: 'fixture', commands: [{ name: 'hello', mode: 'no-view' }],
    }));
    await writeFile(join(root, 'dist/package.json'), '{"type":"module"}');
    await writeFile(join(root, 'dist/hello.js'), `
      import { Clipboard, showHUD } from '@raycast/api';
      export default async () => { await showHUD(await Clipboard.readText()); };
    `);
    const child = spawn(process.execPath, [new URL('./worker.mjs', import.meta.url).pathname, root]);
    let buffer = '';
    const messages = [];
    child.stdout.setEncoding('utf8').on('data', chunk => {
      buffer += chunk;
      while (buffer.includes('\n')) {
        const index = buffer.indexOf('\n');
        const message = JSON.parse(buffer.slice(0, index));
        buffer = buffer.slice(index + 1);
        messages.push(message);
        if (message.type === 'ready') child.stdin.write(JSON.stringify({ type: 'invoke', request_id: '1', command: 'hello' }) + '\n');
        if (message.type === 'host_call') child.stdin.write(JSON.stringify({ type: 'host_result', call_id: message.call_id, ok: true, value: message.method === 'clipboard_read' ? { text: 'from host' } : null }) + '\n');
        if (message.type === 'result') child.stdin.end();
      }
    });
    await new Promise((resolve, reject) => { child.on('close', resolve); child.on('error', reject); });
    assert.deepEqual(messages.map(message => message.type), ['ready', 'host_call', 'host_call', 'hud', 'result']);
    assert.equal(messages[1].method, 'clipboard_read');
    assert.equal(messages[2].method, 'close_main_window');
    assert.equal(messages[3].title, 'from host');
    assert.equal(messages[4].ok, true);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test('worker round trips binary clipboard paths across JSON', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-binary-path-'));
  try {
    await mkdir(join(root, 'dist'));
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'fixture', commands: [{ name: 'binary', mode: 'no-view' }] }));
    await writeFile(join(root, 'dist/package.json'), '{"type":"module"}');
    await writeFile(join(root, 'dist/binary.js'), `
      import { Clipboard } from '@raycast/api';
      export default async () => { const content = await Clipboard.read(); await Clipboard.copy({ file: content.file }); };
    `);
    const child = spawn(process.execPath, [new URL('./worker.mjs', import.meta.url).pathname, root]);
    let buffer = '';
    const calls = [];
    child.stdout.setEncoding('utf8').on('data', chunk => {
      buffer += chunk;
      while (buffer.includes('\n')) {
        const index = buffer.indexOf('\n');
        const message = JSON.parse(buffer.slice(0, index));
        buffer = buffer.slice(index + 1);
        if (message.type === 'ready') child.stdin.write(JSON.stringify({ type: 'invoke', request_id: '1', command: 'binary' }) + '\n');
        if (message.type === 'host_call') {
          calls.push(message);
          child.stdin.write(JSON.stringify({ type: 'host_result', call_id: message.call_id, ok: true,
            value: message.method === 'clipboard_read' ? { file: { base64: 'L3RtcC//' } } : null }) + '\n');
        }
        if (message.type === 'result') child.stdin.end();
      }
    });
    const exit = await new Promise((resolve, reject) => { child.on('close', resolve); child.on('error', reject); });
    assert.equal(exit, 0);
    assert.deepEqual(calls.map(call => call.method), ['clipboard_read', 'clipboard_copy']);
    assert.deepEqual(calls[1].payload.file, { base64: 'L3RtcC//' });
  } finally { await rm(root, { recursive: true, force: true }); }
});

test('getSelectedText resolves a host selection and rejects a missing selection', async () => {
  const calls = [];
  configureRuntime({ send: message => calls.push(message) });
  const selected = getSelectedText();
  assert.equal(calls[0].method, 'get_selected_text');
  handleHostResult({ call_id: calls[0].call_id, ok: true, value: 'selected words' });
  assert.equal(await selected, 'selected words');
  const missing = getSelectedText();
  handleHostResult({ call_id: calls[1].call_id, ok: false, error: 'no text was selected in the previous application' });
  await assert.rejects(missing, /no text was selected/);
});

test('React List view emits a structured initial snapshot', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-view-'));
  try {
    await mkdir(join(root, 'dist'));
    await writeFile(join(root, 'package.json'), JSON.stringify({
      name: 'fixture', commands: [{ name: 'screen', mode: 'view' }],
    }));
    await writeFile(join(root, 'dist/package.json'), '{"type":"module"}');
    await writeFile(join(root, 'dist/screen.js'), `
      import React, { useState } from 'react';
      import { List } from '@raycast/api';
      export default function Screen() {
        const [title] = useState('First');
        return React.createElement(List, null, React.createElement(List.Item, { title, subtitle: 'Subtitle' }));
      }
    `);
    const child = spawn(process.execPath, [new URL('./worker.mjs', import.meta.url).pathname, root]);
    let stdout = '';
    child.stdout.setEncoding('utf8').on('data', chunk => {
      stdout += chunk;
      if (stdout.includes('\n') && !child.stdin.destroyed) {
        child.stdin.end(JSON.stringify({ type: 'invoke', request_id: '1', command: 'screen' }) + '\n');
      }
    });
    await new Promise((resolve, reject) => { child.on('close', resolve); child.on('error', reject); });
    const messages = stdout.trim().split('\n').map(line => JSON.parse(line));
    assert.deepEqual(messages.map(message => message.type), ['ready', 'view', 'result']);
    assert.deepEqual(messages[1].view, { kind: 'list', items: [{ id: 'auto:0', title: 'First', subtitle: 'Subtitle' }] });
    assert.equal(messages[2].ok, true, messages[2].error);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test('worker keeps a view alive for actions, updates and navigation', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-live-view-'));
  try {
    await mkdir(join(root, 'dist'));
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'fixture', commands: [{ name: 'screen', mode: 'view' }] }));
    await writeFile(join(root, 'dist/package.json'), '{"type":"module"}');
    await writeFile(join(root, 'dist/screen.js'), `
      import React from 'react';
      import { List, Detail, Action, ActionPanel } from '@raycast/api';
      export default function Screen() {
        const [count, setCount] = React.useState(0);
        return React.createElement(List, null, React.createElement(List.Item, {
          title: String(count), actions: React.createElement(ActionPanel, null,
            React.createElement(Action, { title: 'Increment', onAction: () => setCount(n => n + 1) }),
            React.createElement(Action.Push, { title: 'Detail', target: React.createElement(Detail, { markdown: 'Hello' }) }))
        }));
      }
    `);
    const child = spawn(process.execPath, [new URL('./worker.mjs', import.meta.url).pathname, root]);
    const messages = [];
    let buffer = '';
    let step = 0;
    const send = message => child.stdin.write(JSON.stringify(message) + '\n');
    child.stdout.setEncoding('utf8').on('data', chunk => {
      buffer += chunk;
      while (buffer.includes('\n')) {
        const end = buffer.indexOf('\n');
        const message = JSON.parse(buffer.slice(0, end));
        buffer = buffer.slice(end + 1);
        messages.push(message);
        if (message.type === 'ready') send({ type: 'invoke', request_id: '1', command: 'screen' });
        if (message.type === 'view' && step === 0) { step++; send({ type: 'action', request_id: '2', action_id: '1' }); }
        else if (message.type === 'view' && step === 1 && message.view.items[0]?.title === '1') { step++; send({ type: 'action', request_id: '3', action_id: '2' }); }
        else if (message.type === 'view' && step === 2 && message.view.kind === 'detail') { step++; send({ type: 'pop', request_id: '4' }); }
        else if (message.type === 'view' && step === 3 && message.view.items[0]?.title === '1') { step++; child.stdin.end(); }
      }
    });
    let timeout;
    await Promise.race([
      new Promise((resolve, reject) => { child.on('close', resolve); child.on('error', reject); }),
      new Promise((_, reject) => { timeout = setTimeout(() => { child.kill(); reject(new Error('view session timed out')); }, 15000); }),
    ]).finally(() => clearTimeout(timeout));
    assert.equal(step, 4);
    assert.deepEqual(messages.filter(m => m.type === 'view').map(m => m.depth), [1, 1, 2, 1]);
    assert.deepEqual(messages.filter(m => m.type === 'result').map(m => m.ok), [true, true, true, true]);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test('worker close waits for an in-flight action and suppresses stale view updates', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-close-view-'));
  try {
    await mkdir(join(root, 'dist'));
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'fixture', commands: [{ name: 'screen', mode: 'view' }] }));
    await writeFile(join(root, 'dist/package.json'), '{"type":"module"}');
    await writeFile(join(root, 'dist/screen.js'), `
      import React from 'react';
      import { List, Action, ActionPanel } from '@raycast/api';
      export default function Screen() {
        const [count, setCount] = React.useState(0);
        return React.createElement(List, null, React.createElement(List.Item, {
          title: String(count), actions: React.createElement(ActionPanel, null,
            React.createElement(Action, { title: 'Delayed', onAction: async () => {
              await new Promise(resolve => setTimeout(resolve, 80));
              setCount(1);
            } }))
        }));
      }
    `);
    const child = spawn(process.execPath, [new URL('./worker.mjs', import.meta.url).pathname, root]);
    const messages = [];
    let buffer = '';
    child.stdout.setEncoding('utf8').on('data', chunk => {
      buffer += chunk;
      while (buffer.includes('\n')) {
        const end = buffer.indexOf('\n');
        const message = JSON.parse(buffer.slice(0, end));
        buffer = buffer.slice(end + 1);
        messages.push(message);
        if (message.type === 'ready') child.stdin.write('{"type":"invoke","request_id":"1","command":"screen"}\n');
        if (message.type === 'result' && message.request_id === '1') {
          child.stdin.write('{"type":"action","request_id":"2","action_id":"1"}\n');
          setTimeout(() => child.stdin.write('{"type":"close","request_id":"shutdown"}\n'), 20);
          setTimeout(() => child.stdin.end(), 150);
        }
      }
    });
    let timeout;
    await Promise.race([
      new Promise((resolve, reject) => { child.on('close', resolve); child.on('error', reject); }),
      new Promise((_, reject) => { timeout = setTimeout(() => { child.kill(); reject(new Error('close session timed out')); }, 15000); }),
    ]).finally(() => clearTimeout(timeout));
    assert.equal(messages.filter(message => message.type === 'view').length, 1);
    assert.equal(messages.some(message => message.request_id === '2'), false);
    assert.deepEqual(messages.filter(message => message.type === 'closed'), [{ type: 'closed', request_id: 'shutdown', ok: true }]);
  } finally { await rm(root, { recursive: true, force: true }); }
});

test('deprecated render entry point starts a view without a default export', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-legacy-render-'));
  try {
    await mkdir(join(root, 'dist'));
    await writeFile(join(root, 'package.json'), JSON.stringify({ name: 'fixture', commands: [{ name: 'screen', mode: 'view' }] }));
    await writeFile(join(root, 'dist/package.json'), '{"type":"module"}');
    await writeFile(join(root, 'dist/screen.js'), `
      import React from 'react';
      import { render, List, ListItem } from '@raycast/api';
      render(React.createElement(List, null, React.createElement(ListItem, { title: 'Legacy Render Accepted' })));
    `);
    const child = spawn(process.execPath, [new URL('./worker.mjs', import.meta.url).pathname, root]);
    const messages = [];
    let buffer = '';
    child.stdout.setEncoding('utf8').on('data', chunk => {
      buffer += chunk;
      while (buffer.includes('\n')) {
        const end = buffer.indexOf('\n');
        const message = JSON.parse(buffer.slice(0, end));
        buffer = buffer.slice(end + 1);
        messages.push(message);
        if (message.type === 'ready') child.stdin.write('{"type":"invoke","request_id":"1","command":"screen"}\n');
        if (message.type === 'result' && message.request_id === '1') {
          child.stdin.write('{"type":"invoke","request_id":"2","command":"screen"}\n');
        } else if (message.type === 'result') child.stdin.end();
      }
    });
    let timeout;
    await Promise.race([
      new Promise((resolve, reject) => { child.on('close', resolve); child.on('error', reject); }),
      new Promise((_, reject) => { timeout = setTimeout(() => { child.kill(); reject(new Error('legacy render timed out')); }, 15000); }),
    ]).finally(() => clearTimeout(timeout));
    assert.deepEqual(messages.map(message => message.type), ['ready', 'view', 'result', 'view', 'result']);
    assert.equal(messages[1].view.items[0].title, 'Legacy Render Accepted');
    assert.equal(messages[2].ok, true, messages[2].error);
    assert.equal(messages[3].view.items[0].title, 'Legacy Render Accepted');
    assert.equal(messages[4].ok, true, messages[4].error);
  } finally { await rm(root, { recursive: true, force: true }); }
});


test('Clipboard privacy options and Action.CopyToClipboard keep sensitive data marked', async () => {
  const calls = [];
  configureRuntime({ send: message => {
    calls.push(message);
    queueMicrotask(() => handleHostResult({ call_id: message.call_id, ok: true, value: null }));
  } });
  await Clipboard.copy('secret', { concealed: true });
  await Clipboard.copy({ html: '<b>temporary</b>' }, { transient: true });
  assert.deepEqual(calls.map(call => call.payload), [
    { text: 'secret', concealed: true }, { html: '<b>temporary</b>', transient: true },
  ]);
  const session = new ViewSession(() => React.createElement(List, null, React.createElement(List.Item, { title: 'Private',
    actions: React.createElement(Action.CopyToClipboard, { content: 'action-secret', concealed: true, transient: true }) })), {}, () => {});
  try {
    await session.start();
    await session.action('1');
    assert.deepEqual(calls.at(-1).payload, { text: 'action-secret', concealed: true, transient: true });
  } finally { session.stop(); }
});

test('ViewSession.flush serializes overlapping flushes without dropping updates or publishing after stop', async () => {
  const data = await mkdtemp(join(tmpdir(), 'xcast-flush-test-'));
  const previous = process.env.XCAST_DATA_DIR;
  process.env.XCAST_DATA_DIR = data;
  configureRuntime({ root: join(data, 'extension'), command: { name: 'flush-test' } });
  let setValue, value;
  const views = [];
  function Screen() {
    [value, setValue] = React.useState(1);
    return React.createElement(Detail, { markdown: String(value) });
  }
  const session = new ViewSession(Screen, {}, message => {
    if (message.type === 'view') views.push(message.view);
  });
  try {
    await session.start();
    const inFlight = session.flush();
    setValue(2);
    await session.flush();
    assert.equal(value, 2);
    assert.equal(views.at(-1)?.markdown, '2');
    await inFlight;

    const second = session.flush();
    setValue(3);
    const third = session.flush();
    setValue(4);
    const fourth = session.flush();
    await Promise.all([second, third, fourth]);
    assert.equal(value, 4);
    assert.equal(views.at(-1)?.markdown, '4');

    const countBeforeStop = views.length;
    const pending = session.flush();
    setValue(5);
    session.stop();
    await pending;
    assert.equal(views.length, countBeforeStop);
  } finally {
    session.stop();
    if (previous === undefined) delete process.env.XCAST_DATA_DIR;
    else process.env.XCAST_DATA_DIR = previous;
    await rm(data, { recursive: true, force: true });
  }
});

test('getPreferenceValues unwraps platform defaults and merges tool preferences', () => {
  const previous = process.env.XCAST_EXTENSION_PREFERENCES;
  try {
    delete process.env.XCAST_EXTENSION_PREFERENCES;
    configureRuntime({
      root: '/tmp/xcast-fixture',
      entryPointType: 'tool',
      manifest: {
        name: 'sample',
        preferences: [
          { name: 'editor', default: { macOS: 'Zed', Windows: 'VSCode' } },
          { name: 'enabled', default: { macOS: false, Windows: true } },
          { name: 'winOnly', default: { Windows: 'C:\\bin' } },
        ],
        tools: [{
          name: 'search.v2',
          preferences: [{ name: 'limit', default: { macOS: '25', Windows: '10' } }],
        }],
      },
      command: { name: 'search.v2', mode: 'no-view' },
    });
    const expectedEditor = process.platform === 'win32' ? 'VSCode' : 'Zed';
    const expectedEnabled = process.platform === 'win32';
    const expectedLimit = process.platform === 'win32' ? '10' : '25';
    assert.deepEqual(getPreferenceValues(), {
      editor: expectedEditor,
      enabled: expectedEnabled,
      ...(process.platform === 'win32' ? { winOnly: 'C:\\bin' } : {}),
      limit: expectedLimit,
    });
  } finally {
    if (previous === undefined) delete process.env.XCAST_EXTENSION_PREFERENCES;
    else process.env.XCAST_EXTENSION_PREFERENCES = previous;
  }
});

test('environment.ownerOrAuthorName prefers manifest.owner over manifest.author', () => {
  configureRuntime({ root: '/tmp/xcast-fixture', manifest: { name: 'sample', owner: 'acme-org', author: 'Ada' },
    command: { name: 'search', mode: 'view' } });
  assert.equal(environment.ownerOrAuthorName, 'acme-org');
  configureRuntime({ root: '/tmp/xcast-fixture', manifest: { name: 'sample', owner: '', author: 'Ada' },
    command: { name: 'search', mode: 'view' } });
  assert.equal(environment.ownerOrAuthorName, 'Ada');
  configureRuntime({ root: '/tmp/xcast-fixture', manifest: { name: 'sample' },
    command: { name: 'search', mode: 'view' } });
  assert.equal(environment.ownerOrAuthorName, '');
});

test('Keyboard.Shortcut.Common exposes Raycast 2.0 dual-platform bindings and accepts windows modifier', async () => {
  assert.deepEqual(Keyboard.Shortcut.Common.Copy, {
    macOS: { modifiers: ['cmd', 'shift'], key: 'c' },
    Windows: { modifiers: ['ctrl', 'shift'], key: 'c' },
  });
  assert.deepEqual(Keyboard.Shortcut.Common.CopyName, {
    macOS: { modifiers: ['cmd', 'opt'], key: 'c' },
    Windows: { modifiers: ['ctrl', 'alt'], key: 'c' },
  });
  assert.deepEqual(Keyboard.Shortcut.Common.CopyPath, {
    macOS: { modifiers: ['cmd', 'ctrl'], key: 'c' },
    Windows: { modifiers: ['alt', 'shift'], key: 'c' },
  });
  assert.deepEqual(Keyboard.Shortcut.Common.Duplicate, {
    macOS: { modifiers: ['cmd'], key: 'd' },
    Windows: { modifiers: ['ctrl', 'shift'], key: 's' },
  });
  assert.deepEqual(Keyboard.Shortcut.Common.Pin, {
    macOS: { modifiers: ['cmd'], key: '.' },
    Windows: { modifiers: ['ctrl'], key: '.' },
  });
  assert.deepEqual(Keyboard.Shortcut.Common.Remove, {
    macOS: { modifiers: ['ctrl'], key: 'x' },
    Windows: { modifiers: ['ctrl'], key: 'd' },
  });
  assert.deepEqual(Keyboard.Shortcut.Common.RemoveAll, {
    macOS: { modifiers: ['ctrl', 'shift'], key: 'x' },
    Windows: { modifiers: ['ctrl', 'alt'], key: 'd' },
  });
  assert.equal(Object.keys(Keyboard.Shortcut.Common).length, 17);
  assert.equal(Object.isFrozen(Keyboard.Shortcut.Common.Copy), true);
  assert.equal(Object.isFrozen(Keyboard.Shortcut.Common.Copy.macOS.modifiers), true);

  const views = [];
  function Screen() {
    return React.createElement(List, null,
      React.createElement(List.Item, { title: 'Shortcuts', actions: React.createElement(ActionPanel, null,
        React.createElement(Action, { title: 'Copy', shortcut: Keyboard.Shortcut.Common.Copy, onAction: () => {} }),
        React.createElement(Action, { title: 'Pin', shortcut: Keyboard.Shortcut.Common.Pin, onAction: () => {} }),
        React.createElement(Action, { title: 'Win', shortcut: { modifiers: ['windows', 'shift'], key: 'k' }, onAction: () => {} }),
        React.createElement(Action, { title: 'Bad', shortcut: { modifiers: ['super'], key: 'k' }, onAction: () => {} })) }));
  }
  const session = new ViewSession(Screen, {}, message => views.push(message.view));
  try {
    await session.start();
    assert.deepEqual(views.at(-1).items[0].actions.map(action => action.shortcut), [
      { modifiers: ['cmd', 'shift'], key: 'c' },
      { modifiers: ['cmd'], key: '.' },
      { modifiers: ['windows', 'shift'], key: 'k' },
      undefined,
    ]);
  } finally { session.stop(); }

  const menuViews = [];
  function MenuScreen() {
    return React.createElement(MenuBarExtra, { title: 'M' },
      React.createElement(MenuBarExtra.Item, { title: 'WinItem', shortcut: { modifiers: ['windows'], key: 'm' }, onAction: () => {} }));
  }
  const menuSession = new ViewSession(MenuScreen, {}, message => menuViews.push(message.view));
  try {
    await menuSession.start();
    assert.deepEqual(menuViews.at(-1).items[0].shortcut, { modifiers: ['windows'], key: 'm' });
  } finally { menuSession.stop(); }
});

test('worker passes preferences and tool defaults to tools and resourceProvider', async () => {
  const root = await mkdtemp(join(tmpdir(), 'xcast-tool-prefs-'));
  try {
    await mkdir(join(root, 'dist'));
    await writeFile(join(root, 'package.json'), JSON.stringify({
      name: 'tool-prefs-fixture',
      owner: 'acme',
      author: 'ada',
      preferences: [
        { name: 'apiKey', type: 'password', title: 'API Key' },
        { name: 'region', type: 'textfield', title: 'Region', default: { macOS: 'us-mac', Windows: 'us-win' } },
      ],
      resourceProvider: 'read.item',
      tools: [
        {
          name: 'search.v2',
          title: 'Search',
          functionalities: ['AI mention search'],
          preferences: [{ name: 'limit', type: 'textfield', title: 'Limit', default: { macOS: '20', Windows: '10' } }],
        },
        {
          name: 'summarize',
          title: 'Summarize',
          functionalities: ['AI tool'],
          preferences: [{ name: 'tone', type: 'textfield', title: 'Tone', default: 'concise' }],
        },
      ],
    }));
    await writeFile(join(root, 'dist/package.json'), '{"type":"module"}');
    await writeFile(join(root, 'dist/search.v2.js'), `
      import { environment, getPreferenceValues } from '@raycast/api';
      export default async function ({ query }) {
        const prefs = getPreferenceValues();
        return {
          items: [{
            title: \`\${query}:\${prefs.apiKey}:\${prefs.region}:\${prefs.limit}:\${environment.entryPointType}:\${environment.ownerOrAuthorName}\`,
            uri: 'items://1',
          }],
        };
      }
    `);
    await writeFile(join(root, 'dist/summarize.js'), `
      import { getPreferenceValues } from '@raycast/api';
      export default async function ({ text }) {
        const prefs = getPreferenceValues();
        return \`\${text}|\${prefs.apiKey}|\${prefs.region}|\${prefs.tone}\`;
      }
    `);
    await writeFile(join(root, 'dist/read.item.js'), `
      import { environment, getPreferenceValues } from '@raycast/api';
      export default async function ({ uri }) {
        const prefs = getPreferenceValues();
        return JSON.stringify({
          uri,
          apiKey: prefs.apiKey,
          region: prefs.region,
          limit: prefs.limit ?? null,
          entryPointType: environment.entryPointType,
        });
      }
    `);

    const child = spawn(process.execPath, [new URL('./worker.mjs', import.meta.url).pathname, root]);
    const messages = [];
    let buffer = '';
    child.stdout.setEncoding('utf8').on('data', chunk => {
      buffer += chunk;
      while (buffer.includes('\n')) {
        const end = buffer.indexOf('\n');
        const message = JSON.parse(buffer.slice(0, end));
        buffer = buffer.slice(end + 1);
        messages.push(message);
        if (message.type === 'ready') {
          child.stdin.write(JSON.stringify({
            type: 'invoke_tool', request_id: '1', tool: 'search.v2',
            input: { query: 'bugs' },
            preferences: { apiKey: 'secret-token' },
          }) + '\n');
        } else if (message.type === 'result' && message.request_id === '1') {
          child.stdin.write(JSON.stringify({
            type: 'invoke_tool', request_id: '2', tool: 'summarize',
            input: { text: 'hello' },
            preferences: { apiKey: 'secret-token', region: 'eu-west' },
          }) + '\n');
        } else if (message.type === 'result' && message.request_id === '2') {
          child.stdin.write(JSON.stringify({
            type: 'resource', request_id: '3', uri: 'items://1',
            preferences: { apiKey: 'secret-token' },
          }) + '\n');
        } else if (message.type === 'result' && message.request_id === '3') {
          child.stdin.end();
        }
      }
    });
    let timeout;
    await Promise.race([
      new Promise((resolve, reject) => { child.on('close', resolve); child.on('error', reject); }),
      new Promise((_, reject) => { timeout = setTimeout(() => { child.kill(); reject(new Error('tool prefs worker timed out')); }, 15000); }),
    ]).finally(() => clearTimeout(timeout));

    const results = messages.filter(message => message.type === 'result');
    assert.equal(results.length, 3);
    const expectedRegion = process.platform === 'win32' ? 'us-win' : 'us-mac';
    const expectedLimit = process.platform === 'win32' ? '10' : '20';
    assert.equal(results[0].ok, true, results[0].error);
    assert.deepEqual(results[0].value, [{
      title: `bugs:secret-token:${expectedRegion}:${expectedLimit}:tool:acme`,
      uri: 'items://1',
    }]);
    assert.equal(results[1].ok, true, results[1].error);
    assert.equal(results[1].value, 'hello|secret-token|eu-west|concise');
    assert.equal(results[2].ok, true, results[2].error);
    assert.deepEqual(JSON.parse(results[2].value), {
      uri: 'items://1',
      apiKey: 'secret-token',
      region: expectedRegion,
      limit: null,
      entryPointType: 'tool',
    });
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});
