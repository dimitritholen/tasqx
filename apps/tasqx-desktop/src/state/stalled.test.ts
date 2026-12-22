import { taskRow } from '../test/scripted';
import { dueCell } from './due';
import { stalledOf } from './stalled';

const NOW = Date.parse('2026-12-16T12:00:00.000Z');
const S = 1000;
const DAY = 86_400 * S;
const silent = (ms: number, over = {}) =>
  taskRow({ short_id: 7, status: 'active', active_since: '2026-01-01T00:00:00.000Z', stalled_since: new Date(NOW - ms).toISOString(), ...over });

describe('stalledOf (D359, task #291)', () => {
  it.each([
    [45 * S, '45s', '45 seconds'],
    [40 * 60 * S, '40m', '40 minutes'],
    [5 * 3600 * S + 59 * 60 * S, '5h', '5 hours'],
    [DAY, '1d', '1 day'],
    [3.9 * DAY, '3d', '3 days'],
    [99 * DAY, '99d', '99 days'],
    [100 * DAY, '14w', '100 days'],
    [-5 * S, '0s', '0 seconds'],
  ])('says %d ms as `tasqx list` does: %s, %s', (ms, short, words) => {
    expect(stalledOf(silent(ms), NOW)).toEqual({ short, words, holder: null });
  });

  it('names a holder, but not the shell, which is who reads this', () => {
    expect(stalledOf(silent(DAY, { claimed_by: 'builder-2' }), NOW)?.holder).toBe('builder-2');
    expect(stalledOf(silent(DAY, { claimed_by: 'user' }), NOW)?.holder).toBeNull();
  });

  it('is nothing for a task that is not running, or that the daemon did not mark', () => {
    expect(stalledOf(silent(DAY, { status: 'done' }), NOW)).toBeNull();
    expect(stalledOf(taskRow({ short_id: 7, status: 'active' }), NOW)).toBeNull();
  });
});

describe('the Due cell of a stalled task', () => {
  it('has the mark and the word in place of the clock', () => {
    expect(dueCell(silent(3 * DAY), NOW)).toEqual({ text: '▷ stalled 3d', tone: 'stalled' });
  });

  it('still says first that it is late', () => {
    expect(dueCell(silent(3 * DAY, { due: '2026-12-14T09:00:00.000Z' }), NOW).tone).toBe('late');
  });
});
