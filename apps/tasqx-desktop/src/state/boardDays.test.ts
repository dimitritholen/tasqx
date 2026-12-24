import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

/**
 * The served board (`tasqx board`) has a script of its own with the day rule of
 * D377. Its card is run here as it is written, against the smallest page.
 */

const zone = process.env['TZ'];

afterEach(() => {
  vi.useRealTimers();
  if (zone === undefined) delete process.env['TZ'];
  else process.env['TZ'] = zone;
});

const source = readFileSync(resolve(process.cwd(), '../../crates/tasqx-cli/src/html/board.rs'), 'utf8');
const between = (from: string, to: string): string => source.slice(source.indexOf(from), source.indexOf(to, source.indexOf(from)));

/** What a card in `col` says under its title. */
function said(tz: string, now: string, col: string, task: object): string {
  process.env['TZ'] = tz;
  vi.useFakeTimers({ now: Date.parse(now) });
  const el = "const el=(t,c,x)=>{const e=document.createElement(t);if(c)e.className=c;if(x!=null)e.textContent=x;return e};const state={byId:{}},W=false,SHELL='';";
  const card = new Function(`${el}${between('function later(', 'function hit(')}${between('function card(', 'function paint(')};return card`)() as (t: object, c: string) => HTMLElement;
  return card({ short_id: 1, title: 'T', status: 'pending', ...task }, col).querySelector('.meta')!.textContent!;
}

const inEnglish = (day: number, month: number): string =>
  new Date(2026, month, day).toLocaleDateString(undefined, { weekday: 'short', day: 'numeric', month: 'short' });

it.each(['2026-04-04T00:00:00Z', '2026-04-04T23:59:59Z'])('%s is due through both of the hours before midnight', (due) => {
  const at = (now: string): string => said('America/Santiago', now, 'ready', { due });
  expect(at('2026-04-05T02:30:00Z')).toBe(`due ${inEnglish(4, 3)}`);
  expect(at('2026-04-05T03:30:00Z')).toBe(`due ${inEnglish(4, 3)}`);
  expect(at('2026-04-05T04:00:00Z')).toBe(`overdue ${inEnglish(4, 3)}`);
});

it('a task finished on midnight UTC is done on the day it was here', () => {
  const text = said('America/New_York', '2026-12-21T01:00:00Z', 'done', { status: 'done', completed: '2026-12-21T00:00:00Z' });
  expect(text).toBe(`done ${inEnglish(20, 11)}`);
});

it('a deadline with a time shows it, on the clock here', () => {
  const at = (due: string): string => said('Europe/Amsterdam', '2026-12-20T12:00:00Z', 'ready', { due });
  expect(at('2026-12-21T16:00:00Z')).toBe(`due ${inEnglish(21, 11)} 17:00`);
  // 01:00 at UTC+1 is midnight UTC, and no whole day.
  expect(at('2026-12-21T00:00:00.001Z')).toBe(`due ${inEnglish(21, 11)} 01:00`);
  expect(at('2026-12-21T00:00:00Z')).toBe(`due ${inEnglish(21, 11)}`);
});

/** The date input of the board's panel for `due`: what it shows, and what picking the 24th sends. */
function edited(tz: string, due: string): [shown: string, sent: unknown] {
  process.env['TZ'] = tz;
  const sent = vi.fn();
  const el = "const el=(t,c,x)=>{const e=document.createElement(t);if(c)e.className=c;if(x!=null)e.textContent=x;return e};";
  const field = new Function('act', `${el}${between('function dated(', 'function band(')}${between('function field(', 'function edits(')};return field`)(sent) as (
    ...args: unknown[]
  ) => HTMLElement;
  const input = field({}, 'e-due', 'Due', 'date', due, 'due').querySelector('input')!;
  const shown = input.value;
  input.value = '2026-12-24';
  input.dispatchEvent(new Event('change'));
  return [shown, sent.mock.calls[0]![2].set.due];
}

it.each([
  ['UTC', '2026-12-21T17:00:00Z', '2026-12-21', '2026-12-24T17:00:00'],
  // Half past midnight on the 22nd here, the 21st in UTC.
  ['Europe/Amsterdam', '2026-12-21T23:30:00Z', '2026-12-22', '2026-12-24T00:30:00'],
  ['America/New_York', '2026-12-22T02:00:00Z', '2026-12-21', '2026-12-24T21:00:00'],
  ['Asia/Kolkata', '2026-12-21T20:00:00Z', '2026-12-22', '2026-12-24T01:30:00'],
  ['Asia/Kolkata', '2026-12-21T00:00:00Z', '2026-12-21', '2026-12-24T00:00:00Z'],
  ['Asia/Kolkata', '2026-12-21T23:59:59Z', '2026-12-21', '2026-12-24T23:59:59Z'],
])('in %s the date of %s is picked as the day here, and keeps its time', (tz, due, shown, sent) => {
  expect(edited(tz, due)).toEqual([shown, sent]);
});
