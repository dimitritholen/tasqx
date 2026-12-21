import { calendarDay } from '../state/due';

/** The arithmetic the hand-drawn charts share (D328). */

/** Round gridline values from 0 to at least `max`: 1, 2 or 5 times a power of ten apart. */
export function ticks(max: number, wanted = 4): number[] {
  const rough = Math.max(1, max) / wanted;
  const power = 10 ** Math.floor(Math.log10(rough));
  const step = Math.max(1, [1, 2, 5, 10].map((n) => n * power).find((n) => n >= rough)!);
  return Array.from({ length: Math.ceil(Math.max(1, max) / step) + 1 }, (_, at) => at * step);
}

/** A smooth curve that never overshoots its points, so a trend shows no peak nobody counted. */
export function monotone(points: [number, number][]): string {
  const n = points.length;
  if (n === 0) return '';
  const slope = points.slice(1).map(([x, y], i) => (y - points[i]![1]) / (x - points[i]![0]));
  const tangent = points.map((_, i) => {
    const [before, after] = [slope[i - 1], slope[i]];
    if (before === undefined) return after ?? 0;
    if (after === undefined) return before;
    return before * after <= 0 ? 0 : (2 * before * after) / (before + after);
  });
  let path = `M${round(points[0]![0])},${round(points[0]![1])}`;
  for (let i = 1; i < n; i += 1) {
    const [[x0, y0], [x1, y1]] = [points[i - 1]!, points[i]!];
    const third = (x1 - x0) / 3;
    const curve = [x0 + third, y0 + third * tangent[i - 1]!, x1 - third, y1 - third * tangent[i]!, x1, y1].map(round);
    path += `C${curve[0]},${curve[1]} ${curve[2]},${curve[3]} ${curve[4]},${curve[5]}`;
  }
  return path;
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
