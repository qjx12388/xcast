
import React from 'react';
import {Action, ActionPanel, Color, Grid, Icon, List, LocalStorage} from '@raycast/api';

const stateKey = 'state';
export default function Command() {
  const [mode, setMode] = React.useState('list');
  React.useEffect(() => { void LocalStorage.setItem(stateKey, JSON.stringify({mode})); }, [mode]);
  const actions = React.createElement(ActionPanel, null,
    React.createElement(Action, {title: 'Open Grid', shortcut: {modifiers: ['cmd'], key: 'g'},
      onAction: () => setMode('grid')}),
    React.createElement(Action, {title: 'Open List', shortcut: {modifiers: ['cmd'], key: 'l'},
      onAction: () => setMode('list')}));
  if (mode === 'grid') return React.createElement(Grid, {itemSize: 'medium', actions},
    React.createElement(Grid.Item, {
      id: 'grid-tooltip', title: 'Grid Tooltip Item', actions,
      content: {value: Icon.Circle, tooltip: 'GRID CONTENT TOOLTIP'},
      accessory: {icon: {value: Icon.Star, tintColor: Color.Orange, tooltip: 'GRID ACCESSORY TOOLTIP'}},
    }));
  return React.createElement(List, {actions}, React.createElement(List.Item, {
    id: 'list-tooltip', title: 'List Tooltip Item',
    icon: {value: Icon.Circle, tintColor: Color.Blue, tooltip: 'LIST ICON TOOLTIP'},
    accessoryIcon: {value: Icon.Star, tintColor: Color.Orange, tooltip: 'LIST LEGACY ACCESSORY TOOLTIP'},
    accessories: [{text: 'Hover icon'}],
  }));
}
