import type { EventRow, TaskRow } from '../api/types';
import { addDays, startOfDay } from './days';
import { isOpen } from './open';

/**
 * What the store looked like on earlier days, for the charts (D328). The
 * daemon keeps no daily counts, so a day is rebuilt the way the CLI's burndown
 * is (D60): from each task's status now, walked back through the events that
 * changed it. Pure, and a day is a local day.
 */

/** The fields that say what a task was on an earlier day. */
type PastTask = Pick<TaskRow, 'id' | 'status' | 'created' | 'completed' | 'active_since'>;

const text = (value: unknown): string | null => (typeof value === 'string' ? value : null);
const field = (value: unknown, key: string): string | null =>
  typeof value === 'object' && value !== null ? text((value as Record<string, unknown>)[key]) : null;

/** The status each op leaves behind, for the ops that always leave the same one. */
const LEAVES: Record<string, string> = { start: 'active', stop: 'pending', accept: 'pending', reopen: 'pending', done: 'done', cancel: 'cancelled' };

/** The status an event leaves its task in, or null when it sets none. */
function statusAfter(event: EventRow): string | null {
  const payload = event.payload ?? {};
  if (event.op === 'add') return text(payload['status']) ?? 'pending';
  // D238: a reopened proposal goes back to triage, and the event says so.
  if (event.op === 'reopen') return text(payload['to']) ?? 'pending';
  if (event.op === 'modify') return text(payload['status']);
  if (event.op === 'undo') return field(payload['restored'], 'status');
  return LEAVES[event.op] ?? null;
}

/** The status it found the task in, where the event says or implies one. */
function statusBefore(event: EventRow): string | null {
  const payload = event.payload ?? {};
  if (event.op === 'stop') return 'active';
  if (event.op === 'modify') return field(payload['before'], 'status');
  if (event.op === 'undo') return LEAVES[text(payload['reverted_op']) ?? ''] ?? null;
  return text(payload['from']);
}

/** `reverts`: an undo, which finishes nothing again. */
type Change = { at: number; reverts: boolean; after: string; before: string | null };

/** Each task's status changes, oldest first, by instant: `ts` text does not sort. */
function changesOf(events: EventRow[]): Map<string, Change[]> {
  const byTask = new Map<string, Change[]>();
  for (const event of events) {
    const after = event.entity === 'task' ? statusAfter(event) : null;
    if (after === null) continue;
    const change = { at: Date.parse(event.ts), reverts: event.op === 'undo', after, before: event.op === 'add' ? null : statusBefore(event) };
    const own = byTask.get(event.entity_id);
    if (own === undefined) byTask.set(event.entity_id, [change]);
    else own.push(change);
  }
  // `event.list` answers newest first, so reversing keeps two changes of one instant in order.
  for (const own of byTask.values()) own.reverse().sort((a, b) => a.at - b.at);
  return byTask;
}

export interface BurnDay {
  day: number;
  /** Done at the end of this day, and not already done before the first one. */
  done: number;
  active: number;
  /** Open, and no timer on it: never started, or stopped again. */
  notRunning: number;
  /** done + active + notRunning. */
  scope: number;
}

export interface Burn {
  days: BurnDay[];
  /** Tasks the log does not account for in these days: they are drawn from their dates. */
  unlogged: number;
  /** Tasks the log has changes of and the daemon no longer has: they cannot be drawn. */
  removed: number;
}

/** Which part of a day a status is counted in; none for a proposal and a cancelled task. */
function partOf(status: string | null): 'done' | 'active' | 'notRunning' | undefined {
  if (status === 'done' || status === 'active') return status;
  return status !== null && isOpen({ status }) ? 'notRunning' : undefined;
}

/**
 * The burn-up (D328): under the scope, the tasks in it that are done at the end
 * of each of `days`, the last of which is today. A task done before the first
 * day is not in scope, unless it was reopened and finished again since: then it
 * is from that completion on. A task is one task however often it was finished,
 * so scope minus done is always the open work, and done goes down when a task
 * is reopened.
 */
export function burnUp(tasks: PastTask[], events: EventRow[], days: number[]): Burn {
  const from = days[0]!;
  // The end of the day before, where the count starts, and of each day.
  const ends = [from, ...days.map((day) => addDays(day, 1))].map((next) => next - 1);
  const changes = changesOf(events);
  const imported = new Set(events.filter((event) => event.op === 'import').map((event) => event.entity_id));
  const burn: Burn = { days: days.map((day) => ({ day, done: 0, active: 0, notRunning: 0, scope: 0 })), unlogged: 0, removed: 0 };
  for (const task of tasks) {
    const own = changes.get(task.id) ?? [];
    changes.delete(task.id);
    const logged = isLogged(task, own, from, imported.has(task.id));
    if (!logged) burn.unlogged += 1;
    count(burn.days, logged ? loggedLife(task, own, ends) : datedLife(task, ends), own.find((change) => change.after === 'done' && !change.reverts && change.at >= from)?.at);
  }
  burn.removed = changes.size;
  return burn;
}

/** Add one task's life to the days. `again`: when it was finished in these days. */
function count(days: BurnDay[], [start, ...life]: (string | null)[], again = Number.POSITIVE_INFINITY): void {
  life.forEach((status, at) => {
    const kind = partOf(status);
    const last = at === days.length - 1;
    const old = kind === 'done' && start === 'done' && again >= (last ? Number.POSITIVE_INFINITY : days[at + 1]!.day);
    if (kind === undefined || old) return;
    days[at]![kind] += 1;
    days[at]!.scope += 1;
  });
}

/** Whether the events tell what the task was on every day since `from`: they end in its status now, or nothing says it changed. */
function isLogged(task: PastTask, own: Change[], from: number, imported: boolean): boolean {
  if (own.length > 0) return own.at(-1)!.after === task.status;
  const since = (instant: string | null) => instant !== null && Date.parse(instant) >= from;
  if (task.status === 'done' && !since(task.completed)) return true;
  return !imported && !since(task.created) && !since(task.completed) && !(task.status === 'active' && since(task.active_since));
}

/**
 * The status at each of `ends`, walked back through the changes. The last is
 * today, which is the status now: what the tiles count, also for a task dated
 * by a clock that runs ahead. Null where the task did not exist yet.
 */
function loggedLife(task: PastTask, own: Change[], ends: number[]): (string | null)[] {
  return ends.map((end, at) => {
    if (at === ends.length - 1) return task.status;
    if (Date.parse(task.created) > end) return null;
    const next = own.findIndex((change) => change.at > end);
    return next < 0 ? task.status : (own[next]!.before ?? own[next - 1]?.after ?? 'pending');
  });
}

/** The same from its dates alone: open from the day it was made, done from the day it was finished. */
function datedLife(task: PastTask, ends: number[]): (string | null)[] {
  return ends.map((end, at) => {
    if (at === ends.length - 1 || partOf(task.status) === undefined) return task.status;
    if (Date.parse(task.created) > end) return null;
    return task.completed !== null && Date.parse(task.completed) <= end ? 'done' : 'pending';
  });
}

type Finished = Pick<TaskRow, 'completed' | 'created'>;

/**
 * What was finished by `now`, and only while it is: a reopened task has no
 * `completed`. One dated later, by a clock that runs ahead, is not finished yet
 * (D328). Every figure and plot of finished work counts from here.
 */
const finishedBy = (tasks: Finished[], now: number) =>
  tasks.flatMap(({ created, completed }) => {
    const at = completed === null ? Number.NaN : Date.parse(completed);
    return at <= now ? [{ at, lead: at - Date.parse(created) }] : [];
  });

/** How many tasks were finished on each of `days`, up to `now`. */
export function donePerDay(tasks: Finished[], days: number[], now: number): number[] {
  const counts = new Map(days.map((day) => [day, 0]));
  for (const { at } of finishedBy(tasks, now)) {
    const day = startOfDay(at);
    const count = counts.get(day);
    if (count !== undefined) counts.set(day, count + 1);
  }
  return [...counts.values()];
}

/** The middle time from created to completed, in ms, of what was finished on `days`, up to `now`. */
export function medianLead(tasks: Finished[], days: number[], now: number): number | null {
  const [from, to] = [days[0]!, addDays(days.at(-1)!, 1)];
  const leads = finishedBy(tasks, now)
    .filter(({ at }) => at >= from && at < to)
    .map(({ lead }) => lead)
    .sort((a, b) => a - b);
  if (leads.length === 0) return null;
  const mid = leads.length >> 1;
  return leads.length % 2 === 1 ? leads[mid]! : (leads[mid - 1]! + leads[mid]!) / 2;
}

export const sum = (counts: number[]): number => counts.reduce((total, n) => total + n, 0);
