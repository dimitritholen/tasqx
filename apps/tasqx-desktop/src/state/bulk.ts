import type { ApiClient } from '../api/client';
import { ApiError } from '../api/envelope';
import type { TaskListResult } from '../api/types';
import type { Picked } from './selection';
import type { RouteState } from './store';

/** What a selection asks of the daemon (D397): what a filter gives. */

/** `task.list` gives no more rows in one call, and as many revisions still fit in one `task.bulk`. */
export const MOST = 10_000;

const FIELDS = ['id', 'short_id', 'title', '_rev'];

const inWords = (count: number): string => count.toLocaleString('en-US');

/** Everything a filter gives, on all its pages. With `most`, more than that is refused before the rest is read. */
export async function readListed(client: ApiClient, { filter, sort }: Pick<RouteState, 'filter' | 'sort'>, most = Infinity): Promise<Picked[]> {
  const rows: Picked[] = [];
  for (let offset = 0; ; ) {
    const page = await client.request<TaskListResult>('task.list', { filter, sort, fields: FIELDS, limit: MOST, offset });
    if (page.total > most) {
      throw new ApiError('bad_request', `This filter gives ${inWords(page.total)} tasks, and at most ${inWords(most)} can be selected at once. Nothing was selected.`);
    }
    rows.push(...page.tasks);
    if (page.next_offset === null) return rows;
    offset = page.next_offset;
  }
}
