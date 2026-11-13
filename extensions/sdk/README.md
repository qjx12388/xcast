# @xcast/sdk

An independent XCast SDK. Requires Node >=22.15 and XCast host protocol 1 (XCast 0.1.x).

```js
import React from 'react';
import { Action, ActionPanel, List, Clipboard } from '@xcast/sdk';
export default function Hello() {
  return React.createElement(List, null,
    React.createElement(List.Item, { title: 'Hello', actions:
      React.createElement(ActionPanel, null,
        React.createElement(Action, {title: 'Copy', onAction: () => Clipboard.copy('Hello')})) }));
}
```

Pack with `npm pack` in this directory, or use `python3 scripts/local-npm.py` from the repository root to publish to local Verdaccio. No public npm publication is performed. Install a pinned version and commit package-lock.json. The container runtime uses that installed SDK and rejects unsupported versions. Existing extensions without an SDK dependency continue to use the bundled SDK. React is supplied by the host runtime so hooks share one instance.

The main entry provides UI components, clipboard, storage, preferences, OAuth and host operations. `@xcast/sdk/utils` provides hooks and helper functions; its TypeScript surface is not yet declared. Main-entry types cover the documented components and operations below; legacy compatibility aliases and runtime internals are not a stable typed API.

Declare host capabilities in `xcastPermissions`: for example `clipboard.write` for copying and `browser.open` for opening URLs. Requests still need host authorization. Importing this package in plain Node does not grant host access. Runtime initialization and protocol functions are internal. Node code can access its container filesystem and network; SDK checks are not an OS sandbox.
