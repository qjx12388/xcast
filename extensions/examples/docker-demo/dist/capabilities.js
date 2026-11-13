import React, { useState } from 'react';
import { readFile } from 'node:fs/promises';
import { Action, ActionPanel, Clipboard, Form, open } from '@xcast/sdk';

export default function Capabilities() {
  const [files, setFiles] = useState([]);
  const [path, setPath] = useState('');
  const [url, setUrl] = useState('https://example.com/');
  const [result, setResult] = useState('Choose an action.');
  const run = async operation => {
    try { setResult(await operation()); }
    catch (error) { setResult(`Error: ${error.message}`); }
  };
  const read = async target => {
    if (!target) throw new Error('Choose or enter a file path first');
    const data = await readFile(target);
    return `File: ${data.length} bytes; first bytes (hex): ${data.subarray(0, 32).toString('hex')}`;
  };
  return React.createElement(Form, { actions: React.createElement(ActionPanel, null,
    React.createElement(Action, { title: 'Read selected file', onAction: () => run(() => read(files[0])) }),
    React.createElement(Action, { title: 'Try entered path', onAction: () => run(() => read(path)) }),
    React.createElement(Action, { title: 'Read clipboard text', onAction: () => run(async () => `Clipboard: ${(await Clipboard.readText() ?? '').slice(0, 128)}`) }),
    React.createElement(Action, { title: 'Open HTTPS URL', onAction: () => run(async () => { await open(url); return 'Open request accepted.'; }) })) },
    React.createElement(Form.FilePicker, { id: 'files', title: 'Selected file', allowMultipleSelection: false, value: files, onChange: setFiles }),
    React.createElement(Form.TextField, { id: 'path', title: 'Path to test', value: path, onChange: setPath, placeholder: 'Enter a path to test authorization' }),
    React.createElement(Form.TextField, { id: 'url', title: 'HTTPS URL', value: url, onChange: setUrl }),
    React.createElement(Form.Description, { title: 'Result', text: result }));
}
