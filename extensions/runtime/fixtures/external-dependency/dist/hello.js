import React from 'react';
import isNumber from 'is-number';
import { List } from '@xcast/sdk';
export default function Hello() {
  return React.createElement(List, null, React.createElement(List.Item, { title: isNumber('42') ? 'External dependency loaded' : 'Dependency failed' }));
}
