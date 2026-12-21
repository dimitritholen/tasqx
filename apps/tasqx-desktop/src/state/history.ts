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

type Change = { at: number; after: string; before: string | null };

/** Each task's status changes, oldest first, by instant: `ts` text does not sort. */
function changesOf(events: EventRow[]): Map<string, Change[]> {
  const byTask = new Map<string, Change[]>();
  for (const event of events) {
    const after = event.entity === 'task' ? statusAfter(event) : null;
    if (after === null) continue;
    const change = { at: Date.parse(event.ts), after, before: event.op === 'add' ? null : statusBefore(event) };
    const own = byTask.get(event.entity_id);
    if (own === undefined) byTask.set(event.entity_id, [change]);
    else own.push(change);
  }
  // `event.list` answers newest first, so reversing keeps two changes of one instant in order.
  for (const own of byTask.values()) own.reverse().sort((a, b) => a.at - b.at);
  return byTask;
}

/**
 * Every task's status at the end of each of `days`. Today has no event past it,
 * so it is the status now, whatever a screen's own clock says: that clock
 * ticks once a minute, and stopping at it left out what was done since. A task
 * that did not exist yet is absent from that day.
 */
export function replay(tasks: PastTask[], events: EventRow[], days: number[]): Map<string, string>[] {
  const changes = changesOf(events);
  const ends = days.map((day) => addDays(day, 1) - 1);
  const out = days.map(() => new Map<string, string>());
  for (const task of tasks) {
    const own = changes.get(task.id) ?? [];
    const created = Date.parse(task.created);
    const completed = task.completed === null ? Number.NaN : Date.parse(task.completed);
    let next = 0;
    ends.forEach((end, at) => {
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
  /** Finished since the first day shown. */
  done: number;
  active: number;
  /** Open and not started: pending or backlog. */
  waiting: number;
  /** done + active + waiting. */
  scope: number;
}

/**
 * The burn-up: what was finished since the first day, under the scope that was
 * there to finish. Counting from the first day keeps the gap, which is the open
 * work, readable in a store with years of finished tasks behind it.
 */
export function burnUp(tasks: PastTask[], events: EventRow[], days: number[]): BurnDay[] {
  if (days.length === 0) return [];
  // The day before is where the count starts, so the first day's own work shows.
  const [start, ...past] = replay(tasks, events, [addDays(days[0]!, -1), ...days]);
  return past.map((day, at) => {
    const count = { day: days[at]!, done: 0, active: 0, waiting: 0, scope: 0 };
    for (const [id, status] of day) {
      if (status === 'done') {
        if (start!.get(id) === 'done') continue;
        count.done += 1;
      } else if (status === 'active') count.active += 1;
      else if (isOpenStatus(status)) count.waiting += 1;
      else continue;
      count.scope += 1;
    }
    return count;
  });
}

/**
 * How many tasks were open at the end of each day, from the open rows and the
 * recently completed ones. A task cancelled since is on neither list, so its
 * events speak for it; any other unlisted task sits in an archived project,
 * which the Open count leaves out too (D215).
 */
export function openTrend(tasks: PastTask[], events: EventRow[], days: number[]): number[] {
  const listed = new Set(tasks.map((task) => task.id));
  const added = new Map(events.filter((event) => event.op === 'add').map((event) => [event.entity_id, event.ts]));
  const dropped: PastTask[] = [];
  for (const [id, own] of changesOf(events)) {
    if (listed.has(id) || own.at(-1)!.after !== 'cancelled') continue;
    dropped.push({ id, status: 'cancelled', created: added.get(id) ?? new Date(0).toISOString(), completed: null });
  }
  return replay([...tasks, ...dropped], events, days).map((day) => [...day.values()].filter(isOpenStatus).length);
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
