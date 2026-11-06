
import React from 'react';
import {Action, ActionPanel, Form, LocalStorage} from '@raycast/api';
export default function Command() {
  const [draft, setDraft] = React.useState('draft');
  React.useEffect(() => { void LocalStorage.setItem('formDraft', draft); }, [draft]);
  return React.createElement(Form, {actions: React.createElement(ActionPanel, null,
    React.createElement(Action, {title: 'First Form Action', onAction: () => LocalStorage.setItem('formWrongAction', 'yes')}),
    React.createElement(Action, {title: 'Save Draft', onAction: () => LocalStorage.setItem('formSubmitted', draft)}))},
    React.createElement(Form.TextField, {id: 'draft', title: 'Draft', value: draft, onChange: setDraft}));
}
