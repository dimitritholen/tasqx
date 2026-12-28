import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { dueCell, farOff, isOverdue } from './due';

/** The cases core runs too, in markdown/time_tests.rs (D387). */
type Case = { zone: string; now: string; due: string; desktop: string };
const CASES = JSON.parse(readFileSync(resolve(process.cwd(), '../../crates/tasqx-core/tests/fixtures/deadline-distance.json'), 'utf8')) as Case[];

const zone = process.env['TZ'];

afterEach(() => {
  if (zone === undefined) delete process.env['TZ'];
  else process.env['TZ'] = zone;
});

it.each(CASES)('$due at $now in $zone is $desktop', ({ zone: tz, now, due, desktop }) => {
  process.env['TZ'] = tz;
  const at = Date.parse(now);
  expect(farOff(due, at).words).toBe(desktop);
  const row = { status: 'pending', due, wait: null, active_since: null, blocked: false };
  if (isOverdue(row, at)) expect(dueCell(row, at).text).toBe(`! ${desktop}`);
});
