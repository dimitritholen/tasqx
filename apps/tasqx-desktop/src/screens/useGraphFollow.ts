import { useEffect, useRef, useState } from 'react';

import { useConnection } from '../api';
import type { GraphFilters, GraphRequest } from '../state/graph';
import { useStore } from '../state/store';

/**
 * The graph on screen answers `request` and follows the daemon (D350): what
 * is drawn already is read again on every return to live, and after each event
 * that changes it. Coming to the screen and `r` are asking for what is new, so
 * neither leaves it waiting behind a selection. A change that `filters` hide is no news.
 */
export function useGraphFollow(request: GraphRequest | null, supported: boolean, filters: GraphFilters): void {
  const { store } = useStore();
  const { controller } = useConnection();
  const opened = useRef(false);
  useEffect(() => store.graph.filterBy(filters), [filters, store]);
  // Before the graph is opened: what is loading already is not what that asks for.
  useEffect(() => {
    if (!supported) return;
    store.graph.catchUp();
    const unwatch = store.reads.watch('graph', () => void store.graph.refresh());
    return () => {
      unwatch();
      store.graph.leave();
    };
  }, [supported, store]);
  useEffect(() => {
    if (!supported || request === null) return;
    const asked = !opened.current || controller.getState().resyncReasons.at(-1) === 'manual refresh';
    opened.current = true;
    store.graph.open(request, asked);
  }, [supported, request, store, controller]);
}

/** The task a graph without a root opens on: the first of the page, and still that one when another comes to lead it. */
export function useFirstTask(): number | null {
  const first = useStore().state.tasks.data[0]?.short_id ?? null;
  const [held, hold] = useState(first);
  if (held === null && first !== null) hold(first);
  return held ?? first;
}
