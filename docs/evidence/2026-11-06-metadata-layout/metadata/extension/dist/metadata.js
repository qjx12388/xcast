
import React from 'react';
import {Action, ActionPanel, Color, Icon, Image, List, LocalStorage} from '@raycast/api';

export default function Command() {
  const [selected, setSelected] = React.useState('metadata-item');
  const [tagClicks, setTagClicks] = React.useState(0);
  const [rootClicks, setRootClicks] = React.useState(0);
  const [empty, setEmpty] = React.useState(false);
  const [emptyClicks, setEmptyClicks] = React.useState(0);
  React.useEffect(() => {
    void LocalStorage.setItem('state', JSON.stringify({selected, tagClicks, rootClicks, empty, emptyClicks}));
  }, [selected, tagClicks, rootClicks, empty, emptyClicks]);
  const rootAction = () => setRootClicks(value => value + 1);
  return React.createElement(List, {
    isShowingDetail: true, selectedItemId: selected, onSelectionChange: setSelected,
    actions: React.createElement(ActionPanel, null,
      React.createElement(Action, {title: 'Auto Focus Root', autoFocus: true,
        shortcut: {modifiers: ['cmd'], key: 'r'}, onAction: rootAction}),
      React.createElement(Action, {title: 'Destructive Root', style: Action.Style.Destructive,
        onAction: rootAction}),
      React.createElement(Action, {title: 'Show Empty', shortcut: {modifiers: ['cmd'], key: 'e'},
        onAction: () => setEmpty(true)})),
  }, empty ? React.createElement(List.EmptyView, {
    title: 'EMPTY ACCESSORIES',
    description: 'Empty action fallback',
    actions: React.createElement(ActionPanel, null,
      React.createElement(Action, {title: 'Empty Action', shortcut: {modifiers: ['cmd'], key: 'n'},
        onAction: () => setEmptyClicks(value => value + 1)})),
  }) : React.createElement(List.Item, {
    id: 'metadata-item',
    title: {value: 'Metadata Acceptance', tooltip: 'ITEM TITLE TOOLTIP'},
    subtitle: {value: 'Accessory Acceptance', tooltip: 'ACCESSORY TOOLTIP'},
    accessories: [
      {icon: {source: Icon.Checkmark, tintColor: Color.Green}, tooltip: 'ICON ACCESSORY TOOLTIP'},
      {text: {value: 'READY', color: Color.Green}, tooltip: 'TEXT ACCESSORY TOOLTIP'},
      {tag: {value: 'BETA', color: Color.Orange}, tooltip: 'TAG ACCESSORY TOOLTIP'},
      {date: new Date('2026-11-05T00:00:00Z'), tooltip: 'DATE ACCESSORY TOOLTIP'},
    ],
    detail: React.createElement(List.Item.Detail, {
      markdown: '# Metadata Acceptance',
      metadata: React.createElement(List.Item.Detail.Metadata, null,
        React.createElement(List.Item.Detail.Metadata.Label, {
          title: 'Status', icon: {source: 'missing.svg', fallback: 'square.svg',
            mask: Image.Mask.Circle, tintColor: Color.Blue},
          text: {value: 'Ready', color: Color.Green},
        }),
        React.createElement(List.Item.Detail.Metadata.TagList, {title: 'Actions'},
          React.createElement(List.Item.Detail.Metadata.TagList.Item, {text: 'PLAIN'}),
          React.createElement(List.Item.Detail.Metadata.TagList.Item, {
            text: 'CLICK TAG', color: Color.Orange,
            icon: {source: 'missing.svg', fallback: 'square.svg',
              mask: Image.Mask.RoundedRectangle, tintColor: Color.Orange},
            onAction: () => setTagClicks(value => value + 1),
          })),
        React.createElement(List.Item.Detail.Metadata.Link, {
          title: 'Documentation', text: 'https://example.invalid/docs',
          target: 'https://example.invalid/docs',
        }),
      ),
    }),
  }), ...(!empty ? ['first', 'second', 'third', 'fourth'].map(name => React.createElement(List.Item, {
    key: name, id: ['first', 'second'].includes(name) ? name : undefined, title: `${name.toUpperCase()} LONG ROW`,
    detail: React.createElement(List.Item.Detail, {
      markdown: `# ${name.toUpperCase()} TOP\n\n` + Array.from({length: 30}, (_, i) => `${name} paragraph ${i}\n\n`).join('') + `${name.toUpperCase()} BOTTOM`,
    }),
  })).concat(React.createElement(List.Item, {key: 'blank', id: 'blank', title: 'BLANK ROW'})) : []));
}
