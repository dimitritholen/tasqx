import { useEffect } from 'react';

import { useConnection } from '../api';
import type { ApiClient } from '../api/client';
import type { ApiError } from '../api/envelope';
import { paneKey } from '../state/paneFields';
import { useStore } from '../state/store';

/**
 * Whether a write is offered and possible now, and one write at a time with
 * the refusal it got (D329).
 */

/** Whether the connected daemon publishes a method; the UI offers nothing it does not. */
export function useSupports(): (method: string) => boolean {
  const { client } = useConnection();
  return (method) => client.supports(method);
}

/** What each client's daemon last published: a dropped connection forgets it, the pane should not. */
const published = new WeakMap<ApiClient, Map<string, boolean>>();

/**
 * `offers`: show the control. While offline that is what the daemon offered
 * when last seen, so the pane keeps its shape and its controls read as paused.
 * `writable`: the control may be used now. Offline is read-only (D307).
 * `can`: both at once, for a form or a question that was already open when the
 * daemon behind it changed; `paused` says why it cannot.
 */
export function useWrites(): {
  writable: boolean;
  offers: (method: string) => boolean;
  can: (method: string) => boolean;
  paused: string;
} {
  const { client, state } = useConnection();
  const writable = state.status === 'live';
  const offers = (method: string): boolean => {
    let known = published.get(client);
    if (known === undefined) published.set(client, (known = new Map()));
    if (writable) known.set(method, client.supports(method));
    return known.get(method) ?? false;
  };
  return {
    writable,
    offers,
    can: (method) => writable && offers(method),
    paused: writable ? 'This daemon does not take it' : 'Paused while offline',
  };
}

/**
 * One write of a task's field: whether it is out, and the last refusal. Both
 * live in the store, so closing the pane and opening it again neither sends
 * the same thing twice nor loses what the daemon said (D329). A second press
 * while one is out does nothing; the control is not disabled for it, because a
 * disabled control loses keyboard focus.
 */
export function useWrite(
  task: string,
  field: string,
): {
  busy: boolean;
  error: ApiError | null;
  clear: () => void;
  run: (write: () => Promise<void>) => Promise<boolean>;
} {
  const { state, store } = useStore();
  const { busy = false, error = null } = state.paneWrites[paneKey(task, field)] ?? {};
  // A refusal that was on screen has been read; one that came after the pane closed has not.
  useEffect(() => () => store.fields.settle(task, field), [field, store, task]);
  return { busy, error, clear: () => store.fields.settle(task, field), run: (write) => store.fields.once(task, field, write) };
}
