
import React from 'react';
import {Action, ActionPanel, Detail, List, LocalStorage, useNavigation} from '@raycast/api';

function Page({setState}) {
  const navigation = useNavigation();
  return React.createElement(Detail, {
    markdown: '# PUSHED PAGE\n\nPUSH CALLBACK OK',
    actions: React.createElement(ActionPanel, null,
      React.createElement(Action, {title: 'Pop Page', shortcut: {modifiers: ['cmd'], key: 'b'},
        onAction: () => navigation.pop()})),
  });
}

export default function Command() {
  const [state, setState] = React.useState('ROOT');
  React.useEffect(() => { void LocalStorage.setItem('state', state); }, [state]);
  const page = React.createElement(Page, {setState});
  return React.createElement(List, null,
    React.createElement(List.Item, {title: state === 'ROOT' ? 'ROOT PAGE' : 'RETURNED PAGE',
      subtitle: state === 'ROOT' ? 'NAVIGATION READY' : 'POP CALLBACK OK',
      actions: React.createElement(ActionPanel, null,
        React.createElement(Action.Push, {title: 'Push Page', shortcut: {modifiers: ['cmd'], key: 'p'},
          target: page, onPush: () => setState('PUSHED'), onPop: () => setState('RETURNED')}))
    }));
}
