import { useEffect, useSyncExternalStore } from 'react';

import { viewsStorage } from '../state/graphViews';
import { savedViews } from '../state/savedViews';

/** The saved views on offer: those the file holds, so a change shows once it is written. */
export function useGraphViews() {
  const saved = savedViews(viewsStorage());
  const { views, notice } = useSyncExternalStore(saved.subscribe, saved.get);
  useEffect(() => void saved.read(), [saved]);
  return { views, notice, dismiss: saved.dismiss, persist: saved.change };
}
