import type { EventRow, TaskRow } from '../api/types';

/**
 * What the store looked like on earlier days, for the charts (D328). The
 * daemon keeps no daily counts, so a day is rebuilt the way the CLI's burndown
 * is (D60): from each task's status now, walked back through the events that
 * changed it. Pure, and a day is a local day.
 */

/** The fields a replay reads off a row. */
export type PastTask = Pick<TaskRow, 'id' | 'status' | 'created' | 'completed'>;

export function startOfDay(ms: number): number {
  return new Date(ms).setHours(0, 0, 0, 0);
}

/** By the calendar, not by 24 hours: a day the clock changes on is 23 or 25. */
export function addDays(day: number, days: number): number {
  const date = new Date(day);
  return new Date(date.getFullYear(), date.getMonth(), date.getDate() + days).getTime();
}

/** The last `count` local days, oldest first, today last. */
export function lastDays(now: number, count: number): number[] {
  const today = startOfDay(now);
  return Array.from({ length: count }, (_, at) => addDays(today, at - count + 1));
}

/** A week here is the last seven local days, today included (D328). */
export const WEEK_DAYS = 7;

/** The first moment of the last seven days: the one boundary the tile, its list and the charts share. */
export function weekStart(now: number): number {
  return addDays(startOfDay(now), 1 - WEEK_DAYS);
}

/** `completed.after` takes only later instants, so it asks from the last one before `from`. */
export const completedSince = (from: number): string => `completed.after:${new Date(from - 1000).toISOString().replace('.000Z', '.999999999Z')}`;

/** What was finished in the last seven days, as the filter the tile counts and opens. */
export const doneFilter = (now: number = Date.now()): string => completedSince(weekStart(now));

const text = (value: unknown): string | null => (typeof value === 'string' ? value : null);
const field = (value: unknown, key: string): string | null =>
  typeof value === 'object' && value !== null ? text((value as Record<string, unknown>)[key]) : null;

/** The status each op leaves behind, for the ops that always leave the same one. */
const LEAVES: Record<string, string> = { start: 'active', stop: 'pending', accept: 'pending', reopen: 'pending', done: 'done', cancel: 'cancelled' };

/** The status an event leaves its task in, or null when it sets none. */
export function statusAfter(event: EventRow): string | null {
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

type Change = { at: number; op: string; after: string; before: string | null };

/** Each task's status changes, oldest first, by instant: `ts` text does not sort. */
function changesOf(events: EventRow[]): Map<string, Change[]> {
  const byTask = new Map<string, Change[]>();
  for (const event of events) {
    const after = event.entity === 'task' ? statusAfter(event) : null;
    if (after === null) continue;
    const change = { at: Date.parse(event.ts), op: event.op, after, before: event.op === 'add' ? null : statusBefore(event) };
    const own = byTask.get(event.entity_id);
    if (own === undefined) byTask.set(event.entity_id, [change]);
    else own.push(change);
  }
  // `event.list` answers newest first, so reversing keeps two changes of one instant in order.
  for (const own of byTask.values()) own.reverse().sort((a, b) => a.at - b.at);
  return byTask;
}

/**
 * Every task's status at the end of each of `days`, the last of which is
 * today. Today is not replayed: it is the status now, so it is what the tiles
 * count, also for a task dated by a clock that runs ahead. A task that did not
 * exist yet is absent from that day.
 */
export function replay(tasks: PastTask[], events: EventRow[], days: number[]): Map<string, string>[] {
  return walk(tasks, changesOf(events), days);
}

function walk(tasks: PastTask[], changes: Map<string, Change[]>, days: number[]): Map<string, string>[] {
  const ends = days.map((day) => addDays(day, 1) - 1);
  const out = days.map(() => new Map<string, string>());
  for (const task of tasks) {
    const own = changes.get(task.id) ?? [];
    const created = Date.parse(task.created);
    const completed = task.completed === null ? Number.NaN : Date.parse(task.completed);
    let next = 0;
    ends.forEach((end, at) => {
      if (at === ends.length - 1) {
        out[at]!.set(task.id, task.status);
        return;
      }
      if (created > end) return;
      while (next < own.length && own[next]!.at <= end) next += 1;
      const later = own[next];
      let status = task.status;
      if (later !== undefined) status = later.before ?? own[next - 1]?.after ?? 'pending';
      // Imported without its events: the completion date still says when it was open.
      else if (status === 'done' && completed > end) status = 'pending';
      out[at]!.set(task.id, status);
    });
  }
  return out;
}

/** Neither finished, dropped nor still a proposal (D238). */
export const isOpenStatus = (status: string): boolean => !['done', 'cancelled', 'triage'].includes(status);

export interface BurnDay {
  day: number;
  /** Done at the end of this day, and not already done before the first one. */
  done: number;
  active: number;
  /** Open and not started: pending or backlog. */
  waiting: number;
  /** done + active + waiting. */
  scope: number;
}

/**
 * The burn-up (D328): under the scope, the tasks in it that are done at the end
 * of each day. A task done before the first day is not in scope, unless it was
 * reopened and finished again since: then it is from that completion on. A
 * task is one task however often it was finished, so scope minus done is
 * always the open work, and done goes down when a task is reopened.
 */
export function burnUp(tasks: PastTask[], events: EventRow[], days: number[]): BurnDay[] {
  if (days.length === 0) return [];
  const changes = changesOf(events);
  // The day before is where the count starts, so the first day's own work shows.
  const [start, ...past] = walk(tasks, changes, [addDays(days[0]!, -1), ...days]);
  /** When a task that started out done was finished again; undoing a reopen is no completion. */
  const again = (id: string) => changes.get(id)?.find((change) => change.after === 'done' && change.op !== 'undo' && change.at >= days[0]!)?.at ?? Infinity;
  return past.map((day, at) => {
    const count = { day: days[at]!, done: 0, active: 0, waiting: 0, scope: 0 };
    const end = at === past.length - 1 ? Number.MAX_VALUE : addDays(days[at]!, 1);
    for (const [id, status] of day) {
      if (status === 'done') {
        if (start!.get(id) === 'done' && again(id) >= end) continue;
        count.done += 1;
      } else if (status === 'active') count.active += 1;
      else if (isOpenStatus(status)) count.waiting += 1;
      else continue;
      count.scope += 1;
    }
    return count;
  });
}

/** The tasks a replay cannot vouch for. Nothing is made up for them; the chart says how many they are. */
export interface Account {
  /** Made, finished or started without the event that says so, left by their last event in another status, or gone. */
  unexplained: number;
  /** Imported, without a change in these days: whether their history came along cannot be told from here. */
  imported: number;
}

/** `all`: every task the daemon has, to find the ones the log has changes of and it has not. */
export function accountFor(tasks: TaskRow[], events: EventRow[], first: number, all?: PastTask[]): Account {
  const changes = changesOf(events);
  const ops = (op: string) => new Set(events.filter((event) => event.entity === 'task' && event.op === op).map((event) => event.entity_id));
  const [added, brought] = [ops('add'), ops('import')];
  const inRange = (instant: string | null) => instant !== null && Date.parse(instant) >= first;
  const account = { unexplained: 0, imported: 0 };
  for (const task of tasks) {
    const own = changes.get(task.id);
    if (own === undefined && brought.has(task.id)) {
      // Finished before these days, by its own date: it is in none of them.
      if (task.status !== 'done' || inRange(task.completed)) account.imported += 1;
    } else if (
      (inRange(task.created) && !added.has(task.id)) ||
      (inRange(task.completed) && !own?.some((change) => change.after === 'done')) ||
      (own === undefined ? task.status === 'active' && inRange(task.active_since) : own.at(-1)!.after !== task.status)
    )
      account.unexplained += 1;
  }
  if (all !== undefined) {
    const there = new Set(all.map((task) => task.id));
    // The events start a day early: a task that was over by then has no part in these days.
    const matters = (own: Change[]) => own.at(-1)!.at >= first || isOpenStatus(own.at(-1)!.after);
    account.unexplained += [...changes].filter(([id, own]) => !there.has(id) && matters(own)).length;
  }
  return account;
}

/** How many of `instants` fall on each of `days`. */
export function dailyCounts(instants: (string | null)[], days: number[]): number[] {
  const at = new Map(days.map((day, index) => [day, index]));
  const counts = days.map(() => 0);
  for (const instant of instants) {
    const index = instant === null ? undefined : at.get(startOfDay(Date.parse(instant)));
    if (index !== undefined) counts[index]! += 1;
  }
  return counts;
}

/** The middle time from created to completed, in ms, of what was completed since `from`. */
export function medianLead(tasks: PastTask[], from: number): number | null {
  const leads = tasks
    .filter((task) => task.completed !== null && Date.parse(task.completed) >= from)
    .map((task) => Date.parse(task.completed!) - Date.parse(task.created))
    .sort((a, b) => a - b);
  if (leads.length === 0) return null;
  const mid = leads.length >> 1;
  return leads.length % 2 === 1 ? leads[mid]! : (leads[mid - 1]! + leads[mid]!) / 2;
}
