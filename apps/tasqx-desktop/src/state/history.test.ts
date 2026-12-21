import type { EventRow } from '../api/types';
import { taskRow } from '../test/scripted';
import { addDays, burnUp, dailyCounts, medianLead, openTrend, replay, startOfDay } from './history';

/** Local noon, `days` days before 21 Dec 2026: far from midnight in any zone. */
const at = (days: number, hour = 12) => new Date(2026, 11, 21 - days, hour).toISOString();
const NOW = new Date(2026, 11, 21, 18).getTime();
let n = 0;
const ev = (id: string, op: string, days: number, payload: Record<string, unknown> = {}): EventRow => ({
  id: `e${(n += 1)}`,
  entity: 'task',
  entity_id: id,
  op,
  payload,
  ts: at(days),
  actor: null,
});
const row = (id: string, status: string, created: number, completed: number | null = null) =>
  taskRow({ short_id: 1, id, status, created: at(created), completed: completed === null ? null : at(completed) });
const DAYS = (count: number) => Array.from({ length: count }, (_, i) => addDays(startOfDay(NOW), i - count + 1));

/** What one task was at the end of each of the last `count` days. */
function life(task: ReturnType<typeof row>, events: EventRow[], count: number): (string | null)[] {
  const days = replay([task], events, DAYS(count));
  return days.map((day) => day.get(task.id) ?? null);
}

describe('replay', () => {
  it('reads a status back from the event that ended it, and has nothing before the task was made', () => {
    const events = [
      ev('a', 'add', 5, { status: 'pending' }),
      ev('a', 'start', 3, { interval_started: at(3) }),
      ev('a', 'done', 1, { from: 'active' }),
    ];
    expect(life(row('a', 'done', 5, 1), events, 7)).toEqual([null, 'pending', 'pending', 'active', 'active', 'done', 'done']);
  });

  it('reads a status set through task.modify where the engine writes it: at the top level, with the old one in `before`', () => {
    const events = [ev('a', 'modify', 2, { status: 'cancelled', before: { status: 'backlog' } })];
    expect(life(row('a', 'cancelled', 9), events, 4)).toEqual(['backlog', 'cancelled', 'cancelled', 'cancelled']);
  });

  it('a modify that set no status changes nothing', () => {
    const events = [ev('a', 'modify', 1, { title: 'x', before: { title: 'y' } })];
    expect(life(row('a', 'active', 9), events, 3)).toEqual(['active', 'active', 'active']);
  });

  it('an undone completion was done until it was undone', () => {
    const events = [
      ev('a', 'done', 3, { from: 'active' }),
      ev('a', 'undo', 1, { reverted_op: 'done', restored: { status: 'active' } }),
    ];
    expect(life(row('a', 'active', 9), events, 5)).toEqual(['active', 'done', 'done', 'active', 'active']);
  });

  it('a stop, an accept and a reopen say what came before them', () => {
    expect(life(row('a', 'pending', 9), [ev('a', 'stop', 1)], 3)).toEqual(['active', 'pending', 'pending']);
    expect(life(row('a', 'pending', 9), [ev('a', 'accept', 1, { from: 'triage' })], 3)).toEqual(['triage', 'pending', 'pending']);
    expect(life(row('a', 'pending', 9), [ev('a', 'reopen', 1, { from: 'done', to: 'pending' })], 3)).toEqual(['done', 'pending', 'pending']);
  });

  it('orders events by their instant, whatever offset the timestamp was written in', () => {
    const start = { ...ev('a', 'start', 2), ts: '2026-12-19T23:30:00+14:00' };
    const done = { ...ev('a', 'done', 2, { from: 'active' }), ts: '2026-12-19T10:00:00Z' };
    // 23:30+14:00 is 09:30Z, so the start came first though its text sorts last.
    expect(life(row('a', 'done', 9, 2), [done, start], 5)[1]).toBe('pending');
  });

  it('a completed task whose events were never read was open until its completion', () => {
    expect(life(row('a', 'done', 9, 1), [], 3)).toEqual(['pending', 'done', 'done']);
  });
});

describe('burnUp', () => {
  it('counts what was finished since the first day, and the gap to scope is the open work', () => {
    const tasks = [row('old', 'done', 30, 20), row('a', 'done', 9, 1), row('b', 'active', 9), row('c', 'pending', 1), row('x', 'cancelled', 9)];
    const events = [
      ev('a', 'done', 1, { from: 'pending' }),
      ev('b', 'start', 1),
      ev('x', 'cancel', 1, { from: 'pending' }),
      ev('c', 'add', 1, { status: 'pending' }),
    ];
    const days = burnUp(tasks, events, DAYS(3));
    expect(days.map(({ done, active, waiting, scope }) => ({ done, active, waiting, scope }))).toEqual([
      { done: 0, active: 0, waiting: 3, scope: 3 },
      { done: 1, active: 1, waiting: 1, scope: 3 },
      { done: 1, active: 1, waiting: 1, scope: 3 },
    ]);
  });

  it('a proposal in triage is not scope yet (D238)', () => {
    expect(burnUp([row('t', 'triage', 9)], [], DAYS(2)).at(-1)).toMatchObject({ scope: 0 });
  });
});

describe('openTrend', () => {
  it('counts a cancelled task the rows leave out, for as long as it was open', () => {
    const events = [ev('gone', 'cancel', 1, { from: 'pending' })];
    expect(openTrend([row('a', 'pending', 9)], events, DAYS(3))).toEqual([2, 1, 1]);
  });

  it('leaves out an unlisted task that was not cancelled: an archived project is not on the tile either (D215)', () => {
    expect(openTrend([], [ev('hidden', 'add', 1, { status: 'pending' })], DAYS(3))).toEqual([0, 0, 0]);
  });
});

describe('dailyCounts and medianLead', () => {
  it('counts local days, and an instant outside them nowhere', () => {
    expect(dailyCounts([at(0, 1), at(0, 23), at(2, 0), at(3), null], DAYS(3))).toEqual([1, 0, 2]);
  });

  it('takes the middle lead time of what was finished, and none when nothing was', () => {
    const DAY = 86_400_000;
    expect(medianLead([row('a', 'done', 9, 8), row('b', 'done', 9, 6), row('c', 'done', 9, 1)], DAYS(20)[0]!)).toBe(3 * DAY);
    expect(medianLead([row('a', 'done', 9, 8), row('b', 'done', 9, 6)], DAYS(20)[0]!)).toBe(2 * DAY);
    expect(medianLead([row('a', 'pending', 9)], DAYS(20)[0]!)).toBeNull();
  });
});

it('days step by the calendar, so a change of the clock loses none', () => {
  const days = Array.from({ length: 366 }, (_, i) => addDays(new Date(2026, 0, 1).getTime(), i));
  expect(new Set(days.map((day) => new Date(day).toDateString())).size).toBe(366);
  expect(days.every((day) => new Date(day).getHours() === 0)).toBe(true);
});
