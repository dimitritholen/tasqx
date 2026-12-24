import { useCallback, useEffect, useState } from 'react';

import { useConnection } from '../api';
import type { ApiClient } from '../api/client';
import { toApiError, type ApiError } from '../api/envelope';
import type { SyncError, SyncStatus } from '../api/sync';
import type { Read } from './liveReads';
import { useStore } from './store';
import { useHeld, useLiveRead } from './useLiveRead';

/**
 * How sync stands (D379), one answer for the whole window: the notice over
 * every screen keeps it read, and Settings shows it. It is read again on every
 * return to live, which a dropped event leads to, and when the daemon says
 * that a sync began or ended.
 */
const SLOT = 'sync';

/** `'none'`: a daemon from before D379, which cannot say. */
export type Sync = SyncStatus | 'none';

const load = async (client: ApiClient): Promise<Sync> => (client.supports('sync.status') ? client.request<SyncStatus>('sync.status') : 'none');

/** For the one component that is always there. */
export const useSyncKept = (): Read<Sync> => useLiveRead<Sync>(SLOT, SLOT, 'sync', load);

export const useSync = (): Read<Sync> => useHeld<Sync>(SLOT);

/**
 * Ask again every `everyMs`, and when the window gets the focus: no event tells
 * of a sync, a setup or a setting in a terminal. Null asks nothing.
 */
export function useSyncAsked(everyMs: number | null): void {
  const { reads } = useStore().store;
  useEffect(() => {
    if (everyMs === null) return;
    const ask = () => reads.stale('sync');
    ask();
    const timer = setInterval(ask, everyMs);
    window.addEventListener('focus', ask);
    return () => {
      clearInterval(timer);
      window.removeEventListener('focus', ask);
    };
  }, [everyMs, reads]);
}

export interface SyncPress {
  busy: boolean;
  error: ApiError | null;
  press: (params?: Record<string, unknown>) => void;
}

/** Send `method`, one at a time, and show what is so after it, not what was asked. */
export function useSyncPress(method: 'sync.start' | 'sync.automatic'): SyncPress {
  const { reads } = useStore().store;
  const { client } = useConnection();
  const [{ busy, error }, set] = useState<{ busy: boolean; error: ApiError | null }>({ busy: false, error: null });
  const press = useCallback(
    (params: Record<string, unknown> = {}) => {
      if (busy) return;
      set({ busy: true, error: null });
      const send = async () => {
        const refused = await client.request(method, params).then(() => null, toApiError);
        reads.stale('sync');
        await reads.settled(SLOT);
        set({ busy: false, error: refused });
      };
      void send();
    },
    [busy, client, method, reads],
  );
  return { busy, error, press };
}

/** Codes with which the daemon says that trying again changes nothing (D379). */
const FOR_A_PERSON = ['bad_request', 'not_found'];

/** What a person has to solve before a sync can go on, or null. */
export function toSolve({ data, error }: Read<Sync>): SyncError | null {
  if (error !== null) return ['internal', ...FOR_A_PERSON].includes(error.code) ? error : null;
  if (data === undefined || data === 'none' || !data.set_up) return null;
  const { problem, automatic, last } = data;
  if (problem !== null) return problem;
  if (automatic.on && automatic.failed?.for_a_person === true) return { code: 'bad_request', message: automatic.failed.message };
  const failed = last?.error;
  return failed !== undefined && FOR_A_PERSON.includes(failed.code) ? failed : null;
}
