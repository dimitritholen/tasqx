import { dueCell, dueDate, dueDay, isOverdue, overdueAt } from './due';

/** A deadline that is a whole day reads as that day in every zone (#151). The clock and the zone are both set here. */

const zone = process.env['TZ'];

afterEach(() => {
  if (zone === undefined) delete process.env['TZ'];
  else process.env['TZ'] = zone;
});

const cell = (due: string, now: number) => dueCell({ status: 'pending', due, wait: null, active_since: null, blocked: false }, now);

/** `due:today` is stored as the last second of its day (D104), a date without a time as midnight (D53). */
const END_OF_21 = '2026-12-21T23:59:59Z';
const MIDNIGHT_21 = '2026-12-21T00:00:00Z';

describe.each([
  ['UTC', 'UTC', '17:30'],
  ['an hour east', 'Europe/Amsterdam', '18:30'],
  ['far east', 'Pacific/Auckland', '06:30'],
  ['west', 'America/Los_Angeles', '09:30'],
])('in a zone at %s', (_, tz, typed) => {
  /** Local noon on the 21st, so "today" is the same date in every zone. */
  const noon = () => {
    process.env['TZ'] = tz;
    return new Date(2026, 11, 21, 12).getTime();
  };

  it.each([END_OF_21, MIDNIGHT_21])('%s is today, with no clock time', (due) => {
    const now = noon();
    expect(dueDay(due, now)).toBe('today');
    expect(dueDate(due)).toBe('2026-12-21');
  });

  it('the end of another day is that day', () => {
    const now = noon();
    expect(dueDay('2026-12-22T23:59:59Z', now)).toBe('tomorrow');
    expect(cell('2026-12-22T23:59:59Z', now)).toEqual({ text: 'tomorrow', tone: 'plain' });
    expect(dueDay('2026-12-31T23:59:59Z', now)).toBe('31 Dec');
  });

  it('a typed time keeps its time, one second or one minute from the end of the day too', () => {
    const now = noon();
    expect(dueDay('2026-12-21T17:30:00Z', now)).toContain(typed);
    expect(dueDate('2026-12-21T17:30:00Z')).toBeNull();
    expect(dueDay('2026-12-21T23:59:00Z', now)).toMatch(/ \d\d:59$/);
    expect(dueDay('2026-12-21T23:59:58Z', now)).toMatch(/ \d\d:59$/);
  });
});

/** The same cases as core's `datetime/local_day.rs`: the day of the 21st ends here (D377). */
describe.each([
  ['UTC', '2026-12-22T00:00:00Z'],
  ['Europe/Amsterdam', '2026-12-21T23:00:00Z'],
  ['America/New_York', '2026-12-22T05:00:00Z'],
  ['Asia/Kolkata', '2026-12-21T18:30:00Z'],
])('a date is late when its day is over in %s', (tz, end) => {
  it.each([END_OF_21, MIDNIGHT_21])('%s', (due) => {
    process.env['TZ'] = tz;
    const over = Date.parse(end);
    expect(overdueAt(due, over - 1)).toBe(false);
    expect(cell(due, over - 1).text).toBe('today');
    expect(overdueAt(due, over)).toBe(true);
    expect(cell(due, over + 3_600_000).text).toBe('! 1h ago');
  });

  it('and a time at its instant', () => {
    process.env['TZ'] = tz;
    const at = Date.parse('2026-12-21T17:00:00Z');
    expect([at, at + 1].map((now) => overdueAt('2026-12-21T17:00:00Z', now))).toEqual([false, true]);
  });
});

it.each([
  ['the day of 23 hours', '2026-03-29', '2026-03-29T22:00:00Z'],
  ['the day of 25 hours', '2026-10-25', '2026-10-25T23:00:00Z'],
])('%s ends at its own midnight', (_, day, end) => {
  process.env['TZ'] = 'Europe/Amsterdam';
  for (const due of [`${day}T00:00:00Z`, `${day}T23:59:59Z`]) {
    expect([-1, 0].map((ms) => overdueAt(due, Date.parse(end) + ms))).toEqual([false, true]);
  }
});

it.each(['2026-04-04T00:00:00Z', '2026-04-04T23:59:59Z'])('a day whose last hour comes twice ends after the second: %s', (due) => {
  process.env['TZ'] = 'America/Santiago';
  const end = Date.parse('2026-04-05T04:00:00Z');
  expect([-1, 0].map((ms) => overdueAt(due, end + ms))).toEqual([false, true]);
});

it('a wait without a time ends when that day begins here', () => {
  process.env['TZ'] = 'America/New_York';
  const row = { status: 'pending', due: null, wait: '2026-12-22T00:00:00Z', active_since: null, blocked: false };
  expect(dueCell(row, Date.parse('2026-12-22T04:59:59Z')).text).toBe('waits tomorrow');
  expect(dueCell(row, Date.parse('2026-12-22T05:00:00Z')).text).toBe('');
});

it('just after midnight an hour east of UTC, the last second of the new day is today', () => {
  process.env['TZ'] = 'Europe/Amsterdam';
  const now = Date.parse('2026-12-20T23:12:00Z');
  expect(new Date(now).getHours()).toBe(0);
  expect(cell(END_OF_21, now)).toEqual({ text: 'today', tone: 'today' });
});

it('a day that has no midnight, because the clock changes then, has no time either', () => {
  process.env['TZ'] = 'America/Santiago';
  const now = new Date(2026, 8, 6, 12).getTime();
  expect(new Date(2026, 8, 6).getHours()).toBe(1);
  expect(dueDay('2026-09-06T23:59:59Z', now)).toBe('today');
  expect(dueDay('2026-09-06T00:00:00Z', now)).toBe('today');
});

it('how it reads does not move when it is late: the last second still is', () => {
  process.env['TZ'] = 'UTC';
  const row = { status: 'pending', due: END_OF_21 };
  expect(isOverdue(row, Date.parse(END_OF_21) + 999)).toBe(false);
  expect(isOverdue(row, Date.parse(END_OF_21) + 1000)).toBe(true);
});
