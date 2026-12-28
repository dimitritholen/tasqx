import { useCallback, useRef, useState } from 'react';

import { useConnection } from '../api';
import type { ApiClient } from '../api/client';
import { toApiError } from '../api/envelope';
import { withTitle } from '../api/filter';
import type { TaskListResult } from '../api/types';
import { usePane } from '../shell/pane';
import type { Created } from '../state/openTask';
import { useStore } from '../state/store';
import type { RouteState } from '../state/store';
import { isPageBehind } from './AppliesLater';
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

/**
 * Whether the filter hides a task that was just made. The daemon applies the
 * filter, and the task may be on another page of the list. A filter cannot name
 * one task, so it is looked for by its title, to the last task that has it.
 */
async function findUnseen(client: ApiClient, task: Created, filter: string): Promise<Unseen | null> {
  const ask = { filter: withTitle(filter, task.title), sort: ['created'], fields: ['id'] };
  try {
    for (let offset: number | null = 0; offset !== null; ) {
      const page: TaskListResult = await client.request<TaskListResult>('task.list', { ...ask, offset });
      if (page.tasks.some(({ id }) => id === task.id)) return null;
      offset = page.next_offset;
    }
    return { task, filter };
  } catch (err) {
    return { task, filter, unknown: toApiError(err).message };
  }
}

/** The New task form of the list that `target` asks for: opening it or going back to it, and what became of its task. */
export function useNewTaskForm(target: RouteState) {
  const { filter } = target;
  const { state, store } = useStore();
  const { client } = useConnection();
  const pane = usePane();
  const [creating, setCreating] = useState(() => store.fields.hasForm(NEW_TASK));
  const [prefill, setPrefill] = useState(NO_PREFILL);
  const [unseen, setUnseen] = useState<Unseen | null>(null);
  const title = useRef<HTMLInputElement>(null);
  const newest = useRef<string | null>(null);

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
      newest.current = task.id;
      setUnseen(null);
      // The filter may have moved while the write was out.
      void findUnseen(client, task, store.getRoute().filter).then((found) => {
        // The notice is of the newest task: a late answer about an older one says nothing of it.
        if (newest.current === task.id) setUnseen(found);
      });
    },
  };
  const isOfList = unseen?.filter === filter;
  // An edit brought it into the list. The rows of another filter, still there while this one is read, say nothing of it.
  if (isOfList && !isPageBehind(store, target) && state.tasks.data.some(({ id }) => id === unseen.task.id)) setUnseen(null);
  return { start, creating, form, news: { unseen: isOfList ? unseen : null, onDismiss: () => setUnseen(null) } };
}
