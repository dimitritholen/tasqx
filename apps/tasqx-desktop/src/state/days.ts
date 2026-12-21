/** Local days, and the windows made of them (D328). A day is a calendar day, never 24 hours. */

export function startOfDay(ms: number): number {
  return new Date(ms).setHours(0, 0, 0, 0);
}

/** By the calendar, not by 24 hours: a day the clock changes on is 23 or 25. */
export function addDays(day: number, days: number): number {
  const date = new Date(day);
  return new Date(date.getFullYear(), date.getMonth(), date.getDate() + days).getTime();
}

/** Where the last `count` local days start, today being the last of them. */
export const firstDay = (now: number, count: number): number => addDays(startOfDay(now), 1 - count);

/** Those days, oldest first: every "last N days" on every screen (D328). */
export function lastDays(now: number, count: number): number[] {
  const first = firstDay(now, count);
  return Array.from({ length: count }, (_, at) => addDays(first, at));
}

/** A week here is the last seven local days, today included (D328). */
export const WEEK_DAYS = 7;

/** `completed.after` takes only later instants, so it asks from the last one before `from`. */
export const completedSince = (from: number): string => `completed.after:${new Date(from - 1000).toISOString().replace('.000Z', '.999999999Z')}`;

/** What was finished in the last seven days, up to now, as the filter the tile counts and opens. */
export const doneFilter = (now: number = Date.now()): string => `${completedSince(firstDay(now, WEEK_DAYS))} completed.before:now`;
