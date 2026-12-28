import type { ApiClient } from '../api/client';
import type { ApiError } from '../api/envelope';
import type { GraphQueryResult, MemorySearchResult, Project, TaskDetail, TaskListResult } from '../api/types';
import type { Match } from '../state/paneFields';
import { taskRef } from '../state/taskRef';

/** Finding what a task can be tied to, or an annotation moved to, from what was typed (#114, D329). */

export interface Matches {
  shown: Match[];
  /** Matches there are beyond the ones shown. */
  more: number;
  /** The sources that did not answer. */
  failed: ('Tasks' | 'Documents')[];
  /** An id was typed, and this is what it names: there is nothing to pick from. */
  exact: boolean;
  /** Why an id that was typed names nothing. */
  error: ApiError | null;
}

const EACH = 5;

/** One source's matches, and how many it has in all. */
type Part = { rows: Match[]; total: number };

const none: Part = { rows: [], total: 0 };

/** The words of a search, without the quotes that would end the ones put round them. */
export const wordsOf = (text: string): string[] => text.replaceAll('"', ' ').split(/\s+/).filter((word) => word !== '');

/** The tasks with each of the words in their title: quoted, so that none of them reads as a filter term. */
export const titleFilter = (text: string): string => wordsOf(text).map((word) => `"${word}"`).join(' ');

async function findTasks(client: ApiClient, words: string, self: string): Promise<Part> {
  const filter = titleFilter(words);
  if (filter === '') return none;
  const { tasks, total } = await client.request<TaskListResult>('task.list', { filter, limit: EACH + 1 });
  const others = tasks.filter(({ id }) => id !== self);
  return {
    rows: others.slice(0, EACH).map((row) => ({ node: `task:${row.id}`, shortId: row.short_id, title: row.title, type: 'task' })),
    // The task itself is not a match; past the first page there is no telling, and one too many is harmless.
    total: total - (tasks.length - others.length),
  };
}

async function findDocuments(client: ApiClient, words: string): Promise<Part> {
  const { hits, total } = await client.request<MemorySearchResult>('memory.search', { query: words, scope: 'docs', limit: EACH });
  return { rows: hits.map((hit) => ({ node: `memory:${hit.id}`, shortId: null, title: hit.title, type: 'memory' })), total };
}

/** What matches the words, the tasks first; a source that fails is named and does not hide the other. */
export async function search(client: ApiClient, words: string, links: boolean, self: string): Promise<Matches> {
  const documents = links && client.supports('memory.search');
  const answers = await Promise.allSettled([findTasks(client, words, self), documents ? findDocuments(client, words) : none]);
  const parts = answers.map((answer) => (answer.status === 'fulfilled' ? answer.value : none));
  const failed = (['Tasks', 'Documents'] as const).filter((_, at) => answers[at]!.status === 'rejected');
  const shown = parts.flatMap(({ rows }) => rows);
  const total = parts.reduce((sum, part) => sum + part.total, 0);
  return { shown, more: Math.max(0, total - shown.length), failed, exact: false, error: null };
}

/** The projects are loaded already, so these need no read. */
export function withProjects(found: Matches, projects: Project[], words: string): Matches {
  const named = projects.filter(({ name }) => name.toLowerCase().includes(words.toLowerCase()));
  const rows = named.slice(0, EACH).map(({ id, name }): Match => ({ node: `project:${id}`, shortId: null, title: name, type: 'project' }));
  return { ...found, shown: [...found.shown, ...rows], more: found.more + named.length - rows.length };
}

/** The one thing an id names now. Throws the daemon's words when that is nothing. */
export async function lookUp(client: ApiClient, text: string, links: boolean): Promise<Match> {
  const ref = taskRef(text.replace(/^task:/i, ''));
  if (typeof ref === 'number' || !links || /^task:/i.test(text)) {
    const task = await client.request<TaskDetail>('task.get', { ref, annotations_limit: 1 });
    return { node: `task:${task.id}`, shortId: task.short_id, title: task.title, type: 'task' };
  }
  const { root, nodes } = await client.request<GraphQueryResult>('graph.query', { root: ref, depth: 0 });
  const node = nodes.find(({ id }) => id === root)!;
  return { node: node.id, shortId: node.short_id, title: node.label, type: node.type };
}
