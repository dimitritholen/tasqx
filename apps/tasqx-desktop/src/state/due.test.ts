import { calendarDay, dueCell, dueDay, elapsed, isOverdue, overdueAt, urgencyBand, urgencyCells } from './due';

/** Wednesday 16 December 2026, 16:56 local time. */
const NOW = new Date(2026, 11, 16, 16, 56).getTime();
const at = (month: number, day: number, hour = 0, minute = 0, year = 2026) =>
  new Date(year, month, day, hour, minute).toISOString();

const row = (over: Partial<Parameters<typeof dueCell>[0]> = {}) => ({
  status: 'pending',
  due: null,
  wait: null,
  active_since: null,
  blocked: false,
  ...over,
});

describe('calendarDay', () => {
  test.each([
    ['today with a time', at(11, 16, 17, 0), 'today 17:00'],
    ['tomorrow with a time', at(11, 17, 17, 0), 'tomorrow 17:00'],
    ['tomorrow at midnight drops the time', at(11, 17), 'tomorrow'],
    ['this week by weekday', at(11, 19), 'Sat'],
    ['later this year by date', at(11, 29), '29 Dec'],
    ['another year with its year', at(0, 1, 0, 0, 2027), '1 Jan 27'],
  ])('%s', (_name, iso, expected) => {
    expect(calendarDay(Date.parse(iso), NOW)).toBe(expected);
  });
});

describe('dueCell', () => {
  test('a running task shows its run time, whatever its due', () => {
    expect(dueCell(row({ status: 'active', active_since: at(11, 16, 16, 44), due: at(11, 16, 17) }), NOW)).toEqual({
      text: '▶ 12m',
      tone: 'run',
    });
  });

  test('a blocked task says so, from the row’s own flag', () => {
    expect(dueCell(row({ blocked: true, due: at(11, 29) }), NOW)).toEqual({ text: '⊘ blocked', tone: 'blocked' });
  });

  test('a waiting task names the day it comes back', () => {
    expect(dueCell(row({ wait: at(11, 21) }), NOW)).toEqual({ text: 'waits Mon', tone: 'wait' });
  });

  test('an overdue task is marked and says how late it is', () => {
    expect(dueCell(row({ due: at(11, 14, 16, 0) }), NOW)).toEqual({ text: '! 2d ago', tone: 'late' });
    expect(dueCell(row({ due: at(11, 16, 13, 50) }), NOW)).toEqual({ text: '! 3h ago', tone: 'late' });
  });

  test('due today reads strong, later days quiet', () => {
    expect(dueCell(row({ due: at(11, 16, 17, 0) }), NOW)).toEqual({ text: 'today 17:00', tone: 'today' });
    expect(dueCell(row({ due: at(11, 29) }), NOW)).toEqual({ text: '29 Dec', tone: 'plain' });
  });

  test('no date is an empty cell, never a dash or a zero', () => {
    expect(dueCell(row(), NOW)).toEqual({ text: '', tone: 'plain' });
  });

  test.each([
    ['blocked', { blocked: true }, '! 2d ago'],
    ['running', { status: 'active', active_since: at(11, 16, 16, 44) }, '! 2d ago'],
    ['waiting', { wait: at(11, 21) }, '! 2d ago'],
    ['in the backlog', { status: 'backlog' }, '! 2d · backlog'],
  ])('a task that is %s and overdue says how late it is', (_, over, text) => {
    expect(dueCell(row({ ...over, due: at(11, 14, 16, 0) }), NOW)).toEqual({ text, tone: 'late' });
  });

  test('a date is late from the end of its day, so its age counts from there', () => {
    const due = '2026-12-14T00:00:00Z';
    expect(dueCell(row({ due }), Date.parse('2026-12-15T03:00:00Z')).text).toBe('! 3h ago');
    expect(dueCell(row({ due }), Date.parse('2026-12-17T00:00:00Z')).text).toBe('! 2d ago');
  });

  test.each(['done', 'cancelled', 'triage', 'backlog'])('a %s task shows its word', (status) => {
    expect(dueCell(row({ status, due: status === 'backlog' ? at(11, 29) : at(11, 14) }), NOW)).toEqual({ text: status, tone: 'plain' });
  });
});

describe('elapsed', () => {
  test.each([
    [0, '0m'],
    [12 * 60_000, '12m'],
    [64 * 60_000, '1h 4m'],
    [26 * 3_600_000, '1d 2h'],
  ])('%i ms is %s', (ms, expected) => {
    expect(elapsed(ms)).toBe(expected);
  });
});

describe('urgency cell', () => {
  test('the gauge is full at the scale of the daemon, three floored steps a cell', () => {
    expect(urgencyCells(0, 12)).toEqual([0, 0, 0, 0]);
    expect(urgencyCells(2, 12)).toEqual([2 / 3, 0, 0, 0]);
    expect(urgencyCells(6.3, 12)).toEqual([1, 1, 0, 0]);
    expect(urgencyCells(9.3, 12)).toEqual([1, 1, 1, 0]);
    expect(urgencyCells(18.2, 12)).toEqual([1, 1, 1, 1]);
    expect(urgencyCells(12, 24)).toEqual([1, 1, 0, 0]);
  });

  test('colour is read in bands, never blended', () => {
    expect(urgencyBand(5.9, 12)).toBe('low');
    expect(urgencyBand(6, 12)).toBe('mid');
    expect(urgencyBand(11.9, 12)).toBe('mid');
    expect(urgencyBand(12, 12)).toBe('high');
    expect(urgencyBand(12, 24)).toBe('mid');
  });
});

describe('overdue, by the daemon’s own rule (D328)', () => {
  const at = (iso: string) => Date.parse(iso);
  it.each([
    ['a date is late once its UTC day has ended', '2026-12-21T00:00:00Z', '2026-12-21T23:59:59.999Z', false],
    ['and not a moment before', '2026-12-21T00:00:00Z', '2026-12-22T00:00:00Z', true],
    ['a time is late once it has passed', '2026-12-21T09:00:00Z', '2026-12-21T09:00:00.001Z', true],
    ['and not at that instant', '2026-12-21T09:00:00Z', '2026-12-21T09:00:00Z', false],
  ])('%s', (_, due, now, late) => {
    expect(overdueAt(due, at(now))).toBe(late);
  });

  it('is only ever an open task: never a proposal or a closed one', () => {
    const due = '2020-01-01T00:00:00Z';
    const late = (status: string) => isOverdue({ due, status }, at('2026-12-21T12:00:00Z'));
    expect(['pending', 'active', 'backlog'].map(late)).toEqual([true, true, true]);
    expect(['triage', 'done', 'cancelled'].map(late)).toEqual([false, false, false]);
  });

  it('a date due today reads as today, without a clock time nobody gave it', () => {
    const noon = new Date(2026, 11, 21, 12).getTime();
    const row = { status: 'pending', due: '2026-12-21T00:00:00Z', wait: null, active_since: null, blocked: false };
    expect(dueCell(row, noon)).toEqual({ text: 'today', tone: 'today' });
    expect(dueDay('2026-12-22T00:00:00Z', noon)).toBe('tomorrow');
  });
});
