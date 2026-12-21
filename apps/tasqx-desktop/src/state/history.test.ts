import type { EventRow, TaskRow } from '../api/types';
import { taskRow } from '../test/scripted';
import { addDays, doneFilter, lastSpan, startOfDay } from './days';
import { accountFor, burnUp, dailyCounts, medianLead, replay } from './history';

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

describe('burnUp counts a task by what it is at the end of each day', () => {
  const lines = (task: TaskRow, events: EventRow[], count: number) => {
    const days = burnUp([task], events, DAYS(count));
    expect(days.every((day) => day.scope - day.done === day.active + day.waiting)).toBe(true);
    return days.map((day) => [day.done, day.active + day.waiting]);
  };

  it('done before the range, reopened in it and finished again: done from its last completion', () => {
    const events = [ev('a', 'reopen', 2, { from: 'done', to: 'pending' }), ev('a', 'done', 1, { from: 'pending' })];
    expect(lines(row('a', 'done', 40, 1), events, 4)).toEqual([[0, 0], [0, 1], [1, 0], [1, 0]]);
  });

  it('finished, reopened and finished inside the range is one done task, open in between', () => {
    const events = [ev('a', 'done', 4, { from: 'pending' }), ev('a', 'reopen', 3, { from: 'done', to: 'pending' }), ev('a', 'done', 1, { from: 'pending' })];
    expect(lines(row('a', 'done', 9, 1), events, 6)).toEqual([[0, 1], [1, 0], [0, 1], [0, 1], [1, 0], [1, 0]]);
  });

  it('two completions in one day count once', () => {
    const events = [ev('a', 'done', 1, { from: 'pending' }), ev('a', 'reopen', 1, { from: 'done', to: 'pending' }), ev('a', 'done', 1, { from: 'pending' })];
    // Newest first, the way event.list answers.
    expect(lines(row('a', 'done', 40, 1), events.reverse(), 3)).toEqual([[0, 1], [1, 0], [1, 0]]);
  });

  it('an undone completion is open again, and an undone reopen is not a new completion', () => {
    const undone = [ev('a', 'done', 2, { from: 'pending' }), ev('a', 'undo', 1, { reverted_op: 'done', restored: { status: 'pending' } })];
    expect(lines(row('a', 'pending', 9), undone, 4)).toEqual([[0, 1], [1, 0], [0, 1], [0, 1]]);
    const back = [ev('a', 'reopen', 2, { from: 'done', to: 'pending' }), ev('a', 'undo', 1, { reverted_op: 'reopen', restored: { status: 'done' } })];
    expect(lines(row('a', 'done', 40, 30), back, 4)).toEqual([[0, 0], [0, 1], [0, 0], [0, 0]]);
  });
});

describe('the last day is the snapshot', () => {
  it('counts what the tiles count, also for a task dated ahead of this clock', () => {
    const tomorrow = { ...row('a', 'done', 9), completed: at(-1) };
    const unborn = { ...row('b', 'pending', 0), created: at(-1) };
    const days = burnUp([tomorrow, unborn], [ev('a', 'done', -1, { from: 'active' }), ev('b', 'add', -1)], DAYS(2));
    expect(days.at(-1)).toMatchObject({ done: 1, waiting: 1, scope: 2 });
  });

  it('counts a proposal accepted and put back as open only on the days it was', () => {
    const events = [
      ev('a', 'accept', 2, { from: 'triage' }),
      ev('a', 'undo', 0, { reverted_op: 'accept', restored: { status: 'triage' } }),
    ];
    expect(burnUp([row('a', 'triage', 9)], events, DAYS(4)).map((day) => day.waiting)).toEqual([0, 1, 1, 0]);
  });
});

describe('accountFor', () => {
  const first = DAYS(7)[0]!;
  it('finds nothing to say about tasks whose changes are all in the log, or lie before it', () => {
    const tasks = [row('a', 'done', 3, 1), row('b', 'pending', 30), row('c', 'done', 40, 30)];
    const events = [ev('a', 'add', 3, { status: 'pending' }), ev('a', 'done', 1, { from: 'pending' }), ev('c', 'import', 1)];
    expect(accountFor(tasks, events, first)).toEqual({ unexplained: 0, imported: 0 });
  });

  it.each<[string, TaskRow, EventRow[]]>([
    ['made in the range without an add', row('a', 'pending', 3), []],
    ['finished in the range without a done', row('a', 'done', 30, 1), []],
    ['started in the range without a start', { ...row('a', 'active', 30), active_since: at(1) }, []],
    ['left by its last event in another status', row('a', 'active', 30), [ev('a', 'done', 1, { from: 'pending' })]],
  ])('cannot explain a task %s', (_, task, events) => {
    expect(accountFor([task], events, first)).toEqual({ unexplained: 1, imported: 0 });
  });

  it('counts apart what was imported, with no change in these days to go by', () => {
    const tasks = [row('a', 'pending', 30), row('b', 'done', 30, 1), row('c', 'cancelled', 30)];
    expect(accountFor(tasks, tasks.map((task) => ev(task.id, 'import', 0)), first)).toEqual({ unexplained: 0, imported: 3 });
  });

  it('counts a task that has changes and no row, where every task is asked for', () => {
    const gone = [ev('gone', 'add', 1, { status: 'pending' }), ev('gone', 'done', 1)];
    expect(accountFor([], gone, first, [])).toEqual({ unexplained: 1, imported: 0 });
    expect(accountFor([], gone, first)).toEqual({ unexplained: 0, imported: 0 });
  });

  it('does not miss a task that was finished the day before, where the replay starts', () => {
    const before = [ev('a', 'done', 7, { from: 'pending' })];
    expect(accountFor([], before, first, [])).toEqual({ unexplained: 0, imported: 0 });
    // Left open by its last event and gone now: the days in view lack it.
    expect(accountFor([], [ev('b', 'start', 7)], first, [])).toEqual({ unexplained: 1, imported: 0 });
  });
});

describe('the last 7 days', () => {
  it('run from local midnight six days before today to the end of today', () => {
    expect(lastSpan(NOW, 7)).toEqual({ from: new Date(2026, 11, 15).getTime(), to: new Date(2026, 11, 22).getTime() });
  });

  it('are what the filter asks the daemon for: strictly between the instants just outside them', () => {
    const [, after, before] = /^completed\.after:(\S+) completed\.before:(\S+)$/.exec(doneFilter(NOW))!;
    expect(after).toMatch(/\.999999999Z$/);
    expect(Date.parse(after!) + 1).toBe(lastSpan(NOW, 7).from);
    expect(Date.parse(before!)).toBe(lastSpan(NOW, 7).to);
  });
});

describe('dailyCounts and medianLead', () => {
  it('counts local days, and an instant outside them nowhere', () => {
    expect(dailyCounts([at(0, 1), at(0, 23), at(2, 0), at(3), null], DAYS(3))).toEqual([1, 0, 2]);
  });

  it('takes the middle lead time of what was finished, and none when nothing was', () => {
    const DAY = 86_400_000;
    expect(medianLead([row('a', 'done', 9, 8), row('b', 'done', 9, 6), row('c', 'done', 9, 1)], lastSpan(NOW, 20))).toBe(3 * DAY);
    expect(medianLead([row('a', 'done', 9, 8), row('b', 'done', 9, 6)], lastSpan(NOW, 20))).toBe(2 * DAY);
    // Dated ahead of this clock: in no window.
    expect(medianLead([row('a', 'done', 9, -2)], lastSpan(NOW, 20))).toBeNull();
    expect(medianLead([row('a', 'pending', 9)], lastSpan(NOW, 20))).toBeNull();
  });
});

it('days step by the calendar, so a change of the clock loses none', () => {
  const days = Array.from({ length: 366 }, (_, i) => addDays(new Date(2026, 0, 1).getTime(), i));
  expect(new Set(days.map((day) => new Date(day).toDateString())).size).toBe(366);
  expect(days.every((day) => new Date(day).getHours() === 0)).toBe(true);
});
