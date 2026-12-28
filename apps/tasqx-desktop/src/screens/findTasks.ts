import type { ApiClient } from '../api/client';
import { ApiError, toApiError } from '../api/envelope';
import type { MemorySearchResult, TaskDetail, TaskListResult } from '../api/types';
import { parseTaskRef } from '../state/memory';
import { isReference, taskRef } from '../state/taskRef';
import { titleFilter, wordsOf } from './findMatches';

/** Finding a task from anywhere: by its number, by its title and by its notes (D388). */

export interface FoundTask {
  id: string;
  shortId: number;
  title: string;
  project: string | null;
  status: string;
  /** The part of a note that matched, for a task that its note found. */
  note?: string;
}

export interface FoundTasks {
  /** What was searched for: an answer is only shown under the words it is to. */
  words: string;
  tasks: FoundTask[];
  /** There are matches beyond these. */
  more: boolean;
  /** What could not be searched, and what the daemon said. */
  failed: string[];
}

type Part = Pick<FoundTasks, 'tasks' | 'more'>;

const NONE: Part = { tasks: [], more: false };
const TITLES = 8;
const NOTES = 5;

const found = ({ id, short_id, title, project, status }: Omit<FoundTask, 'shortId'> & { short_id: number }): FoundTask => ({ id, shortId: short_id, title, project, status });

/** The task with this number or uuid, or null when there is none. */
async function byReference(client: ApiClient, ref: number | string): Promise<FoundTask | null> {
  try {
    return found(await client.request<TaskDetail>('task.get', { ref, annotations_limit: 1 }));
  } catch (err) {
    if (err instanceof ApiError && err.code === 'not_found') return null;
    throw err;
  }
}

async function byNumber(client: ApiClient, words: string): Promise<Part> {
  if (!isTaskReference(words)) return NONE;
  const task = await byReference(client, taskRef(words));
  return task === null ? NONE : { tasks: [task], more: false };
}

async function byTitle(client: ApiClient, words: string): Promise<Part> {
  const filter = titleFilter(words);
  if (filter === '') return NONE;
  const fields = ['id', 'short_id', 'title', 'project', 'status'];
  const { tasks, total } = await client.request<TaskListResult>('task.list', { filter, fields, limit: TITLES });
  return { tasks: tasks.map(found), more: total > tasks.length };
}

/**
 * The tasks with every word in one note, the last letters of a word still to come. Search by meaning is
 * left out: it has an answer to anything. A hit has only the number of its task, so that is asked for the rest.
 */
async function byNote(client: ApiClient, words: string): Promise<Part> {
  // A word of only punctuation is no word to the index.
  const query = wordsOf(words).filter((word) => /[\p{L}\p{N}]/u.test(word)).map((word) => `"${word}"*`).join(' ');
  if (query === '') return NONE;
  const params = { query, raw: true, mode: 'lexical', scope: 'annotations', limit: NOTES };
  const { hits, total } = await client.request<MemorySearchResult>('memory.search', params);
  const tasks = await Promise.all(
    hits.map(async ({ source, snippet }): Promise<FoundTask[]> => {
      const shortId = parseTaskRef(source);
      const task = shortId === null ? null : await byReference(client, shortId);
      return task === null ? [] : [{ ...task, note: snippet }];
    }),
  );
  return { tasks: tasks.flat(), more: total > hits.length };
}

/** A number or a uuid; the other references that can be typed name something else than a task. */
export const isTaskReference = (words: string): boolean => isReference(words) && !words.includes(':');

const SOURCES = [
  { name: 'Numbers', find: byNumber },
  { name: 'Titles', find: byTitle },
  { name: 'Notes', find: byNote },
];

/** What matches the words, each task once; a source that fails is named and does not hide the others. */
export async function findTasks(client: ApiClient, words: string): Promise<FoundTasks> {
  const tasks = new Map<string, FoundTask>();
  const failed: string[] = [];
  let more = false;
  const answers = await Promise.allSettled(SOURCES.map(({ find }) => find(client, words)));
  answers.forEach((answer, at) => {
    if (answer.status === 'rejected') return void failed.push(`${SOURCES[at]!.name} could not be searched: ${toApiError(answer.reason).message}`);
    more ||= answer.value.more;
    for (const task of answer.value.tasks) if (!tasks.has(task.id)) tasks.set(task.id, task);
  });
  return { words, tasks: [...tasks.values()], more, failed };
}
