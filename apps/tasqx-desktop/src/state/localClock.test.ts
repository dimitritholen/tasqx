import { taskDetail } from '../test/scripted';
import { localDate } from './days';
import { dueCell, dueDate, dueDay, overdueAt, typedDate } from './due';
import { newDraft } from './edit';
import { DEFAULT_GRAPH_FILTERS, resolvePresetFilters } from './graph';
import { applyMemoryFilters, DEFAULT_MEMORY_FILTERS } from './memory';

/** A time is the one on the clock here, in the same words as the terminal (D382). */

const zone = process.env['TZ'];

afterEach(() => {
  if (zone === undefined) delete process.env['TZ'];
  else process.env['TZ'] = zone;
});

/** Midnight at the start of the 22nd, and the second before it, on the clock of each zone. */
const ZONES: [tz: string, midnight: string, last: string][] = [
  ['UTC', '2026-12-22T00:00:00.001Z', '2026-12-21T23:59:59.001Z'],
  ['Europe/Amsterdam', '2026-12-21T23:00:00Z', '2026-12-21T22:59:59Z'],
  ['America/New_York', '2026-12-22T05:00:00Z', '2026-12-22T04:59:59Z'],
  ['Asia/Kolkata', '2026-12-21T18:30:00Z', '2026-12-21T18:29:59Z'],
];

describe.each(ZONES)('on both sides of midnight in %s', (tz, midnight, last) => {
  const noon = () => {
    process.env['TZ'] = tz;
    return new Date(2026, 11, 21, 12).getTime();
  };

  it('a deadline is on its own day, with its time', () => {
    const now = noon();
    expect(dueDay(midnight, now)).toBe('tomorrow 00:00');
    expect(dueDay(last, now)).toBe('today 23:59');
  });

  it('a stamp has the date it is here', () => {
    noon();
    expect(localDate(midnight)).toBe('2026-12-22');
    expect(localDate(last)).toBe('2026-12-21');
  });

  it('the edit form has the time as one types it, which the daemon reads back as the same moment', () => {
    noon();
    expect(typedDate(midnight)).toBe('2026-12-22 00:00');
    expect(typedDate(last)).toBe('2026-12-21 23:59:59');
    expect(typedDate('2026-12-21T00:00:00Z')).toBe('2026-12-21');
    expect(typedDate('2026-12-21T23:59:59Z')).toBe('2026-12-21');
  });

  it('the date filters of the memory screen go by it', () => {
    noon();
    const rows = [midnight, last].map((modified, id) => ({ kind: 'doc', id: String(id), modified, standing: false }));
    const kept = applyMemoryFilters(rows as never, { ...DEFAULT_MEMORY_FILTERS, modifiedAfter: '2026-12-22' });
    expect(kept.map((row) => row.modified)).toEqual([midnight]);
  });
});

it('a time that falls on midnight UTC is a time: 01:00 at UTC+1', () => {
  process.env['TZ'] = 'Europe/Amsterdam';
  const now = new Date(2026, 11, 21, 12).getTime();
  const due = '2026-12-22T00:00:00.001Z';
  expect(dueDate(due)).toBeNull();
  expect(dueDay(due, now)).toBe('tomorrow 01:00');
  expect(overdueAt(due, Date.parse(due) + 1)).toBe(true);
  expect(dueCell({ status: 'pending', due, wait: null, active_since: null, blocked: false }, now).text).toBe('tomorrow 01:00');
});

it.each(['2026-12-21T23:59:59.000001Z', '2026-12-21T00:00:00.0005Z'])('a fraction finer than the app counts in is a time too: %s', (due) => {
  process.env['TZ'] = 'UTC';
  expect(dueDate(due)).toBeNull();
});

it('of a time that comes twice, the form shows the second one whole, since typing it would be the first', () => {
  process.env['TZ'] = 'Europe/Amsterdam';
  expect(typedDate('2026-10-25T00:30:00Z')).toBe('2026-10-25 02:30');
  expect(typedDate('2026-10-25T01:30:00Z')).toBe('2026-10-25T01:30:00Z');
});

it('a draft holds its dates as they are typed', () => {
  process.env['TZ'] = 'Europe/Amsterdam';
  const draft = newDraft(taskDetail({ short_id: 1, due: '2026-12-21T16:00:00Z', scheduled: '2026-12-20T00:00:00Z', wait: null }));
  expect(draft.base).toMatchObject({ due: '2026-12-21 17:00', scheduled: '2026-12-20', wait: '' });
});

it('seven days ago is counted on the calendar here', () => {
  process.env['TZ'] = 'Europe/Amsterdam';
  const filters = resolvePresetFilters({ ...DEFAULT_GRAPH_FILTERS, modifiedAfter: '@7d' }, new Date('2026-12-20T23:30:00Z'));
  expect(filters.modifiedAfter).toBe('2026-12-14');
});
