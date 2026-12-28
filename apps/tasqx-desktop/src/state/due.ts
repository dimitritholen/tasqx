/**
 * How the task table spells a row's state and date (D307, after the TUI's
 * house style: calendar days, not "in 4h"). Pure, so the clock is passed in.
 */

import { addDays, localDate, startOfDay } from './days';
import { isOpen } from './open';
import { stalledOf } from './stalled';

const DAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** Statuses outside the working set, which the Due cell names instead of a date. */
const WORDED = new Set(['done', 'cancelled', 'triage', 'backlog']);

/** A wall-clock time the way the TUI and the design write it: 24-hour, `16:42`. */
export function clock(at: Date | number): string {
  const date = typeof at === 'number' ? new Date(at) : at;
  return `${String(date.getHours()).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}`;
}

/** `today 17:00`, `tomorrow`, `Wed`, `29 Dec`, `1 Jan 27`: a time only when one was set. */
export function calendarDay(ms: number, now: number): string {
  const date = new Date(ms);
  const midnight = date.getHours() === 0 && date.getMinutes() === 0;
  return dayWords(date, now, midnight ? '' : ` ${clock(date)}`);
}

/** The calendar days from the one `now` is on to the one `ms` is on: rounded, as a day can have 23 hours or 25. */
const daysFrom = (now: number, ms: number): number => Math.round((startOfDay(ms) - startOfDay(now)) / DAY);

/** The day `date` falls on here; the time is said of today and tomorrow only. */
function dayWords(date: Date, now: number, time = ''): string {
  const days = daysFrom(now, date.getTime());
  if (days === 0) return `today${time}`;
  if (days === 1) return `tomorrow${time}`;
  if (days > 1 && days < 7) return DAYS[date.getDay()]!;
  const day = `${date.getDate()} ${MONTHS[date.getMonth()]!}`;
  return date.getFullYear() === new Date(now).getFullYear() ? day : `${day} ${String(date.getFullYear()).slice(2)}`;
}

/**
 * How the store spells a date without a time: the first second of its day in UTC
 * (D53), or the last for `due:today` and the other ends of a period (D104). Read
 * from the text: a time that somebody typed can differ from it by a fraction (D382).
 */
const WHOLE_DAY = /T(?:00:00:00|23:59:59)(?:\.0+)?Z$/;
const PERIOD_END = /T23:59:59(?:\.0+)?Z$/;

/** The date of a deadline that is a whole day, `2026-12-21`; null for one with a time. */
export function dueDate(due: string): string | null {
  return WHOLE_DAY.test(due) ? due.slice(0, 10) : null;
}

/** Where the day of a whole-day date begins here; null for a time. */
function dayHere(iso: string): number | null {
  if (dueDate(iso) === null) return null;
  const day = new Date(iso);
  return new Date(day.getUTCFullYear(), day.getUTCMonth(), day.getUTCDate()).getTime();
}

/**
 * When a stored date is on the clock here, by the daemon's own rule
 * (`clock_instant` in core's datetime/local_day.rs, D377): a whole day begins,
 * or ends, with the local day, and a time is itself.
 */
function instantHere(iso: string): number {
  const day = dayHere(iso);
  if (day === null) return Date.parse(iso);
  return PERIOD_END.test(iso) ? addDays(day, 1) - 1000 : day;
}

/**
 * A stored date the way one types it, for a form: `2026-12-21`, or with a time
 * `2026-12-21 17:00` on the clock here (D382). Typing that again is the same
 * moment; for the second of a time that comes twice it would be the first, so that
 * one is left as it is stored.
 */
export function typedDate(iso: string): string {
  const at = new Date(iso);
  if (Number.isNaN(at.getTime())) return iso;
  const seconds = at.getSeconds();
  const again = new Date(at.getFullYear(), at.getMonth(), at.getDate(), at.getHours(), at.getMinutes(), seconds, at.getMilliseconds());
  if (again.getTime() !== at.getTime()) return iso;
  return dueDate(iso) ?? `${localDate(iso)} ${clock(at)}${seconds === 0 ? '' : `:${String(seconds).padStart(2, '0')}`}`;
}

/**
 * How far off a deadline is, or how late, by core's rule (`distance` in its
 * datetime/local_day/distance.rs, D387): on another date than today it is counted in
 * calendar days, and today in hours or minutes when it has a time. `span` has no
 * direction, `20d`; both run the cases of core's deadline-distance.json.
 */
export function farOff(iso: string, now: number): { span: string; words: string } {
  const day = dayHere(iso);
  const days = daysFrom(now, day ?? Date.parse(iso));
  if (days !== 0) return directed(`${Math.abs(days)}d`, days > 0);
  if (day !== null) return { span: 'today', words: 'today' };
  const seconds = Math.floor(Date.parse(iso) / 1000) - Math.floor(now / 1000);
  const size = Math.abs(seconds);
  if (size < 60) return { span: '1m', words: 'now' };
  return directed(size < 3600 ? `${Math.round(size / 60)}m` : `${Math.round(size / 3600)}h`, seconds > 0);
}

const directed = (span: string, ahead: boolean) => ({ span, words: ahead ? `in ${span}` : `${span} ago` });

/**
 * Whether a deadline has been missed, by the daemon's own rule (`overdue_at`
 * in core's filter/overdue.rs): a date is missed once its day has ended here, a
 * time once it has passed. The one test every screen uses (D328, D377).
 */
export function overdueAt(due: string | null, now: number): boolean {
  const at = deadline(due);
  return due !== null && dayHere(due) !== null ? at <= now : at < now;
}

/** The moment a due date is missed; NaN for none. */
export function deadline(due: string | null): number {
  if (due === null) return Number.NaN;
  const day = dayHere(due);
  return day === null ? Date.parse(due) : addDays(day, 1);
}

/** Overdue is said of open work only, never of a proposal or a closed task. */
export function isOverdue(row: { due: string | null; status: string }, now: number = Date.now()): boolean {
  return isOpen(row) && overdueAt(row.due, now);
}

/** A deadline as a calendar day; one that is a whole day is that date wherever the window is, and any other has its time. */
export function dueDay(due: string, now: number): string {
  const day = dayHere(due);
  if (day !== null) return dayWords(new Date(day), now);
  const at = new Date(due);
  return dayWords(at, now, ` ${clock(at)}`);
}

/** `12m`, `1h 4m`, `1d 2h`: two units at most. */
export function elapsed(ms: number): string {
  const minutes = Math.max(0, Math.floor(ms / MINUTE));
  if (minutes < 60) return `${minutes}m`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours}h ${minutes % 60}m`;
  return `${Math.floor(hours / 24)}d ${hours % 24}h`;
}

export type DueTone = 'run' | 'stalled' | 'blocked' | 'wait' | 'late' | 'today' | 'plain';

export type DueRow = {
  status: string;
  due: string | null;
  wait: string | null;
  active_since: string | null;
  blocked: boolean;
  stalled_since?: string;
};

/**
 * The Due cell: how late the task is, whatever else holds it (D328); then a
 * running task's run time, or how long nobody made progress on it (D359), the row's own blocked flag, the day a waiting task
 * comes back, and the deadline. The state rail marks a running, blocked or
 * waiting row as well; the backlog has no mark there, so it keeps its word.
 * Nothing is a dash or a zero; a row with no date has an empty cell.
 */
export function dueCell(row: DueRow, now: number): { text: string; tone: DueTone } {
  if (row.due !== null && isOverdue(row, now)) {
    const late = farOff(row.due, now);
    return { text: `! ${row.status === 'backlog' ? `${late.span} · backlog` : late.words}`, tone: 'late' };
  }
  if (WORDED.has(row.status)) return { text: row.status, tone: 'plain' };
  const stalled = stalledOf(row, now);
  if (stalled !== null) return { text: `▷ stalled ${stalled.short}`, tone: 'stalled' };
  if (row.status === 'active' && row.active_since !== null) {
    const since = Date.parse(row.active_since);
    if (!Number.isNaN(since)) return { text: `▶ ${elapsed(now - since)}`, tone: 'run' };
  }
  if (row.blocked) return { text: '⊘ blocked', tone: 'blocked' };
  if (row.wait !== null) {
    const until = instantHere(row.wait);
    if (!Number.isNaN(until) && until > now) return { text: `waits ${dueDay(row.wait, now).replace(/ \d\d:\d\d$/, '')}`, tone: 'wait' };
  }
  if (row.due === null || Number.isNaN(Date.parse(row.due))) return { text: '', tone: 'plain' };
  const text = dueDay(row.due, now);
  return { text, tone: text.startsWith('today') ? 'today' : 'plain' };
}

/** The gauge's four cells hold three floored steps each (house style §5); `full` is the daemon's scale (D369). */
const CELL_STEPS = 3;
const GAUGE_STEPS = 4 * CELL_STEPS;

export function urgencyCells(urgency: number, full: number): number[] {
  const steps = Math.max(0, Math.min(GAUGE_STEPS, Math.floor((urgency / full) * GAUGE_STEPS)));
  return [0, 1, 2, 3].map((cell) => Math.max(0, Math.min(CELL_STEPS, steps - cell * CELL_STEPS)) / CELL_STEPS);
}

/** Muted below half the scale, blocked's amber from there, warn when it is full: bands, never a blend. */
export function urgencyBand(urgency: number, full: number): 'low' | 'mid' | 'high' {
  if (urgency >= full) return 'high';
  if (urgency >= full / 2) return 'mid';
  return 'low';
}
