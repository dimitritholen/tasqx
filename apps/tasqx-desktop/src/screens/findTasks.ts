import type { ApiClient } from '../api/client';
import { ApiError, toApiError } from '../api/envelope';
import { titleFilter, wordsOf } from '../api/filter';
import type { MemoryHit, MemorySearchResult, TaskDetail, TaskListResult } from '../api/types';
import { annotationOwner } from '../state/annotationOwner';
import { splitNodeId } from '../state/nodeId';
import { isReference, taskRef } from '../state/taskRef';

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

/** What `read` finds; nothing when the daemon says that it is not there. */
async function ifThere(read: Promise<FoundTask[]>): Promise<FoundTask[]> {
  try {
    return await read;
  } catch (err) {
    if (err instanceof ApiError && err.code === 'not_found') return [];
    throw err;
  }
}

/** The task with the number or the uuid that was typed. */
async function byNumber(client: ApiClient, words: string): Promise<Part> {
  if (!isTaskReference(words)) return NONE;
  const task = client.request<TaskDetail>('task.get', { ref: taskRef(words), annotations_limit: 1 });
  return { tasks: await ifThere(task.then((detail) => [found(detail)])), more: false };
}

/** The task that a note is on. */
async function withNote(client: ApiClient, { id, snippet }: MemoryHit): Promise<FoundTask[]> {
  const owner = await annotationOwner(client, id);
  if (owner === undefined || owner.short_id === null || owner.status === null) return [];
  return [{ id: splitNodeId(owner.id)[1], shortId: owner.short_id, title: owner.label, project: owner.project, status: owner.status, note: snippet }];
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
 * left out: it has an answer to anything.
 */
async function byNote(client: ApiClient, words: string): Promise<Part> {
  // A word of only punctuation is no word to the index.
  const query = wordsOf(words).filter((word) => /[\p{L}\p{N}]/u.test(word)).map((word) => `"${word.replaceAll('"', '""')}"*`).join(' ');
  if (query === '') return NONE;
  const params = { query, raw: true, mode: 'lexical', scope: 'annotations', limit: NOTES };
  const { hits, total } = await client.request<MemorySearchResult>('memory.search', params);
  const tasks = await Promise.all(hits.map((hit) => ifThere(withNote(client, hit))));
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
