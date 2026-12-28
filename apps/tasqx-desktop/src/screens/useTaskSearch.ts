import { useConnection } from '../api';
import { useLiveRead } from '../state/useLiveRead';
import { findTasks, isTaskReference } from './findTasks';
import type { FoundTasks } from './findTasks';

const nothing = (words: string): FoundTasks => ({ words, tasks: [], more: false, failed: [] });

export interface TaskSearch {
  /** The answer to what is typed now; null while there is none. */
  found: FoundTasks | null;
  /** What the search has to say for itself, if anything. */
  says: string | null;
  searching: boolean;
}

/**
 * The tasks that match what is being typed. The slot has one search out at a
 * time and keeps only the last words behind it, so typing never piles searches
 * up, and an answer to other words than these is not shown.
 */
export function useTaskSearch(text: string): TaskSearch {
  const typed = text.trim();
  // One letter is in nearly every title.
  const words = typed.length > 1 || isTaskReference(typed) ? typed : '';
  const live = useConnection().state.status === 'live';
  const { data } = useLiveRead('task-search', words, 'page', (client) => (words === '' ? Promise.resolve(nothing('')) : findTasks(client, words)));
  if (words === '') return { found: nothing(''), says: null, searching: false };
  if (!live) return { found: nothing(words), says: 'Tasks can be searched once tasqx is back.', searching: false };
  if (data?.words !== words) return { found: null, says: 'Searching tasks…', searching: true };
  const says = [...data.failed, ...(data.more ? ['Not every match is shown; another word narrows it.'] : [])];
  return { found: data, says: says.length === 0 ? null : says.join(' '), searching: false };
}
