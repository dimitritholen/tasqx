import { useCallback, useEffect, useMemo, useRef, useSyncExternalStore } from 'react';

import { useConnection } from '../api';
import type { Stale } from '../api/changes';
import type { ApiClient } from '../api/client';
import type { Read } from './liveReads';
import { useStore } from './store';

export type LiveRead<T> = Read<T> & { retry: () => void };

/**
 * One slot kept in step with the daemon while the component is mounted: read
 * on mount, on every return to live, when the question changes and on each
 * event of its kind. What stands beside the rows of the page is not `fresh` from
 * such an event until its own answer: the rows may be newer. `load` may be a new function each render; `question` says
 * what it asks.
 */
export function useLiveRead<T>(slot: string, question: string, kind: Stale, load: (client: ApiClient) => Promise<T>): LiveRead<T> {
  const { reads } = useStore().store;
  const { state, client } = useConnection();
  const live = state.status === 'live';
  const latest = useRef(load);
  useEffect(() => {
    latest.current = load;
  });

  useEffect(() => {
    if (!live) return;
    const run = () => void reads.run(slot, () => latest.current(client));
    run();
    const again = () => {
      if (kind === 'page') reads.drop(slot);
      run();
    };
    const unwatch = reads.watch(kind, again);
    return () => {
      unwatch();
      reads.drop(slot);
    };
  }, [client, kind, live, question, reads, slot]);

  const read = useHeld<T>(slot);
  const retry = useCallback(() => {
    reads.drop(slot);
    void reads.run(slot, () => latest.current(client));
  }, [client, reads, slot]);
  return useMemo(() => ({ ...read, retry }), [read, retry]);
}

/** What a slot holds, without asking for it. */
export function useHeld<T>(slot: string): Read<T> {
  const { reads } = useStore().store;
  const subscribe = useCallback((onChange: () => void) => reads.subscribe(onChange), [reads]);
  const snapshot = useCallback(() => reads.get<T>(slot), [reads, slot]);
  return useSyncExternalStore(subscribe, snapshot, snapshot);
}

/** The clock a set is drawn by: its own once it is not fresh, so nothing runs on in what the daemon may have stopped (D328). */
export const drawnAt = ({ data, fresh }: Read<{ at: number }>, now: number): number => (data === undefined || fresh ? now : data.at);
