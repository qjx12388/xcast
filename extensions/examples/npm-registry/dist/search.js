import React, { useEffect, useState } from 'react';
import { Action, ActionPanel, Clipboard, List, open } from '@xcast/sdk';
import { searchPackages } from './api.mjs';

const h = React.createElement;

export default function SearchNpm() {
  const [query, setQuery] = useState('');
  const [items, setItems] = useState([]);
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(false);
  const [revision, setRevision] = useState(0);

  useEffect(() => {
    const controller = new AbortController();
    setError('');
    setItems([]);
    setLoading(!!query.trim());
    const timer = setTimeout(async () => {
      try {
        const result = await searchPackages(
          query,
          AbortSignal.any([controller.signal, AbortSignal.timeout(10000)]),
        );
        if (!controller.signal.aborted) setItems(result);
      } catch (err) {
        if (!controller.signal.aborted) {
          setError(
            err.name === 'TimeoutError'
              ? 'npm registry timed out. Check your connection and retry.'
              : err.message,
          );
        }
      } finally {
        if (!controller.signal.aborted) setLoading(false);
      }
    }, 350);
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  }, [query, revision]);

  const retry = h(Action, { title: 'Retry Search', onAction: () => setRevision((n) => n + 1) });
  return h(
    List,
    {
      isLoading: loading,
      filtering: false,
      searchBarPlaceholder: 'Search public npm packages…',
      onSearchTextChange: setQuery,
      actions: h(ActionPanel, null, retry),
    },
    h(List.EmptyView, {
      title: loading
        ? 'Searching npm registry…'
        : error || (query.trim() ? 'No packages found' : 'Type a package name or keyword'),
      description: 'Public npm registry · no account required · results limited to 20',
    }),
    ...items.map((item) =>
      h(List.Item, {
        key: item.id,
        id: item.id,
        title: item.version ? `${item.title}@${item.version}` : item.title,
        subtitle: item.subtitle,
        actions: h(
          ActionPanel,
          null,
          h(Action, { title: 'Open on npmjs.com', onAction: () => open(item.url) }),
          h(Action, { title: 'Copy Package Name', onAction: () => Clipboard.copy(item.title) }),
          h(Action, { title: 'Copy Package URL', onAction: () => Clipboard.copy(item.url) }),
          retry,
        ),
      }),
    ),
  );
}
