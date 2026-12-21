import { useCallback, useEffect, useMemo, useRef, useSyncExternalStore } from 'react';

import { useConnection } from '../api';
import type { Stale } from '../api/changes';
import type { ApiClient } from '../api/client';
import type { Read } from './liveReads';
import { useStore } from './store';

/**
 * One read kept in step with the daemon while the component is mounted: read
 * on mount, on every return to live and on each event of its kind. `load` may
 * be a new function each render; the key says which read it is.
 */
export function useLiveRead<T>(key: string, kind: Stale, load: (client: ApiClient) => Promise<T>): Read<T> & { retry: () => void } {
  const { store } = useStore();
  const { state, client } = useConnection();
  const { reads } = store;
  const live = state.status === 'live';
  const latest = useRef(load);
  useEffect(() => {
    latest.current = load;
  });

  useEffect(() => {
    if (!live) return;
    const run = () => void reads.run(key, () => latest.current(client));
    run();
    const unwatch = reads.watch(kind, run);
    return () => {
      unwatch();
      reads.drop(key);
    };
  }, [client, key, kind, live, reads]);

  const read = useHeld<T>(key);
  const retry = useCallback(() => void reads.run(key, () => latest.current(client), true), [client, key, reads]);
  return useMemo(() => ({ ...read, retry }), [read, retry]);
}

/** What a read holds, without asking for it. */
export function useHeld<T>(key: string): Read<T> {
  const { reads } = useStore().store;
  const subscribe = useCallback((onChange: () => void) => reads.subscribe(onChange), [reads]);
  const snapshot = useCallback(() => reads.get<T>(key), [key, reads]);
  return useSyncExternalStore(subscribe, snapshot, snapshot);
}
