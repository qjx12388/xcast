
import React from 'react';
import { Action, MenuBarExtra, LocalStorage } from '@raycast/api';

export default function Command() {
  const [loading, setLoading] = React.useState(true);
  const [toggles, setToggles] = React.useState(0);
  const [eventType, setEventType] = React.useState(null);
  const [sectionClicks, setSectionClicks] = React.useState(0);
  const [nestedClicks, setNestedClicks] = React.useState(0);
  React.useEffect(() => {
    void LocalStorage.setItem('snapshot', JSON.stringify({loading, toggles, eventType, sectionClicks, nestedClicks}));
  }, [loading, toggles, eventType, sectionClicks, nestedClicks]);
  const title = loading ? 'Menu Loading' : 'Menu Ready';
  const tooltip = loading ? 'Menu tooltip loading' : 'Menu tooltip ready';
  return React.createElement(MenuBarExtra, {title, tooltip,
    icon: loading ? 'template.png' : "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAwAAAASCAYAAABvqT8MAAAAF0lEQVR4nGNgYGD4TyIe1TCqYVQDuRoAej3XKeBKFQoAAAAASUVORK5CYII=", isLoading: loading},
    React.createElement(MenuBarExtra.Section, null, React.createElement(MenuBarExtra.Section)),
    React.createElement(MenuBarExtra.Item, {title: 'Toggle loading', tooltip: 'Toggle loading tooltip', icon: 'template.png',
      onAction: event => { setEventType(event.type); setLoading(value => !value); setToggles(value => value + 1); },
      alternate: React.createElement(MenuBarExtra.Item, {title: 'Toggle quietly', tooltip: 'Toggle quietly tooltip', icon: 'template-ready.png',
        onAction: event => { setEventType(event.type); setLoading(value => !value); setToggles(value => value + 10); }} )}),
    React.createElement(MenuBarExtra.Item, {title: 'Status ' + toggles}),
    React.createElement(MenuBarExtra.Section),
    React.createElement(MenuBarExtra.Section, {title: 'Combination Section'},
      React.createElement(MenuBarExtra.Item, {title: 'Section Action', icon: 'template.png',
        shortcut: {modifiers: ['cmd', 'shift'], key: 'j'},
        onAction: () => setSectionClicks(value => value + 1)}),
      React.createElement(MenuBarExtra.Item, {title: 'Disabled Action', disabled: true,
        onAction: () => setSectionClicks(value => value + 100)})),
    React.createElement(MenuBarExtra.Submenu, {title: 'Nested Menu'},
      React.createElement(MenuBarExtra.Item, {title: 'Nested Action', icon: 'template-ready.png',
        onAction: () => setNestedClicks(value => value + 1)}),
      React.createElement(MenuBarExtra.Separator),
      React.createElement(MenuBarExtra.Item, {title: 'Nested Disabled', disabled: true,
        onAction: () => setNestedClicks(value => value + 100)})),
    React.createElement(MenuBarExtra.Submenu, {title: 'Separator Sections'},
      React.createElement(MenuBarExtra.Section, null, React.createElement(MenuBarExtra.Separator)),
      React.createElement(MenuBarExtra.Item, {title: 'First'}),
      React.createElement(MenuBarExtra.Section, null, React.createElement(MenuBarExtra.Separator)),
      React.createElement(MenuBarExtra.Item, {title: 'Second'}),
      React.createElement(MenuBarExtra.Section, {title: 'Separator Heading'}, React.createElement(MenuBarExtra.Separator)),
      React.createElement(MenuBarExtra.Item, {title: 'Last'}),
      React.createElement(MenuBarExtra.Section, null, React.createElement(MenuBarExtra.Separator))),
    React.createElement(MenuBarExtra.Section));
}
