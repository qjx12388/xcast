
import React from 'react';
import {Action, ActionPanel, Grid, Icon, LocalStorage} from '@raycast/api';

const cards = Array.from({length: 8}, (_, index) => {
  const number = String(index + 1).padStart(2, '0');
  return React.createElement(Grid.Item, {
    key: `card-${number}`,
    id: `card-${number}`,
    content: Icon.Circle,
    title: `SMALL-${number} LONG TITLE FOR ELLIPSIS`,
    subtitle: `SUB-${number} LONG SUBTITLE FOR ELLIPSIS`,
    accessory: {icon: Icon.Star},
  });
});

export default function Command() {
  const [sections, setSections] = React.useState(false);
  const [selected, setSelected] = React.useState('card-01');
  React.useEffect(() => { void LocalStorage.setItem('state', JSON.stringify({sections, selected})); }, [sections, selected]);
  const actions = React.createElement(ActionPanel, null, React.createElement(Action, {
    title: 'Show Sections', shortcut: {modifiers: ['cmd'], key: 'g'},
    onAction: () => { setSelected('wide-0'); setSections(true); },
  }));
  const group = (prefix, count) => Array.from({length: count}, (_, i) => React.createElement(Grid.Item, {
    key: `${prefix}-${i}`, id: `${prefix}-${i}`, title: `${prefix}-${i}`,
    content: Icon.Circle, subtitle: 'Below tile',
  }));
  return React.createElement(Grid, {
    itemSize: Grid.ItemSize.Small, aspectRatio: '3/2', actions,
    selectedItemId: selected, onSelectionChange: setSelected,
  }, sections ? [
    React.createElement(Grid.Section, {key: 'wide', title: 'Wide Section', columns: 8, aspectRatio: '16/9'}, group('wide', 24)),
    React.createElement(Grid.Section, {key: 'tall', title: 'Tall Section', columns: 3, aspectRatio: '3/4'}, group('tall', 3)),
  ] : cards);
}
