import { useEffect } from 'react';

import { useConnection } from '../api';
import type { MemoryFilters } from '../state/memory';
import { useStore } from '../state/store';

/** How long a keystroke or filter change waits before it becomes a request. */
export const MEMORY_DEBOUNCE_MS = 250;

/**
 * The list that answers `filters`, asked for when one changes and on every
 * return to live, and in step with the daemon's events while the screen is up.
 * The result asks at once.
 */
export function useMemoryQuery(filters: MemoryFilters): () => void {
  const { store } = useStore();
  const live = useConnection().state.status === 'live';
  useEffect(() => {
    if (!live) return;
    const timer = setTimeout(() => void store.runMemoryQuery(filters), MEMORY_DEBOUNCE_MS);
    return () => clearTimeout(timer);
  }, [live, store, filters]);
  useEffect(() => {
    if (!live) return;
    // What changed while the screen was away; an item that was opened from another screen is being read already.
    if (!store.getState().memoryDetail.loading) void store.openMemory.refresh();
    return store.reads.watch('memory', () => {
      void store.reloadMemoryResults();
      void store.openMemory.refresh();
    });
  }, [live, store]);
  return () => {
    if (live) void store.runMemoryQuery(filters);
  };
}
