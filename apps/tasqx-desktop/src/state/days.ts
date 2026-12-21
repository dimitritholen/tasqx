/** Local days, and the windows made of them (D328). A day is a calendar day, never 24 hours. */

export function startOfDay(ms: number): number {
  return new Date(ms).setHours(0, 0, 0, 0);
}

/** By the calendar, not by 24 hours: a day the clock changes on is 23 or 25. */
export function addDays(day: number, days: number): number {
  const date = new Date(day);
  return new Date(date.getFullYear(), date.getMonth(), date.getDate() + days).getTime();
}

/** The last `count` local days, oldest first, today last. */
export function lastDays(now: number, count: number): number[] {
  const { from } = lastSpan(now, count);
  return Array.from({ length: count }, (_, at) => addDays(from, at));
}

/** A week here is the last seven local days, today included (D328). */
export const WEEK_DAYS = 7;

/** From the start of a day up to, and not with, the start of another. */
export interface Span {
  from: number;
  to: number;
}

/** The last `count` local days: every "last N days" on every screen is this span, today whole and nothing after it (D328). */
export function lastSpan(now: number, count: number): Span {
  const today = startOfDay(now);
  return { from: addDays(today, 1 - count), to: addDays(today, 1) };
}

export function isIn(instant: string | null, { from, to }: Span): boolean {
  const at = instant === null ? Number.NaN : Date.parse(instant);
  return at >= from && at < to;
}

/** `completed.after` takes only later instants, so it asks from the last one before `from`. */
export const completedSince = (from: number): string => `completed.after:${new Date(from - 1000).toISOString().replace('.000Z', '.999999999Z')}`;

/** What was finished in the last seven days, as the filter the tile counts and opens. */
export function doneFilter(now: number = Date.now()): string {
  const { from, to } = lastSpan(now, WEEK_DAYS);
  return `${completedSince(from)} completed.before:${new Date(to).toISOString()}`;
}
