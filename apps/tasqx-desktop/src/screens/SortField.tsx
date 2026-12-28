import { useEffect } from 'react';

import { isRefusedQuery } from '../api/baseline';
import type { ApiClient } from '../api/client';
import type { TaskListResult } from '../api/types';
import { correctQuery, currentRoute } from '../shell/router';
import { useLiveRead } from '../state/useLiveRead';
import { NEWER_SORT_KEYS, setSort, SORT_KEYS, sortKeyOf } from './route';
import type { SortKey } from './route';

const LABELS: Record<SortKey, string> = {
  urgency: 'Urgency',
  short_id: 'ID',
  priority: 'Priority',
  due: 'Due',
  created: 'Created',
  modified: 'Modified',
  title: 'Title',
  tokens: 'Tokens',
  project: 'Project',
  status: 'Status',
};

/** What the daemon of a client's connection said to `NEWER_SORT_KEYS`. */
const answers = new WeakMap<ApiClient, { connection: string; taken: boolean }>();

async function takesNewer(client: ApiClient): Promise<boolean> {
  const { connection } = client;
  const known = answers.get(client);
  if (known?.connection === connection) return known.taken;
  let taken = true;
  try {
    await client.request<TaskListResult>('task.list', { sort: NEWER_SORT_KEYS, limit: 1, fields: ['short_id'] });
  } catch (err) {
    if (!isRefusedQuery(err)) throw err;
    taken = false;
  }
  answers.set(client, { connection, taken });
  return taken;
}

/** The order of the list, each key both ways round: the keys that the daemon takes, and the one in use. */
export function SortField({ sort }: { sort: string }) {
  const { data: taken, fresh } = useLiveRead('sort-keys', '', 'page', takesNewer);
  // Not on what the daemon of an earlier connection said.
  const refused = fresh && taken === false && NEWER_SORT_KEYS.includes(sortKeyOf(sort));
  useEffect(() => {
    // As for a key that this app does not know: an address made with a newer tasqx still opens a list.
    if (refused && currentRoute().query['sort'] === sort) correctQuery({ sort: null });
  }, [refused, sort]);
  const keys = SORT_KEYS.filter((key) => taken === true || !NEWER_SORT_KEYS.includes(key) || key === sortKeyOf(sort));
  return (
    <label className="sort-field">
      <span className="sort-label">Sort</span>
      <select aria-label="Sort" value={sort} onChange={(event) => setSort(event.target.value)}>
        {keys.flatMap((key) => [
          <option value={key} key={key}>{`${LABELS[key]} ↑`}</option>,
          <option value={`-${key}`} key={`-${key}`}>{`${LABELS[key]} ↓`}</option>,
        ])}
      </select>
    </label>
  );
}
