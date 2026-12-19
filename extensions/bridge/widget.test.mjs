import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { mkdtemp, mkdir, rm, writeFile } from 'node:fs/promises';
import { createInterface } from 'node:readline';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import React from './node_modules/react/index.js';
import {
  Action,
  ActionPanel,
  Color,
  Icon,
  LaunchType,
  OAuth,
  Toast,
  ViewSession,
  Widget,
  confirmAlert,
  configureRuntime,
  environment,
  getPreferenceValues,
  handleHostResult,
  handleToastAction,
  openCommandPreferences,
  openExtensionPreferences,
  showHUD,
  showToast,
} from './sdk.mjs';
import { readManifest } from './manifest.mjs';

const bridgeRoot = resolve(import.meta.dirname);

function makeHostSend(events = []) {
  return message => {
    events.push(message);
    if (message.type === 'host_call') {
      queueMicrotask(() => handleHostResult({
        type: 'host_result',
        call_id: message.call_id,
        ok: true,
        value: message.method === 'confirm_alert' ? true : {},
      }));
    }
  };
}

test('showHUD validates actions, emits id/titles, and fires each HUD action once', async () => {
  const events = [];
  configureRuntime({
    root: process.cwd(),
    manifest: { name: 'hud-test' },
    command: { name: 'run', mode: 'no-view' },
    send: makeHostSend(events),
  });

  await assert.rejects(() => showHUD('Bad', { primaryAction: { title: '', onAction() {} } }), TypeError);
  await assert.rejects(() => showHUD('Bad', { secondaryAction: { title: 'Undo' } }), TypeError);

  let primaryCalls = 0;
  let secondaryCalls = 0;
  await showHUD('Saved item', {
    primaryAction: { title: 'Undo', onAction: (...args) => { assert.equal(args.length, 0); primaryCalls += 1; } },
    secondaryAction: { title: 'Open', onAction: () => { secondaryCalls += 1; } },
  });

  const hud = events.find(event => event.type === 'hud');
  assert.ok(hud);
  assert.equal(typeof hud.id, 'string');
  assert.equal(hud.title, 'Saved item');
  assert.deepEqual(hud.primaryAction, { title: 'Undo' });
  assert.deepEqual(hud.secondaryAction, { title: 'Open' });

  await handleToastAction(hud.id, 'primary');
  assert.equal(primaryCalls, 1);
  assert.equal(secondaryCalls, 0);
  await assert.rejects(() => handleToastAction(hud.id, 'primary'), /no longer visible/);
  await assert.rejects(() => handleToastAction(hud.id, 'secondary'), /no longer visible/);
});

test('Widget templates serialize all 7 shapes, enforce caps, and strip unsupported actions', async () => {
  const events = [];
  configureRuntime({
    root: process.cwd(),
    manifest: { name: 'widget-test', widgets: [{ name: 'dash', title: 'Dash', preferences: [{ name: 'unit', type: 'textfield', default: 'C' }] }] },
    command: { name: 'dash', mode: 'widget' },
    entryPointType: 'widget',
    launchType: LaunchType.Background,
    isDevelopment: false,
    send: makeHostSend(events),
  });
  assert.equal(environment.entryPointType, 'widget');
  assert.equal(environment.launchType, LaunchType.Background);
  assert.equal(getPreferenceValues().unit, 'C');

  // Background refresh blocks interactive APIs
  await assert.rejects(() => showToast({ style: Toast.Style.Success, title: 'Hi' }), /explicit widget action/);
  await assert.rejects(() => showHUD('Hi'), /explicit widget action/);
  await assert.rejects(() => confirmAlert({ title: 'Sure?' }), /explicit widget action/);
  await assert.rejects(() => openCommandPreferences(), /explicit widget action/);
  await assert.rejects(() => openExtensionPreferences(), /explicit widget action/);
  const pkce = new OAuth.PKCEClient({ providerName: 'Test', redirectMethod: OAuth.RedirectMethod.App });
  await assert.rejects(() => pkce.authorize({ url: 'https://example.com' }), /explicit widget action/);
  const hostClient = new OAuth.HostClient({ providerId: 'test' });
  await assert.rejects(() => hostClient.connect(), /explicit widget action/);

  // Charts: numeric array truncation (>120) + ignored start/end + invalid min/max + out-of-range referenceLine
  const nums = Array.from({ length: 130 }, (_, i) => i);
  nums[125] = null;
  nums[126] = NaN;
  const timed = Array.from({ length: 200 }, (_, i) => ({ time: i * 1000, value: i === 50 ? null : Math.sin(i / 5) * 10 }));
  let actionAllowed = false;
  const chartsSession = new ViewSession(() => React.createElement(
    Widget.Charts,
    {
      isLoading: false,
      actions: React.createElement(
        ActionPanel,
        null,
        React.createElement(Action, { title: 'Notify', onAction: async () => { await showToast({ style: Toast.Style.Success, title: 'OK' }); actionAllowed = true; } }),
        React.createElement(Action.Push, { title: 'Push', target: React.createElement('div') }),
        React.createElement(Action.SubmitForm, { title: 'Submit', onSubmit() {} }),
      ),
    },
    React.createElement(Widget.Charts.Item, {
      id: 'num',
      title: 'Numeric',
      points: nums,
      start: 0,
      end: 100,
      min: 10,
      max: 5,
      referenceLine: 50,
      color: Color.Blue,
      accessories: [{ text: 'now', icon: Icon.Globe }],
      actions: React.createElement(Action, { title: 'Item', onAction() {} }),
    }),
    React.createElement(Widget.Charts.Item, {
      title: 'Timed',
      points: timed,
      min: -20,
      max: 20,
      referenceLine: 100,
      actions: React.createElement(Action, { title: 'IgnoredWithoutId', onAction() {} }),
    }),
    React.createElement(Widget.EmptyState, { title: 'No data', subtitle: 'Retry' }),
  ), { launchType: LaunchType.Background }, makeHostSend(events));
  await chartsSession.start();
  try {
    const snap = chartsSession.snapshot();
    assert.equal(snap.kind, 'widget');
    assert.equal(snap.template, 'charts');
    assert.equal(snap.isLoading, false);
    assert.deepEqual(snap.actions.map(a => a.title), ['Notify']);
    assert.deepEqual(snap.emptyState, { title: 'No data', subtitle: 'Retry' });
    assert.equal(snap.items[0].points.length, 120);
    assert.equal(snap.items[0].points.includes(null), true);
    assert.equal(snap.items[0].start, undefined);
    assert.equal(snap.items[0].min, undefined);
    assert.equal(snap.items[0].max, undefined);
    assert.equal(snap.items[0].referenceLine, 50);
    assert.equal(snap.items[0].actions.length, 1);
    assert.ok(snap.items[1].points.length <= 120);
    assert.equal(snap.items[1].points[0].time, 0);
    assert.equal(snap.items[1].points.at(-1).time, 199000);
    assert.equal(snap.items[1].points.some(pt => pt.value === null), true);
    assert.equal(snap.items[1].referenceLine, undefined);
    assert.equal(snap.items[1].actions, undefined);
    // Explicit widget action unlocks interactive APIs
    await chartsSession.action(snap.actions[0].id);
    assert.equal(actionAllowed, true);
    // Guard resets after action finishes
    await assert.rejects(() => showToast({ style: Toast.Style.Success, title: 'Again' }), /explicit widget action/);
  } finally {
    chartsSession.stop();
  }

  // 12-item cap on List / Gauges / Stats
  const listSession = new ViewSession(() => React.createElement(
    Widget.List,
    { isLoading: false, layout: Widget.List.Layout.Rows },
    ...Array.from({ length: 15 }, (_, i) => React.createElement(Widget.List.Item, {
      key: i, id: `i-${i}`, title: `Item ${i}`, subtitle: { value: 'sub', color: Color.Green },
      icon: { value: Icon.Check, tooltip: 'Done' },
    })),
  ), {}, makeHostSend(events));
  await listSession.start();
  try {
    const snap = listSession.snapshot();
    assert.equal(snap.layout, 'rows');
    assert.equal(snap.items.length, 12);
    assert.equal(snap.items[0].icon_tooltip, 'Done');
  } finally {
    listSession.stop();
  }

  const gaugeSession = new ViewSession(() => React.createElement(
    Widget.Gauges,
    { isLoading: false, variant: Widget.Gauges.Variant.Dial },
    React.createElement(Widget.Gauges.Item, { title: 'CPU', fraction: 1.5, value: '100%', isStale: true, tooltip: '5m ago' }),
  ), {}, makeHostSend(events));
  await gaugeSession.start();
  try {
    const snap = gaugeSession.snapshot();
    assert.equal(snap.variant, 'dial');
    assert.equal(snap.items[0].fraction, 1);
    assert.equal(snap.items[0].isStale, true);
  } finally {
    gaugeSession.stop();
  }

  const statsSession = new ViewSession(() => React.createElement(
    Widget.Stats,
    { isLoading: false },
    React.createElement(Widget.Stats.Item, { title: 'Users', value: '42', fraction: -0.2 }),
  ), {}, makeHostSend(events));
  await statsSession.start();
  try {
    assert.equal(statsSession.snapshot().items[0].fraction, 0);
  } finally {
    statsSession.stop();
  }

  const statusSession = new ViewSession(() => React.createElement(
    Widget.Status,
    { isLoading: false, title: 'Healthy', subtitle: 'All systems nominal' },
  ), {}, makeHostSend(events));
  await statusSession.start();
  try {
    const snap = statusSession.snapshot();
    assert.equal(snap.template, 'status');
    assert.equal(snap.title, 'Healthy');
    assert.equal(snap.subtitle, 'All systems nominal');
  } finally {
    statusSession.stop();
  }

  const now = Date.now();
  const timerSession = new ViewSession(() => React.createElement(
    Widget.Timer,
    { isLoading: false, title: 'Focus', endsAt: new Date(now + 60_000), duration: 60_000, color: Color.Orange },
  ), {}, makeHostSend(events));
  await timerSession.start();
  try {
    const snap = timerSession.snapshot();
    assert.equal(snap.template, 'timer');
    assert.equal(snap.endsAt, now + 60_000);
    assert.equal(snap.duration, 60_000);
  } finally {
    timerSession.stop();
  }

  let toggled = 0;
  const mediaSession = new ViewSession(() => React.createElement(
    Widget.Media,
    {
      isLoading: false,
      media: { title: 'Track', artist: 'Artist', position: 12, duration: 120, observedAt: now, isPlaying: true },
      onTogglePlayback: () => { toggled += 1; },
      onNext: () => {},
      onPrevious: () => {},
    },
  ), {}, makeHostSend(events));
  await mediaSession.start();
  try {
    const snap = mediaSession.snapshot();
    assert.equal(snap.template, 'media');
    assert.equal(snap.media.title, 'Track');
    assert.ok(snap.mediaActions.togglePlayback);
    assert.deepEqual(snap.actions.map(a => a.title), ['Play/Pause', 'Skip Forward', 'Skip Back']);
    await mediaSession.action(snap.mediaActions.togglePlayback);
    assert.equal(toggled, 1);
  } finally {
    mediaSession.stop();
  }
});

test('worker supports invoke_widget with manifest widget preferences and background launchType', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'xcast-widget-worker-'));
  await mkdir(join(dir, 'dist'));
  await writeFile(join(dir, 'package.json'), JSON.stringify({
    name: 'widget-ext',
    widgets: [{
      name: 'summary',
      title: 'Summary',
      interval: '10m',
      preferences: [{ name: 'label', type: 'textfield', default: 'Default Label' }],
    }],
  }));
  await writeFile(join(dir, 'dist', 'summary.js'), `
    import React from 'react';
    import { Widget, environment, getPreferenceValues } from '@raycast/api';
    export default function Summary() {
      const prefs = getPreferenceValues();
      return React.createElement(Widget.Status, {
        isLoading: false,
        title: prefs.label,
        subtitle: environment.entryPointType + ':' + environment.launchType,
      });
    }
  `);

  const child = spawn(process.execPath, [join(bridgeRoot, 'worker.mjs'), dir], {
    stdio: ['pipe', 'pipe', 'pipe'],
  });
  const lines = createInterface({ input: child.stdout });
  const received = [];
  const waiters = [];
  lines.on('line', line => {
    const msg = JSON.parse(line);
    received.push(msg);
    while (waiters.length) waiters.shift()();
  });
  const waitFor = async pred => {
    while (!received.some(pred)) {
      await new Promise(resolveWait => waiters.push(resolveWait));
    }
    return received.find(pred);
  };
  try {
    const manifest = await readManifest(dir);
    assert.equal(manifest.widgets[0].preferences[0].name, 'label');
    await waitFor(msg => msg.type === 'ready');
    child.stdin.write(`${JSON.stringify({ type: 'invoke_widget', request_id: '1', widget: 'summary' })}\n`);
    const viewMsg = await waitFor(msg => msg.type === 'view');
    const resultMsg = await waitFor(msg => msg.type === 'result' && msg.request_id === '1');
    assert.equal(resultMsg.ok, true);
    assert.equal(viewMsg.view.kind, 'widget');
    assert.equal(viewMsg.view.template, 'status');
    assert.equal(viewMsg.view.title, 'Default Label');
    assert.equal(viewMsg.view.subtitle, 'widget:background');
  } finally {
    child.stdin.end();
    await new Promise(resolveClose => child.once('close', resolveClose));
    await rm(dir, { recursive: true, force: true });
  }
});
