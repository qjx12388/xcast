import React, { useEffect, useState } from 'react';
import { Action, ActionPanel, Clipboard, getPreferenceValues, List, open, openExtensionPreferences } from '@xcast/sdk';
import { searchLinearIssues } from './api.mjs';

const h = React.createElement;

export default function SearchLinear() {
  const prefs = getPreferenceValues();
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
        const result = await searchLinearIssues(
          query,
          prefs.apiKey,
          AbortSignal.any([controller.signal, AbortSignal.timeout(10000)]),
        );
        if (!controller.signal.aborted) setItems(result);
      } catch (err) {
        if (!controller.signal.aborted) {
          setError(
            err.name === 'TimeoutError'
              ? 'Linear timed out. Check your connection and retry.'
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
  }, [query, revision, prefs.apiKey]);

  const retry = h(Action, { title: 'Retry Search', onAction: () => setRevision((n) => n + 1) });
  const configure = h(Action, { title: 'Extension Preferences', onAction: () => openExtensionPreferences() });

  return h(
    List,
    {
      isLoading: loading,
      filtering: false,
      searchBarPlaceholder: 'Search Linear issues by title…',
      onSearchTextChange: setQuery,
      actions: h(ActionPanel, null, retry, configure),
    },
    h(List.EmptyView, {
      title: loading
        ? 'Searching Linear…'
        : error || (query.trim() ? 'No matching issues found' : 'Type an issue title to search'),
      description: 'Uses Personal API Key from local extension preferences',
    }),
    ...items.map((item) =>
      h(List.Item, {
        key: item.id,
        id: item.id,
        title: `${item.identifier} · ${item.title}`,
        subtitle: item.state,
        actions: h(
          ActionPanel,
          null,
          h(Action, { title: 'Open in Linear', onAction: () => open(item.url) }),
          h(Action, { title: 'Copy Issue Identifier', onAction: () => Clipboard.copy(item.identifier) }),
          h(Action, { title: 'Copy Issue URL', onAction: () => Clipboard.copy(item.url) }),
          retry,
        ),
      }),
    ),
  );
}
