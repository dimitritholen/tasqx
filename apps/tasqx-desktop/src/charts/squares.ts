import { addDays } from '../state/days';
import type { Frame } from './useFrame';

/** Where the squares of `ActivitySquares` stand: a column per week, a row per weekday. */

export const MAX_PITCH = 18;
export const SQUARE_WEEKS = 26;
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

/** Which of the five steps a day's count falls in: 0, 1–2, 3–4, 5–6, 7 or more. */
export const heat = (n: number): number => Math.min(4, Math.ceil(n / 2));

/** The Monday-first weeks up to today: 26 columns, the last one unfinished. */
export function squareDays(today: number): number[] {
  const sinceMonday = (new Date(today).getDay() + 6) % 7;
  const first = addDays(today, -sinceMonday - (SQUARE_WEEKS - 1) * 7);
  return Array.from({ length: (SQUARE_WEEKS - 1) * 7 + sinceMonday + 1 }, (_, at) => addDays(first, at));
}

export function gridOf({ width, ch, em }: Frame) {
  const [left, top] = [2 * ch + 8, em * 1.4];
  const pitch = Math.min(MAX_PITCH, (width - left) / SQUARE_WEEKS);
  return {
    left,
    top,
    pitch,
    size: Math.max(2, pitch - 3),
    corner: (day: number) => ({ x: left + Math.floor(day / 7) * pitch, y: top + (day % 7) * pitch }),
    /** The day at a point; it may be one still to come, or none. */
    dayAt(x: number, y: number): number | null {
      const [week, day] = [Math.floor((x - left) / pitch), Math.floor((y - top) / pitch)];
      return week >= 0 && day >= 0 && day < 7 ? week * 7 + day : null;
    },
  };
}

/** The month names over the weeks they start in, where there is room for one. */
export function monthNames(weeks: number[], frame: Frame): { day: number; x: number; name: string }[] {
  const { left, pitch } = gridOf(frame);
  const wide = 3 * frame.ch + 8;
  const month = (week: number) => new Date(weeks[week]!).getMonth();
  const turns = weeks.map((_, week) => week === 0 || month(week - 1) !== month(week));
  const names: { day: number; x: number; name: string }[] = [];
  weeks.forEach((day, week) => {
    const x = left + week * pitch;
    // Two names closer than a name is wide would print over each other. The first
    // column is often the tail of a month, so that one gives way to the month after it.
    const tail = week === 0 && turns.slice(1, Math.ceil(wide / pitch)).includes(true);
    if (turns[week] && !tail && x - (names.at(-1)?.x ?? Number.NEGATIVE_INFINITY) >= wide) names.push({ day, x, name: MONTHS[month(week)]! });
  });
  return names;
}
