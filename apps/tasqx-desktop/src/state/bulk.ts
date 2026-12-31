import type { ApiClient } from '../api/client';
import { ApiError, toApiError } from '../api/envelope';
import { endless, readAllTasks, TASK_PAGE } from './allTasks';
import type { BulkChange } from './bulkChange';
import type { Picked } from './selection';
import type { RouteState } from './store';

/** What a selection asks of the daemon (D397): what a filter gives, and one change on several tasks. */

/** As many as `task.list` gives in one call, and their revisions still fit in one `task.bulk`. */
export const MOST = TASK_PAGE;

const FIELDS = ['id', 'short_id', 'title', 'tags', '_rev'];

const inWords = (count: number): string => count.toLocaleString('en-US');

/** Everything a filter gives, on all its pages. With `most`, more than that is refused before the rest is read. */
export function readListed(client: ApiClient, { filter, sort }: Pick<RouteState, 'filter' | 'sort'>, most = Infinity): Promise<Picked[]> {
  return readAllTasks(client, { filter, sort, fields: FIELDS }, (page, offset) => {
    if (endless(page, offset)) throw new ApiError('internal', 'The list could not be read to its end: the daemon gives the same page again.');
    if (page.total > most) {
      throw new ApiError('bad_request', `This filter gives ${inWords(page.total)} tasks, and at most ${inWords(most)} can be selected at once. Nothing was selected.`);
    }
  });
}

const UUID = /^[\da-f]{8}(-[\da-f]{4}){3}-[\da-f]{12}$/i;

/**
 * The changes on exactly these tasks, each at the revision that was read. By
 * the id, but one from an import can read as the number of another task.
 */
export const bulkParams = (changes: BulkChange[], rows: Picked[]) => ({
  tasks: rows.map(({ id, short_id: shortId, _rev }) => ({ ref: UUID.test(id) ? id : shortId, expected_rev: _rev })),
  changes,
});

interface RefusedTask {
  /** Null for one that was removed. */
  short_id: number | null;
  code: string;
  message: string;
  data: { claimed_by?: string; current?: number; id?: string; short_id?: number } | null;
}

/** Why some tasks refuse: each reason once, with its tasks. */
export interface Reason {
  why: string;
  tasks: Picked[];
}

const CHANGED = 'changed just now';

/** How often a task may change between the read and the check after it. */
const TRIES = 3;

/** The reason of the core, without the flags and the commands of a terminal. */
function reasonOf({ short_id: shortId, message, data }: RefusedTask): string {
  if (shortId === null) return 'no longer there';
  if (data?.claimed_by !== undefined) return `${data.claimed_by} is working on it`;
  if (data?.current !== undefined) return CHANGED;
  return message.replace(/; (force:true|accept it first) .*$| \(only .*$/s, '').replace(/^cannot \w+ #\d+: /, '');
}

/** What the daemon has against a change of `rows`, or null where `err` is no such refusal. */
export function reasonsOf(err: unknown, rows: Picked[]): Reason[] | null {
  const refused = (toApiError(err).data?.['data'] as { refused?: RefusedTask[] } | null | undefined)?.refused;
  if (refused === undefined) return null;
  // A date that cannot be read is wrong with the change: each task says it, and none is to blame.
  const unread = refused.find(({ message }) => /^(could not parse date|date out of range): /.test(message));
  if (unread !== undefined) throw new ApiError('bad_request', unread.message);
  const named = new Map<number | string | undefined, Picked>(rows.flatMap((row) => [[row.short_id, row], [row.id, row]]));
  const reasons = new Map<string, Picked[]>();
  for (const each of refused) {
    const why = reasonOf(each);
    const tasks = reasons.get(why) ?? [];
    const task = named.get(each.short_id ?? each.data?.id ?? each.data?.short_id);
    if (task !== undefined) tasks.push(task);
    reasons.set(why, tasks);
  }
  return [...reasons].map(([why, tasks]) => ({ why, tasks }));
}

interface Tried {
  /** With the date it comes to: the yes can be of another day than the question. */
  changes: BulkChange[];
  reasons: Reason[];
}

/** What a bulk answers: for each task, what each change set. */
interface BulkResult {
  tasks: { results: { set?: Record<string, string | null> }[] }[];
}

const withDate = (changes: BulkChange[], { tasks: [task] }: BulkResult): BulkChange[] =>
  changes.map((change, at) => {
    const { set } = change.params;
    return set?.['due'] == null ? change : { ...change, params: { set: { ...set, due: task!.results[at]!.set!['due']! } } };
  });

async function check(client: ApiClient, changes: BulkChange[], rows: Picked[]): Promise<Tried> {
  try {
    const result = await client.request<BulkResult>('task.bulk', { ...bulkParams(changes, rows), dry_run: true });
    return { changes: withDate(changes, result), reasons: [] };
  } catch (err) {
    const reasons = reasonsOf(err, rows);
    if (reasons === null) throw err;
    return { changes, reasons };
  }
}

/** Try the change without keeping it, on the tasks as `read` has them. Nobody saw them yet, so one that changed since is read again. */
export async function tryBulk(client: ApiClient, changes: BulkChange[], read: () => Promise<Picked[]>): Promise<Tried & { rows: Picked[] }> {
  for (let left = TRIES - 1; ; left -= 1) {
    const rows = await read();
    // One task is not for a bulk: it is the open one then.
    const tried = rows.length < 2 ? { changes, reasons: [] } : await check(client, changes, rows);
    if (left === 0 || !tried.reasons.some(({ why }) => why === CHANGED)) return { rows, ...tried };
  }
}
