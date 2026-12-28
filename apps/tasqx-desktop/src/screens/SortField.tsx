import { useEffect } from 'react';

import { isRefusedQuery } from '../api/baseline';
import type { ApiClient } from '../api/client';
import type { TaskListResult } from '../api/types';
import { DEFAULT_ROUTE } from '../state/store';
import { useLiveRead } from '../state/useLiveRead';
import { setSort, SORT_KEYS, sortKeyOf } from './route';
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

/** The keys of D386. No capability names them, so whether a daemon has them is only known by asking. */
const NEWER: readonly string[] = ['project', 'status'];

/** What the daemon of a client's connection said to them. */
const answers = new WeakMap<ApiClient, { connection: string; taken: boolean }>();

async function takesNewer(client: ApiClient): Promise<boolean> {
  const { connection } = client;
  const known = answers.get(client);
  if (known?.connection === connection) return known.taken;
  let taken = true;
  try {
    await client.request<TaskListResult>('task.list', { sort: NEWER, limit: 1, fields: ['short_id'] });
  } catch (err) {
    if (!isRefusedQuery(err)) throw err;
    taken = false;
  }
  answers.set(client, { connection, taken });
  return taken;
}

/** The order of the list, each key both ways round: the keys that the daemon takes, and the one in use. */
export function SortField({ sort }: { sort: string }) {
  const { data: taken } = useLiveRead('sort-keys', '', 'page', takesNewer);
  const isNewer = NEWER.includes(sortKeyOf(sort));
  const refused = taken === false && isNewer;
  useEffect(() => {
    // As for a key that this app does not know: an address made with a newer tasqx still opens a list.
    if (refused) setSort(DEFAULT_ROUTE.sort[0]!);
  }, [refused]);
  const keys = SORT_KEYS.filter((key) => taken === true || !NEWER.includes(key) || key === sortKeyOf(sort));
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
