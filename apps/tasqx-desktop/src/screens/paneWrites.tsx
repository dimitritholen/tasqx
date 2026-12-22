import { useEffect } from 'react';

import { useConnection } from '../api';
import type { ApiClient } from '../api/client';
import type { ApiError } from '../api/envelope';
import { FORM, paneKey } from '../state/paneFields';
import { useStore } from '../state/store';

/**
 * Whether a write is offered and possible now, and one write at a time with
 * the refusal it got (D329).
 */

/** What each client's daemon last published: a dropped connection forgets it, the pane should not. */
const published = new WeakMap<ApiClient, Map<string, boolean>>();

/**
 * `offers`: show the control, for a method or for one param of it. While offline that is what the daemon offered
 * when last seen, so the pane keeps its shape and its controls read as paused.
 * `writable`: the control may be used now. Offline is read-only (D307).
 * `can`: both at once, for a form or a question that was already open when the
 * daemon behind it changed; `paused` says why it cannot.
 */
export function useWrites(): {
  writable: boolean;
  offers: (method: string, param?: string) => boolean;
  can: (method: string, param?: string) => boolean;
  paused: string;
} {
  const { client, state } = useConnection();
  const writable = state.status === 'live';
  const offers = (method: string, param?: string): boolean => {
    let known = published.get(client);
    if (known === undefined) published.set(client, (known = new Map()));
    const key = `${method} ${param ?? ''}`;
    if (writable) known.set(key, client.supports(method) && (param === undefined || client.supportsParam(method, param)));
    return known.get(key) ?? false;
  };
  return {
    writable,
    offers,
    can: (method, param) => writable && offers(method, param),
    paused: writable ? 'This daemon does not take it' : 'Paused while offline',
  };
}

/** Whether a write of this task got no answer and the reader has not checked it since. */
export function useUnanswered(task: string): boolean {
  return useStore().state.unanswered[task] !== undefined;
}

/**
 * One write of a task's field: whether it is out, and the last refusal. Both
 * live in the store, so closing the pane and opening it again neither sends
 * the same thing twice nor loses what the daemon said (D329). While the view is
 * not live nothing is sent, however it was asked for: what was typed stays. A
 * second press while one is out does nothing; the control is not disabled for it, because a
 * disabled control loses keyboard focus.
 */
export function useWrite(
  task: string,
  field: string,
): {
  busy: boolean;
  error: ApiError | null;
  /** What was in the fields when the write that is out, or was refused, left. */
  sent: Record<string, string>;
  clear: () => void;
  run: (write: () => Promise<string | void>) => Promise<boolean>;
} {
  const { state, store } = useStore();
  const { writable } = useWrites();
  const { busy = false, error = null, sent = {} } = state.paneWrites[paneKey(task, field)] ?? {};
  // A refusal that was on screen has been read; one that came after the pane closed has not.
  useEffect(() => () => store.fields.settle(task, field), [field, store, task]);
  const run = (write: () => Promise<string | void>) => (writable ? store.fields.submitOnce(task, field, write) : Promise.resolve(false));
  return { busy, error, sent, clear: () => store.fields.settle(task, field), run };
}

/**
 * A form outside the task pane: what is typed in it is kept in the store under
 * `owner`, for the store open now, and its write clears only what it sent
 * (D329, D336). `name` is what it makes; `blank` is what it holds before
 * anything is typed; `verbatim` are the fields stored with their whitespace;
 * `rev` is the revision that was read of what it changes, if it changes something.
 */
export function useForm<Field extends string>(owner: string, name: string, blank: Record<Field, string>, kept: { verbatim?: NoInfer<Field>[]; rev?: number } = {}) {
  const { state, store } = useStore();
  const { fields } = store;
  return {
    ...useWrite(owner, FORM),
    values: (state.forms[paneKey(owner, FORM)]?.values ?? blank) as Record<Field, string>,
    type: (field: Field, value: string) => fields.typeForm(owner, { name, blank, ...kept }, field, value),
    drop: () => fields.discard(owner, FORM),
    /** Whether something is still typed in it, asked now rather than at the last render. */
    isTyped: () => fields.hasForm(owner),
  };
}
