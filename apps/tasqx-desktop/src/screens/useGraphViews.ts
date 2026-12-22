import { useEffect, useState } from 'react';

import { changeViews, emptyViews, readViews, viewsStorage } from '../state/graphViews';
import type { ViewsChange, ViewsFile } from '../state/graphViews';

const said = (err: unknown): string => (err instanceof Error ? err.message : String(err));

/** The saved views on offer: those the file holds, so a change shows once it is written. */
export function useGraphViews() {
  const [views, setViews] = useState<ViewsFile>(emptyViews);
  const [notice, setNotice] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    readViews(viewsStorage())
      .then(({ file, notice: problem }) => {
        if (cancelled) return;
        setViews(file);
        if (problem !== null) setNotice(problem);
      })
      .catch((err: unknown) => {
        if (!cancelled) setNotice(`Saved graph views could not be read: ${said(err)}`);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  async function persist(change: ViewsChange, message?: string): Promise<ViewsFile | null> {
    try {
      const file = await changeViews(viewsStorage(), change);
      setViews(file);
      if (message !== undefined) setNotice(message);
      return file;
    } catch (err) {
      setNotice(`Saved graph views could not be written: ${said(err)}`);
      return null;
    }
  }

  return { views, notice, dismiss: () => setNotice(null), persist };
}
