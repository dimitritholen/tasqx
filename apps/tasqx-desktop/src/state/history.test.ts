import type { EventRow, TaskRow } from '../api/types';
import { taskRow } from '../test/scripted';
import { addDays, doneFilter, firstDay, startOfDay } from './days';
import { burnUp, donePerDay, medianLead } from './history';

/** Local noon, `days` days before 21 Dec 2026: far from midnight in any zone. */
const at = (days: number, hour = 12) => new Date(2026, 11, 21 - days, hour).toISOString();
const NOW = new Date(2026, 11, 21, 18).getTime();
let n = 0;
/** What the daemon says an event found its task as and left it as (D369); none for one that changed no status. */
type Left = [before: string | null, after: string];
const ev = (id: string, op: string, days: number, [before, after]: Left | [] = []): EventRow => ({
  id: `e${(n += 1)}`,
  entity: 'task',
  entity_id: id,
  op,
  payload: {},
  ts: at(days),
  actor: null,
  status_before: before ?? null,
  status_after: after ?? null,
});
const row = (id: string, status: string, created: number, completed: number | null = null) =>
  taskRow({ short_id: 1, id, status, created: at(created), completed: completed === null ? null : at(completed) });
const DAYS = (count: number) => Array.from({ length: count }, (_, i) => addDays(startOfDay(NOW), i - count + 1));

/** What one task was at the end of each of the last `count` days: null when it was not in the count. */
function life(task: ReturnType<typeof row>, events: EventRow[], count: number): (string | null)[] {
  return burnUp([task], events, DAYS(count)).days.map((day) => (day.done ? 'done' : day.active ? 'active' : day.notRunning ? 'open' : null));
}

describe('a task on earlier days', () => {
  it('is read back from the events that changed it, and is not there before it was made', () => {
    const events = [
      ev('a', 'add', 5, [null, 'pending']),
      ev('a', 'start', 3, [null, 'active']),
      ev('a', 'done', 1, ['active', 'done']),
    ];
    expect(life(row('a', 'done', 5, 1), events, 7)).toEqual([null, 'open', 'open', 'active', 'active', 'done', 'done']);
  });

  it('reads a status that was set as any other change of it', () => {
    const events = [ev('a', 'modify', 2, ['backlog', 'cancelled'])];
    expect(life(row('a', 'cancelled', 9), events, 4)).toEqual(['open', null, null, null]);
  });

  it('a modify that set no status changes nothing', () => {
    const events = [ev('a', 'modify', 1)];
    expect(life(row('a', 'active', 9), events, 3)).toEqual(['active', 'active', 'active']);
  });

  it('an undone completion was done until it was undone', () => {
    const events = [ev('a', 'done', 3, ['active', 'done']), ev('a', 'undo', 1, ['done', 'active'])];
    expect(life(row('a', 'active', 9), events, 5)).toEqual(['active', 'done', 'done', 'active', 'active']);
  });

  it('an undone cancel through task.modify is open again, and has its log (#41)', () => {
    const events = [ev('a', 'modify', 3, ['pending', 'cancelled']), ev('a', 'undo', 1, [null, 'pending'])];
    expect(life(row('a', 'pending', 9), events, 5)).toEqual(['open', null, null, 'open', 'open']);
    expect(burnUp([row('a', 'pending', 9)], events, DAYS(5)).unlogged).toBe(0);
  });

  it('a stop and an accept say what came before them', () => {
    expect(life(row('a', 'pending', 9), [ev('a', 'stop', 1, ['active', 'pending'])], 3)).toEqual(['active', 'open', 'open']);
    expect(life(row('a', 'pending', 9), [ev('a', 'accept', 1, ['triage', 'pending'])], 3)).toEqual([null, 'open', 'open']);
  });

  it('orders events by their instant, whatever offset the timestamp was written in', () => {
    const done = { ...ev('a', 'done', 2, ['active', 'done']), ts: at(2, 10) };
    // Half an hour before it, on a clock 14 hours ahead: it came first though its text sorts last.
    const ahead = new Date(Date.parse(done.ts) + 13.5 * 3_600_000).toISOString().replace('Z', '+14:00');
    const start = { ...ev('a', 'start', 2, [null, 'active']), ts: ahead };
    expect(ahead > done.ts).toBe(true);
    expect(life(row('a', 'done', 9, 2), [done, start], 5)).toEqual(['open', 'open', 'done', 'done', 'done']);
  });
});

describe('a task without a usable log counts from its created and completed dates, and is counted as one (D328)', () => {
  it.each<[string, TaskRow, EventRow[], (string | null)[]]>([
    ['made in these days without an add', row('a', 'pending', 2), [], [null, 'open', 'open', 'open']],
    ['finished in them without a done', row('a', 'done', 30, 1), [], ['open', 'open', 'done', 'done']],
    ['started in them without a start', { ...row('a', 'active', 30), active_since: at(1) }, [], ['open', 'open', 'open', 'active']],
    ['left by its last event in another status', row('a', 'done', 30, 1), [ev('a', 'start', 2, [null, 'active'])], ['open', 'open', 'done', 'done']],
    ['imported in them, with nothing since', row('a', 'pending', 30), [ev('a', 'import', 1)], ['open', 'open', 'open', 'open']],
    ['imported in them and dropped at a time nobody knows', row('a', 'cancelled', 30), [ev('a', 'import', 1)], [null, null, null, null]],
  ])('%s', (_, task, events, days) => {
    expect(life(task, events, 4)).toEqual(days);
    expect(burnUp([task], events, DAYS(4)).unlogged).toBe(1);
  });

  it('one that nothing says changed in these days needs no log', () => {
    const tasks = [row('a', 'pending', 30), row('b', 'done', 40, 30), { ...row('c', 'active', 30), active_since: at(20) }];
    expect(burnUp(tasks, [], DAYS(7))).toMatchObject({ unlogged: 0, removed: 0 });
  });

  it('one that is gone cannot be drawn, and is counted apart', () => {
    const gone = [ev('gone', 'add', 1, [null, 'pending']), ev('gone', 'done', 1, [null, 'done'])];
    expect(burnUp([], gone, DAYS(3))).toMatchObject({ unlogged: 0, removed: 1 });
  });
});

describe('burnUp', () => {
  it('counts what was finished since the first day, and the gap to scope is the open work', () => {
    const tasks = [row('old', 'done', 30, 20), row('a', 'done', 9, 1), row('b', 'active', 9), row('c', 'pending', 1), row('x', 'cancelled', 9)];
    const events = [
      ev('a', 'done', 1, ['pending', 'done']),
      ev('b', 'start', 1, [null, 'active']),
      ev('x', 'cancel', 1, ['pending', 'cancelled']),
      ev('c', 'add', 1, [null, 'pending']),
    ];
    const { days } = burnUp(tasks, events, DAYS(3));
    expect(days.map(({ done, active, notRunning, scope }) => ({ done, active, notRunning, scope }))).toEqual([
      { done: 0, active: 0, notRunning: 3, scope: 3 },
      { done: 1, active: 1, notRunning: 1, scope: 3 },
      { done: 1, active: 1, notRunning: 1, scope: 3 },
    ]);
  });

  it('a proposal in triage is not scope yet (D238)', () => {
    expect(burnUp([row('t', 'triage', 9)], [], DAYS(2)).days.at(-1)).toMatchObject({ scope: 0 });
  });
});

describe('burnUp counts a task by what it is at the end of each day', () => {
  const lines = (task: TaskRow, events: EventRow[], count: number) => {
    const { days } = burnUp([task], events, DAYS(count));
    expect(days.every((day) => day.scope - day.done === day.active + day.notRunning)).toBe(true);
    return days.map((day) => [day.done, day.active + day.notRunning]);
  };

  it('done before the range, reopened in it and finished again: done from its last completion', () => {
    const events = [ev('a', 'reopen', 2, ['done', 'pending']), ev('a', 'done', 1, ['pending', 'done'])];
    expect(lines(row('a', 'done', 40, 1), events, 4)).toEqual([[0, 0], [0, 1], [1, 0], [1, 0]]);
  });

  it('finished, reopened and finished inside the range is one done task, open in between', () => {
    const events = [ev('a', 'done', 4, ['pending', 'done']), ev('a', 'reopen', 3, ['done', 'pending']), ev('a', 'done', 1, ['pending', 'done'])];
    expect(lines(row('a', 'done', 9, 1), events, 6)).toEqual([[0, 1], [1, 0], [0, 1], [0, 1], [1, 0], [1, 0]]);
  });

  it('two completions in one day count once', () => {
    const events = [ev('a', 'done', 1, ['pending', 'done']), ev('a', 'reopen', 1, ['done', 'pending']), ev('a', 'done', 1, ['pending', 'done'])];
    // Newest first, the way event.list answers.
    expect(lines(row('a', 'done', 40, 1), events.reverse(), 3)).toEqual([[0, 1], [1, 0], [1, 0]]);
  });

  it('an undone completion is open again, and an undone reopen is not a new completion', () => {
    const undone = [ev('a', 'done', 2, ['pending', 'done']), ev('a', 'undo', 1, ['done', 'pending'])];
    expect(lines(row('a', 'pending', 9), undone, 4)).toEqual([[0, 1], [1, 0], [0, 1], [0, 1]]);
    const back = [ev('a', 'reopen', 2, ['done', 'pending']), ev('a', 'undo', 1, ['pending', 'done'])];
    expect(lines(row('a', 'done', 40, 30), back, 4)).toEqual([[0, 0], [0, 1], [0, 0], [0, 0]]);
  });
});

describe('the last day is the snapshot', () => {
  it('counts what the tiles count, also for a task dated ahead of this clock', () => {
    const tomorrow = { ...row('a', 'done', 9), completed: at(-1) };
    const unborn = { ...row('b', 'pending', 0), created: at(-1) };
    const { days } = burnUp([tomorrow, unborn], [ev('a', 'done', -1, ['active', 'done']), ev('b', 'add', -1, [null, 'pending'])], DAYS(2));
    expect(days.at(-1)).toMatchObject({ done: 1, notRunning: 1, scope: 2 });
  });

  it('counts a proposal accepted and put back as open only on the days it was', () => {
    const events = [
      ev('a', 'accept', 2, ['triage', 'pending']),
      ev('a', 'undo', 0, ['pending', 'triage']),
    ];
    expect(burnUp([row('a', 'triage', 9)], events, DAYS(4)).days.map((day) => day.notRunning)).toEqual([0, 1, 1, 0]);
  });
});

describe('the last 7 days', () => {
  it('run from local midnight six days before today', () => {
    expect(firstDay(NOW, 7)).toBe(new Date(2026, 11, 15).getTime());
  });

  it('are what the filter asks the daemon for: strictly after the last instant before them, up to now', () => {
    const [, after] = /^completed\.after:(\S+) completed\.before:now$/.exec(doneFilter(NOW))!;
    expect(after).toMatch(/\.999999999Z$/);
    expect(Date.parse(after!) + 1).toBe(firstDay(NOW, 7));
  });
});

describe('donePerDay and medianLead', () => {
  const finished = (...completed: (string | null)[]) => completed.map((one) => ({ completed: one, created: at(9) }));

  it('count local days, and what was finished outside them, or not, nowhere', () => {
    expect(donePerDay(finished(at(0, 1), at(0, 11), at(2, 0), at(3), null), DAYS(3), NOW)).toEqual([1, 0, 2]);
  });

  it('take the middle lead time of what was finished, and none when nothing was', () => {
    const DAY = 86_400_000;
    expect(medianLead([row('a', 'done', 9, 8), row('b', 'done', 9, 6), row('c', 'done', 9, 1)], DAYS(20), NOW)).toBe(3 * DAY);
    expect(medianLead([row('a', 'done', 9, 8), row('b', 'done', 9, 6)], DAYS(20), NOW)).toBe(2 * DAY);
    expect(medianLead([row('a', 'pending', 9)], DAYS(20), NOW)).toBeNull();
  });

  it('end at now: what is dated later, today or after it, is not finished yet', () => {
    const later = finished(new Date(NOW).toISOString(), new Date(NOW + 1).toISOString(), at(-2));
    expect(donePerDay(later, DAYS(2), NOW)).toEqual([0, 1]);
    expect(medianLead(later.slice(1), DAYS(2), NOW)).toBeNull();
  });
});

it('days step by the calendar, so a change of the clock loses none', () => {
  const days = Array.from({ length: 366 }, (_, i) => addDays(new Date(2026, 0, 1).getTime(), i));
  expect(new Set(days.map((day) => new Date(day).toDateString())).size).toBe(366);
  expect(days.every((day) => new Date(day).getHours() === 0)).toBe(true);
});
