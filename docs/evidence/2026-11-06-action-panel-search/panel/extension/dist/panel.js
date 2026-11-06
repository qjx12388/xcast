
import React from 'react';
import {Action, ActionPanel, Icon, List, LocalStorage, useActionPanel} from '@raycast/api';

const many = Array.from({length: 48}, (_, i) => i + 1);
async function bump(key) {
  const value = Number(await LocalStorage.getItem(key) ?? 0) + 1;
  await LocalStorage.setItem(key, String(value));
  return value;
}

export default function Command() {
  const [counts, setCounts] = React.useState({keyboardFirst: 0, keyboardSecond: 0,
    mouse: 0, submenuOpened: 0, nested: 0, override: 0, scroll: 0});
  const [overridden, setOverridden] = React.useState(false);
  const panel = useActionPanel();
  const run = key => async () => {
    const value = await bump(key);
    setCounts(previous => ({...previous, [key]: value}));
  };
  const override = async () => {
    await bump('overrideOpened');
    setOverridden(true);
  };
  React.useEffect(() => {
    const serialized = JSON.stringify({...counts, overridden});
    void LocalStorage.setItem('state', serialized);
    if (overridden) {
      panel.update(React.createElement(ActionPanel, {title: 'Override Actions'},
        React.createElement(Action, {title: 'Override Only Action', onAction: run('override')})));
    }
  }, [counts, overridden]);
    const actionPanel = React.createElement(ActionPanel, {title: 'Acceptance Panel Overlay'},
    React.createElement(Action, {title: 'Keyboard First', icon: Icon.Star, onAction: run('keyboardFirst')}),
    React.createElement(Action, {title: 'Keyboard Second', shortcut: {modifiers: ['cmd', 'shift'], key: 'return'}, onAction: run('keyboardSecond')}),
    React.createElement(Action, {title: 'Mouse Action', shortcut: {modifiers: [], key: 'h'}, style: Action.Style.Destructive, onAction: run('mouse')}),
    React.createElement(ActionPanel.Submenu, {title: 'Open Submenu',
      onOpen: () => setCounts(previous => ({...previous, submenuOpened: previous.submenuOpened + 1}))},
      React.createElement(Action, {title: 'Nested Action', onAction: run('nested')})),
    React.createElement(Action, {title: 'Override Actions', onAction: override}),
    React.createElement(ActionPanel.Section, {title: 'Overflow Actions'},
      many.map(number => React.createElement(Action, {key: number,
        shortcut: number >= 45 ? {modifiers: ['cmd'], key: ['a', 'c', 'x', 'v'][number - 45]} : undefined,
        title: `Scrollable Action ${String(number).padStart(2, '0')}` + (number === 48 ? ' with a deliberately long title that must stay on one line and preserve the popup width' : ''),
        onAction: run('scroll')}))));
  return React.createElement(List, {searchBarPlaceholder: 'Search extension content', filtering: false,
    onSearchTextChange: text => { void LocalStorage.setItem('mainQuery', text); }},
    React.createElement(List.Item, {title: 'ACTION PANEL READY', subtitle: overridden ? 'OVERRIDE READY' : 'NATIVE READY',
      actions: actionPanel}),
    React.createElement(List.Item, {title: `STATE keyboard=${counts.keyboardFirst + counts.keyboardSecond} mouse=${counts.mouse} submenu=${counts.nested} override=${counts.override}`}),
  );
}
