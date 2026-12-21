import { calendarDay } from '../state/due';

/** The arithmetic the hand-drawn charts share (D328). */

/** Round gridline values from 0 to at least `max`: 1, 2 or 5 times a power of ten apart. */
export function ticks(max: number, wanted = 4): number[] {
  const rough = Math.max(1, max) / wanted;
  const power = 10 ** Math.floor(Math.log10(rough));
  const step = Math.max(1, [1, 2, 5, 10].map((n) => n * power).find((n) => n >= rough)!);
  return Array.from({ length: Math.ceil(Math.max(1, max) / step) + 1 }, (_, at) => at * step);
}

export const round = (value: number): number => Math.round(value * 10) / 10;

const WEEKDAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
export const weekday = (day: number): string => WEEKDAYS[new Date(day).getDay()]!;

/** `today`, or `Fri 18 Dec`: a day the way a readout names it. */
export function dayName(day: number, now: number): string {
  const date = calendarDay(day, now);
  return date === 'today' ? date : `${weekday(day).slice(0, 3)} ${date}`;
}

/** `1 task`, `3 tasks`. */
export const count = (n: number, noun: string): string => `${n} ${noun}${n === 1 ? '' : 's'}`;
