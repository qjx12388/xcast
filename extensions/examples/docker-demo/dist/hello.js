import React from 'react';
import { Action, ActionPanel, Clipboard, List } from '@xcast/sdk';

export default function Hello() {
  return React.createElement(List, null,
    React.createElement(List.Item, { title: 'Hello from Docker', actions:
      React.createElement(ActionPanel, null,
        React.createElement(Action, { title: 'Copy greeting', onAction: () => Clipboard.copy('Hello from Docker') })) }));
}
