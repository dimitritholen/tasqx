import { dueCell, dueDate, dueDay, isOverdue } from './due';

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
  const row = { status: 'pending', due: END_OF_21 };
  expect(isOverdue(row, Date.parse(END_OF_21))).toBe(false);
  expect(isOverdue(row, Date.parse(END_OF_21) + 1)).toBe(true);
});
