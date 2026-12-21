import { useEffect, useMemo, useState } from 'react';

import { useConnection } from '../api';
import type { ApiClient } from '../api/client';
import type { MemorySearchResult, TaskDetail, TaskListResult } from '../api/types';
import { useStore } from '../state/store';
import { isReference } from '../state/taskRef';
import type { IconName } from '../ui/icons';

/** What could be linked, found by the words typed (#114, D329). */

export interface Match {
  /** The node by its uuid, `task:<uuid>`: what was picked, whatever its number becomes. */
  node: string;
  /** Only to show. */
  shortId: number | null;
  title: string;
  icon: IconName;
}

export interface Matches {
  shown: Match[];
  /** Matches there are beyond the ones shown. */
  more: number;
  /** The sources that did not answer. */
  failed: ('Tasks' | 'Documents')[];
}

const SEARCH_AFTER_MS = 150;
const EACH = 5;

/** One source's matches, and how many it has in all. */
type Part = { rows: Match[]; total: number };

const none: Part = { rows: [], total: 0 };

async function findTasks(client: ApiClient, words: string, self: string): Promise<Part> {
  // Each word quoted, so that none of them reads as a filter term.
  const filter = words
    .replaceAll('"', ' ')
    .split(/\s+/)
    .filter((word) => word !== '')
    .map((word) => `"${word}"`)
    .join(' ');
  if (filter === '') return none;
  const { tasks, total } = await client.request<TaskListResult>('task.list', { filter, limit: EACH + 1 });
  const others = tasks.filter(({ id }) => id !== self);
  return {
    rows: others.slice(0, EACH).map((row) => ({ node: `task:${row.id}`, shortId: row.short_id, title: row.title, icon: 'tasks' })),
    // The task itself is not a match; past the first page there is no telling, and one too many is harmless.
    total: total - (tasks.length - others.length),
  };
}

async function findDocuments(client: ApiClient, words: string): Promise<Part> {
  const { hits, total } = await client.request<MemorySearchResult>('memory.search', { query: words, scope: 'docs', limit: EACH });
  return { rows: hits.map((hit) => ({ node: `memory:${hit.id}`, shortId: null, title: hit.title, icon: 'memory' })), total };
}

/** What matches the words typed; null while it is not known, or when an id was typed instead. */
export function useMatches(task: TaskDetail, text: string, links: boolean): Matches | null {
  const { client, state: connection } = useConnection();
  const { state } = useStore();
  const live = connection.status === 'live';
  const words = text.trim();
  const wanted = live && words.length > 1 && !isReference(words);
  // A new one each time the words or the kind change, also back to earlier ones: an old answer is never shown again.
  const asked = useMemo(() => (wanted ? { words, links } : null), [links, wanted, words]);
  const [found, setFound] = useState<{ asked: object; parts: Part[]; failed: Matches['failed'] } | null>(null);
  const self = task.id;
  useEffect(() => {
    if (asked === null) return;
    let current = true;
    const timer = setTimeout(() => {
      const documents = asked.links && client.supports('memory.search');
      void Promise.allSettled([findTasks(client, asked.words, self), documents ? findDocuments(client, asked.words) : none]).then((answers) => {
        if (!current) return;
        setFound({
          asked,
          parts: answers.map((answer) => (answer.status === 'fulfilled' ? answer.value : none)),
          failed: (['Tasks', 'Documents'] as const).filter((_, at) => answers[at]!.status === 'rejected'),
        });
      });
    }, SEARCH_AFTER_MS);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [asked, client, self]);
  if (asked === null || found?.asked !== asked) return null;
  const named = links ? state.projects.data.filter(({ name }) => name.toLowerCase().includes(words.toLowerCase())) : [];
  const parts = [
    ...found.parts,
    { rows: named.slice(0, EACH).map(({ id, name }): Match => ({ node: `project:${id}`, shortId: null, title: name, icon: 'projects' })), total: named.length },
  ];
  const shown = parts.flatMap(({ rows }) => rows);
  return { shown, more: Math.max(0, parts.reduce((sum, { total }) => sum + total, 0) - shown.length), failed: found.failed };
}
