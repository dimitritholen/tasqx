import { ApiError } from '../api/envelope';
import type { TaskRow } from '../api/types';
import { lastDays, WEEK_DAYS } from '../state/days';
import { deadline, elapsed, farOff, isOverdue } from '../state/due';
import { burnUp, donePerDay, sum } from '../state/history';
import { isBlocked } from '../state/open';
import { PANEL_DAYS } from '../state/panels';
import type { DashSet } from '../state/panels';
import { stalledOf } from '../state/stalled';
import type { CardId } from './cards';
import { unloggedNote } from './unloggedNote';

const signed = (n: number) => (n > 0 ? `+${n}` : n < 0 ? `−${-n}` : '±0');
const since = (at: string | null) => (at === null ? Number.NaN : Date.parse(at));

export type TileFacts = {
  caption?: string;
  /** The task the caption is about. */
  lead?: string;
  trend?: { series: number[]; tone: 'mint' | 'sky'; shape: 'steps' | 'columns' };
  /** Why there is no trend where one belongs. */
  gap?: string;
  /** Why the trend is approximate, where it is. */
  approximate?: string;
};

/** Open work at the end of each day, by the same count as the burn-up on Charts; today is the tile's own. A part of the log is never drawn as the whole (D328). */
function openFacts({ tasks, events }: DashSet, days: number[]): TileFacts {
  if (events instanceof ApiError) return { gap: 'history did not load' };
  if (events.cut) return { gap: 'too many changes for a trend' };
  const burn = burnUp(tasks, events.rows, days);
  const series = burn.days.map((day) => day.active + day.notRunning);
  return { caption: `${signed(series.at(-1)! - series[0]!)} in ${PANEL_DAYS} days`, trend: { series, tone: 'sky', shape: 'steps' }, approximate: unloggedNote(burn) ?? undefined };
}

/** The row for which `key` is least. */
const first = (rows: TaskRow[], key: (row: TaskRow) => number) =>
  rows.reduce<TaskRow | undefined>((best, row) => (best === undefined || key(row) < key(best) ? row : best), undefined);

/** The task that has been without progress longest (D359), or else the one that runs longest. */
function activeFacts(tasks: TaskRow[], now: number): TileFacts | undefined {
  const silent = first(tasks.filter((row) => stalledOf(row, now) !== null), (row) => since(row.stalled_since ?? null));
  if (silent) return { caption: `#${silent.short_id} · stalled ${stalledOf(silent, now)!.short}`, lead: silent.title };
  const running = first(tasks.filter((row) => row.status === 'active' && row.active_since !== null), (row) => since(row.active_since));
  return running && { caption: `#${running.short_id} · ${elapsed(now - since(running.active_since))}`, lead: running.title };
}

const TOO_MANY: TileFacts = { gap: 'too many tasks for a trend' };

/** What each tile says under its figure. Every fact comes from the set the figure was counted in. */
export function tileFacts(set: DashSet | undefined, now: number): Partial<Record<CardId, TileFacts>> {
  if (set === undefined) return {};
  if (set.cards === null) return { open: TOO_MANY, completed: TOO_MANY };
  const { tasks, at } = set;
  const days = lastDays(at, PANEL_DAYS);
  const late = first(tasks.filter((row) => isOverdue(row, at)), (row) => deadline(row.due));
  const blocked = first(tasks.filter(isBlocked), (row) => -row.urgency);
  const done = donePerDay(tasks, days, at);
  return {
    open: openFacts(set, days),
    active: activeFacts(tasks, now),
    overdue: late === undefined || late.due === null ? undefined : { caption: `#${late.short_id} · ${farOff(late.due, at).span}`, lead: late.title },
    blocked: blocked && { caption: `#${blocked.short_id}`, lead: blocked.title },
    completed: {
      caption: `${signed(sum(done.slice(-WEEK_DAYS)) - sum(done.slice(0, -WEEK_DAYS)))} vs 7 days before`,
      trend: { series: done, tone: 'mint', shape: 'columns' },
    },
  };
}
