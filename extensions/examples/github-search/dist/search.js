import React, { useEffect, useState } from 'react';
import { Action, ActionPanel, Clipboard, List, open } from '@xcast/sdk';
import { searchRepositories } from './search-api.mjs';
const h = React.createElement;
export default function Search() {
  const [query,setQuery] = useState('');
  const [items,setItems] = useState([]);
  const [error,setError] = useState('');
  const [loading,setLoading] = useState(false);
  const [revision,setRevision] = useState(0);
  useEffect(() => {
    const controller = new AbortController();
    setError(''); setItems([]); setLoading(!!query.trim());
    const timer = setTimeout(async () => {
      try { const result = await searchRepositories(query, AbortSignal.any([controller.signal,AbortSignal.timeout(10000)]));
        if (!controller.signal.aborted) setItems(result);
      } catch (error) { if (!controller.signal.aborted) setError(error.name === 'TimeoutError' ? 'GitHub timed out. Check your connection and retry.' : error.message); }
      finally { if (!controller.signal.aborted) setLoading(false); }
    },350);
    return () => {clearTimeout(timer);controller.abort();};
  },[query,revision]);
  const retry = h(Action,{title:'Retry Search',onAction:()=>setRevision(n=>n+1)});
  return h(List,{isLoading:loading,filtering:false,searchBarPlaceholder:'Search public GitHub repositories…',onSearchTextChange:setQuery,
    actions:h(ActionPanel,null,retry)},
    h(List.EmptyView,{title:loading ? 'Searching GitHub…' : error || (query.trim() ? 'No repositories found' : 'Type a repository name or topic'),description:'Public API · no account required · results limited to 20'}),
    ...items.map(item=>h(List.Item,{key:item.id,id:item.id,title:item.title,subtitle:item.subtitle,
      actions:h(ActionPanel,null,h(Action,{title:'Open Repository',onAction:()=>open(item.url)}),
        h(Action,{title:'Copy Repository URL',onAction:()=>Clipboard.copy(item.url)}),retry)})));
}
