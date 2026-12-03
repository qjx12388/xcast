import React, { useEffect, useState } from 'react';
import { MenuBarExtra, open } from '@xcast/sdk';
import { searchPackages } from './api.mjs';

const h = React.createElement;

export default function StatusMenuBar() {
  const [packages, setPackages] = useState([]);
  const [status, setStatus] = useState('Checking npm…');
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    const controller = new AbortController();
    (async () => {
      try {
        const items = await searchPackages(
          'raycast',
          AbortSignal.any([controller.signal, AbortSignal.timeout(8000)]),
        );
        if (!controller.signal.aborted) {
          setPackages(items.slice(0, 5));
          setStatus(`npm: ${items.length}`);
        }
      } catch (err) {
        if (!controller.signal.aborted) setStatus(`npm: ${err.message.slice(0, 40)}`);
      } finally {
        if (!controller.signal.aborted) setLoading(false);
      }
    })();
    return () => controller.abort();
  }, []);

  return h(
    MenuBarExtra,
    { title: status, isLoading: loading, tooltip: 'npm Registry Status' },
    h(
      MenuBarExtra.Section,
      { title: 'Featured Packages' },
      ...packages.map((pkg) =>
        h(MenuBarExtra.Item, {
          key: pkg.id,
          title: pkg.version ? `${pkg.title}@${pkg.version}` : pkg.title,
          subtitle: pkg.subtitle,
          onAction: () => open(pkg.url),
        }),
      ),
    ),
    h(MenuBarExtra.Item, {
      title: 'Open npmjs.com',
      onAction: () => open('https://www.npmjs.com/'),
    }),
  );
}
