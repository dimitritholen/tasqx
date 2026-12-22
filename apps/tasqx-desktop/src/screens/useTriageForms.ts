import { useRef, useState } from 'react';

import type { TaskDetail } from '../api/types';
import { paneKey } from '../state/paneFields';
import { useStore } from '../state/store';

/** The two forms of a decision on a proposal (#110), and the revision their reader decides on. */

export type TriageForm = 'decline' | 'duplicate';

interface Open {
  form: TriageForm | null;
  /** Opened by a press, not found open. */
  byHand: boolean;
  /** The revision that was read when it was opened. */
  read: number;
}

/**
 * The form that is open: found open where something is still typed in it.
 * Closed, the focus goes back to what opened it. It keeps the revision it was
 * opened on, and what is typed in it keeps that too: a text is about what its
 * writer had read, also when they come back to it.
 */
export function useTriageForms(task: TaskDetail) {
  const { state, store } = useStore();
  const typedIn = (kind: TriageForm) => state.paneText[paneKey(task.id, kind)];
  const [{ form, byHand, read }, set] = useState<Open>(() => {
    const found = (['decline', 'duplicate'] as const).find((kind) => typedIn(kind) !== undefined) ?? null;
    return { form: found, byHand: false, read: (found && typedIn(found)?.rev) ?? task._rev };
  });
  const opener = useRef<HTMLElement | null>(null);
  const close = () => {
    set({ form: null, byHand: false, read: task._rev });
    opener.current?.focus();
  };
  const toggle = (wanted: TriageForm) => {
    if (form === wanted) return close();
    opener.current = document.activeElement as HTMLElement | null;
    // From one form to the other nothing was read again.
    set({ form: wanted, byHand: true, read: typedIn(wanted)?.rev ?? (form === null ? task._rev : read) });
  };
  const readAgain = () => {
    set({ form, byHand, read: task._rev });
    const typed = form === null ? undefined : typedIn(form);
    if (typed !== undefined) store.fields.setText(task.id, typed.kind, { ...typed, rev: task._rev });
  };
  return { form, byHand, close, toggle, reading: { rev: read, changed: form !== null && read !== task._rev, readAgain } };
}
