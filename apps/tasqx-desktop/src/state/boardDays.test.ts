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
