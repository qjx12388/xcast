
import React from 'react';
import {Action, ActionPanel, Grid, List, LocalStorage} from '@raycast/api';

const items = ['alpha', 'beta', 'gamma', 'delta', 'epsilon', 'zeta', 'eta', 'theta'];
export default function Command() {
  const [kind, setKind] = React.useState('list');
  const [searchText, setSearchText] = React.useState('alpha');
  const [selectedItemId, setSelectedItemId] = React.useState('alpha');
  const [lastEvent, setLastEvent] = React.useState('initial');
  const [gridActions, setGridActions] = React.useState(0);
  React.useEffect(() => { void LocalStorage.setItem('state', JSON.stringify({kind, searchText, selectedItemId, lastEvent, gridActions})); },
    [kind, searchText, selectedItemId, lastEvent, gridActions]);
  const actions = React.createElement(ActionPanel, null,
    React.createElement(Action, {title: 'Change Controlled Props', shortcut: {modifiers: ['cmd'], key: 'c'},
      onAction: () => { setSearchText('beta'); setSelectedItemId('beta'); setLastEvent('controlled-props'); }}),
    React.createElement(Action, {title: 'Open Grid', shortcut: {modifiers: ['cmd'], key: 'g'},
      onAction: () => { setKind('grid'); setGridActions(value => value + 1); setLastEvent('grid'); }}));
  const onSearchTextChange = value => { setSearchText(value); setLastEvent('search-callback'); };
  const onSelectionChange = value => { setSelectedItemId(value || null); setLastEvent('selection-callback'); };
  if (kind === 'grid') return React.createElement(Grid, {
    itemSize: 'small', searchText, selectedItemId, filtering: false,
    onSearchTextChange, onSelectionChange, actions,
  }, items.map(id => React.createElement(Grid.Item, {key: id, id, title: id.slice(0, 1).toUpperCase(), content: id})));
  return React.createElement(List, {
    searchText, selectedItemId, filtering: false, onSearchTextChange, onSelectionChange,
  }, items.slice(0, 3).map(id => React.createElement(List.Item, {key: id, id, title: id, actions})));
}
