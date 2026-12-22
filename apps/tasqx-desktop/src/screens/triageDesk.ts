import { useRef, useState } from 'react';

import { useConnection } from '../api';
import type { ApiClient } from '../api/client';
import { ApiError, maybeSaved, toApiError } from '../api/envelope';
import type { TaskDetail } from '../api/types';
import { currentRoute } from '../shell/router';
import { guardOnAll } from '../state/openTask';
import { paneKey } from '../state/paneFields';
import { useStore } from '../state/store';
import type { DashboardStore } from '../state/store';
import { decided, decisionParams, DECISIONS, handled, INBOX, nextAfter, readOutcome } from '../state/triage';
import type { Decision, Inbox } from '../state/triage';
import { useWrite, useWrites } from './paneWrites';
import { setSelection } from './route';

/** Deciding on a proposal from the pane (#110), on whichever screen it is open. */

/** Whether the pane still has it: by the address, which is ahead of the pane while that reads. */
const isOpen = (task: TaskDetail): boolean => currentRoute().query['sel'] === String(task.short_id);

/** Whether the inbox still shows this proposal: only then does another one take its place. */
function isShown(task: TaskDetail): boolean {
  return currentRoute().screen === 'triage' && isOpen(task);
}

/** What to say of a refusal: how it was handled, that it changed, or else the daemon's own words. */
async function refusalOf(store: DashboardStore, client: ApiClient, task: TaskDetail, err: unknown): Promise<ApiError> {
  const error = toApiError(err);
  const now = store.task.newest(task.id);
  if (error.code !== 'conflict' || now === undefined) return error;
  if (now.status !== 'triage') {
    // Its events only say how; without them it still says what it is now.
    const how = await readOutcome(client, task.id).then((outcome) => outcome.how, () => null);
    return new ApiError('conflict', handled(now, how));
  }
  if (now._rev === task._rev) return error;
  return new ApiError('conflict', 'It changed while you were reading, so nothing was decided. This is how it is now.');
}

const DONE: Record<Decision['action'], string> = { accept: 'accepted', decline: 'declined', duplicate: 'marked a duplicate' };

/**
 * Send one decision on what the reader saw: never again by itself on a newer
 * revision, whatever changed in it. The next proposal is taken from the list as
 * it is after it, and only selected when the reader is still on this one, in
 * this store.
 */
async function decide(store: DashboardStore, client: ApiClient, task: TaskDetail, decision: Decision): Promise<void> {
  const { owner, paneWrites } = store.getState();
  const isTaken = DECISIONS.some((kind) => kind !== decision.action && paneWrites[paneKey(task.id, kind)]?.busy === true);
  if (isTaken) throw new ApiError('bad_request', 'Another decision on it is being saved.');
  const isSameStore = () => store.getState().owner === owner;
  try {
    await store.task.write(task.id, 'task.triage', { ref: task.id, ...decisionParams(decision) }, guardOnAll(task));
  } catch (err) {
    const error = await refusalOf(store, client, task, err);
    // The pane says it where the proposal is; one that was left has nowhere else to.
    if (isSameStore() && !maybeSaved(error) && !isOpen(task)) {
      store.sayTriage({ task: task.id, text: `#${task.short_id} was not ${DONE[decision.action]}: ${error.message}` });
    }
    throw error;
  }
  if (!isSameStore()) return;
  store.reads.stale('triage');
  await store.reads.settled(INBOX);
  if (!isSameStore()) return;
  const text = decided(task.short_id, decision);
  if (!isShown(task)) return store.sayTriage({ task: task.id, text });
  const next = nextAfter(store.reads.get<Inbox>(INBOX).data?.tasks ?? [], task.short_id);
  store.sayTriage({ task: task.id, text, next });
  setSelection(next);
}

export type TriageForm = 'decline' | 'duplicate';

export interface TriageDesk {
  /** It is a proposal, and this daemon takes a decision on it. */
  offered: boolean;
  /** A decision is out: a second one would only be refused. */
  busy: boolean;
  /** Why it was not accepted, in the daemon's words. */
  refusal: ApiError | null;
  /** A decision of any kind was refused because it had left triage before. */
  tooLate: boolean;
  form: TriageForm | null;
  /** Opened by a press, not found open. */
  byHand: boolean;
  toggle: (form: TriageForm) => void;
  close: () => void;
  accept: () => void;
  decide: (decision: Decision) => Promise<void>;
}

/** The form that is open: found open where something is still typed in it. Closed, the focus goes back to what opened it. */
function useForms(task: TaskDetail) {
  const { store } = useStore();
  const typed = (['decline', 'duplicate'] as const).find((kind) => store.fields.has(task.id, kind)) ?? null;
  const [{ form, byHand }, set] = useState<{ form: TriageForm | null; byHand: boolean }>({ form: typed, byHand: false });
  const opener = useRef<HTMLElement | null>(null);
  const close = () => {
    set({ form: null, byHand: false });
    opener.current?.focus();
  };
  const toggle = (wanted: TriageForm) => {
    if (form === wanted) return close();
    opener.current = document.activeElement as HTMLElement | null;
    set({ form: wanted, byHand: true });
  };
  return { form, byHand, close, toggle };
}

export function useTriageDesk(task: TaskDetail): TriageDesk {
  const { state, store } = useStore();
  const { client } = useConnection();
  const { offers, can } = useWrites();
  // Held here, not only in the form of each: that goes when the proposal leaves triage.
  const accept = useWrite(task.id, 'accept');
  const decline = useWrite(task.id, 'decline');
  const duplicate = useWrite(task.id, 'duplicate');
  const forms = useForms(task);
  const busy = DECISIONS.some((kind) => state.paneWrites[paneKey(task.id, kind)]?.busy === true);
  const isProposal = task.status === 'triage';
  const send = (decision: Decision) => decide(store, client, task, decision);
  return {
    ...forms,
    offered: isProposal && offers('task.triage'),
    busy,
    refusal: isProposal ? accept.error : null,
    tooLate: !isProposal && [accept, decline, duplicate].some(({ error }) => error?.code === 'conflict'),
    accept: () => {
      if (!busy && can('task.triage')) void accept.run(() => send({ action: 'accept' }));
    },
    decide: send,
  };
}
