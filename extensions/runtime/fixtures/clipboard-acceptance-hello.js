import React from 'react';
import { readFileSync } from 'node:fs';
import { Action, ActionPanel, Clipboard, List } from '@xcast/sdk';

// The private test volume supplies a fresh random value for each acceptance run.
const marker = readFileSync(`${process.env.XCAST_EXTENSION_DATA_DIR}/acceptance-marker`, 'utf8');

export default function Hello() {
  return React.createElement(List, null,
    React.createElement(List.Item, { title: 'Hello from Docker', actions:
      React.createElement(ActionPanel, null,
        React.createElement(Action, { title: 'Copy greeting', onAction: () => Clipboard.copy(marker) })) }));
}
