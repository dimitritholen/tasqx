import { useCallback, useRef, useState } from 'react';

import { useConnection } from '../api';
import type { ApiClient } from '../api/client';
import { toApiError } from '../api/envelope';
import type { TaskListResult } from '../api/types';
import { usePane } from '../shell/pane';
import type { Created } from '../state/openTask';
import { useStore } from '../state/store';
import { NEW_TASK } from './NewTaskForm';
import type { NewTaskFormProps } from './NewTaskForm';
import { NO_PREFILL, prefillOf } from './route';

/** A new task that `filter` hides, or of which that could not be found out. */
export interface Unseen {
  task: Created;
  filter: string;
  /** Why it is not known. */
  unknown?: string;
}

/** More than are made between one task and the read after it. */
const NEWEST = 20;

/**
 * Whether the filter hides a task that was just made. The daemon applies the
 * filter, and the task may be on another page: so it is looked for among the
 * newest that match, not among the rows in view.
 */
async function findUnseen(client: ApiClient, task: Created, filter: string): Promise<Unseen | null> {
  try {
    const { tasks } = await client.request<TaskListResult>('task.list', { filter, sort: ['-created'], limit: NEWEST, fields: ['short_id'] });
    return tasks.some(({ short_id }) => short_id === task.short_id) ? null : { task, filter };
  } catch (err) {
    return { task, filter, unknown: toApiError(err).message };
  }
}

/** The New task form of a list under `filter`: opening it or going back to it, and what became of its task. */
export function useNewTaskForm(filter: string) {
  const { store } = useStore();
  const { client } = useConnection();
  const pane = usePane();
  const [creating, setCreating] = useState(() => store.fields.hasForm(NEW_TASK));
  const [prefill, setPrefill] = useState(NO_PREFILL);
  const [unseen, setUnseen] = useState<Unseen | null>(null);
  const title = useRef<HTMLInputElement>(null);

  const start = useCallback(() => {
    // What is typed already was typed for the project the form names.
    if (!store.fields.hasForm(NEW_TASK)) setPrefill(prefillOf(filter));
    setCreating(true);
    // Open already, it takes the cursor back; a form that opens now takes it itself.
    title.current?.focus();
  }, [filter, store]);

  const form: NewTaskFormProps = {
    prefill,
    title,
    onClose: (made) => {
      setCreating(false);
      // A new task opens where it can be read and edited.
      if (made) pane.open(null);
    },
    onCreated: (task) => {
      setUnseen(null);
      // The filter may have moved while the write was out.
      void findUnseen(client, task, store.getRoute().filter).then(setUnseen);
    },
  };
  const isShown = unseen?.filter === filter;
  return { start, creating, form, news: { unseen: isShown ? unseen : null, onDismiss: () => setUnseen(null) } };
}
