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

type SyncMethod = 'sync.start' | 'sync.automatic';

interface Pressed {
  busy: boolean;
  error: ApiError | null;
  at: number;
  params: Record<string, unknown>;
}

const NOT_PRESSED: Pressed = { busy: false, error: null, at: 0, params: {} };

/** Whether `sync` shows that what was pressed is so after all: a sync ran since, or the switch is where it was put. */
function isSo(sync: SyncStatus, method: SyncMethod, { at, params }: Pressed): boolean {
  if (method === 'sync.automatic') return sync.automatic.on === params['on'];
  const since = (moment: string | null | undefined) => typeof moment === 'string' && Date.parse(moment) >= at;
  return sync.running?.by === 'request' || since(sync.last?.at) || since(sync.synced_at);
}

/** Send `method`, one at a time, and show what is so after it, not what was asked. An error lasts until a newer status shows that it worked. */
export function useSyncPress(method: SyncMethod): SyncPress {
  const { reads } = useStore().store;
  const { client } = useConnection();
  const { data } = useSync();
  const [pressed, set] = useState(NOT_PRESSED);
  const { busy, error } = pressed;
  if (error !== null && data !== undefined && data !== 'none' && isSo(data, method, pressed)) set(NOT_PRESSED);
  const press = useCallback(
    (params: Record<string, unknown> = {}) => {
      if (busy) return;
      const at = Date.now();
      set({ busy: true, error: null, at, params });
      const send = async () => {
        const refused = await client.request(method, params).then(() => null, toApiError);
        reads.stale('sync');
        await reads.settled(SLOT);
        set({ busy: false, error: refused, at, params });
      };
      void send();
    },
    [busy, client, method, reads],
  );
  return { busy, error, press };
}

/** Codes with which the daemon says that trying again changes nothing (D379). */
const FOR_A_PERSON = ['bad_request', 'not_found'];

/** Why sync stopped until a person does something, or null. While a sync runs this is of before it. */
export function stoppedBy({ problem, automatic, last }: SyncStatus): SyncError | null {
  if (problem !== null) return problem;
  if (automatic.on && automatic.failed?.for_a_person === true) return { code: 'bad_request', message: automatic.failed.message };
  const failed = last?.error;
  return failed !== undefined && FOR_A_PERSON.includes(failed.code) ? failed : null;
}

/** What a person has to solve before a sync can go on, or null. One that runs waits for nobody. */
export function toSolve({ data, error }: Read<Sync>): SyncError | null {
  if (error !== null) return ['internal', ...FOR_A_PERSON].includes(error.code) ? error : null;
  if (data === undefined || data === 'none' || !data.set_up || data.running !== null) return null;
  return stoppedBy(data);
}
