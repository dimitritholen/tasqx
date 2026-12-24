import type { TaskRow } from '../api/types';

/** An active task without progress (D359), in the words `tasqx list` has for it. The daemon decides which one is. */

export interface Stalled {
  /** For a cell: `3d`. */
  short: string;
  /** For a sentence: `3 days`. */
  words: string;
  /** Who else holds a live claim on it. */
  holder: string | null;
}

/** The shell's own name as a holder (D236): the person at this computer, so nobody else. */
const SHELL = 'user';

/** Who else holds `row`: null where nobody does, or the person at this computer. */
export const otherHolder = ({ claimed_by: by }: Pick<TaskRow, 'claimed_by'>): string | null => (by == null || by === SHELL ? null : by);

const UNITS = [
  { name: 'day', secs: 86_400 },
  { name: 'hour', secs: 3600 },
  { name: 'minute', secs: 60 },
  { name: 'second', secs: 1 },
];
/** From this many days on a cell counts in weeks, so it keeps its width. */
const DAYS_IN_CELL = 100;

type MaybeStalled = Pick<TaskRow, 'status' | 'stalled_since' | 'claimed_by'>;

export function stalledOf(row: MaybeStalled, now: number): Stalled | null {
  const since = Date.parse(row.stalled_since ?? '');
  if (row.status !== 'active' || Number.isNaN(since)) return null;
  const secs = Math.max(0, Math.floor((now - since) / 1000));
  const { name, secs: size } = UNITS.find((unit) => secs >= unit.secs) ?? UNITS.at(-1)!;
  const count = Math.floor(secs / size);
  const weeks = name === 'day' && count >= DAYS_IN_CELL;
  return {
    short: weeks ? `${Math.floor(count / 7)}w` : `${count}${name[0]!}`,
    words: `${count} ${name}${count === 1 ? '' : 's'}`,
    holder: otherHolder(row),
  };
}

/** `No progress for 3 days`, and `claimed by X` when somebody else holds it. */
export function stalledFacts({ words, holder }: Stalled): string[] {
  return [`No progress for ${words}`, ...(holder === null ? [] : [`claimed by ${holder}`])];
}

/** `next` in the place of `held`. A `task.get` does not say whether the task is stalled, so while nothing changed the row's own mark stays. */
export function withMark(held: TaskRow, next: TaskRow): TaskRow {
  if (held.stalled_since === undefined || held._rev !== next._rev) return next;
  return { ...next, stalled_since: held.stalled_since };
}
