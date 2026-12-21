import { ApiError } from '../api/envelope';
import type { TaskRow } from '../api/types';
import { lastDays, WEEK_DAYS } from '../state/days';
import { ago, deadline, elapsed, isOverdue } from '../state/due';
import { burnUp, dailyCounts } from '../state/history';
import { PANEL_DAYS } from '../state/panels';
import type { DashSet } from '../state/panels';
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

/** Why the days before today cannot be drawn: a part is never drawn as the whole (D328). */
function gapOf(events: DashSet['events']): string | null {
  if (events instanceof ApiError) return 'history did not load';
  return events.cut ? 'too many changes for a trend' : null;
}

/** Open work at the end of each day, by the same count as the burn-up on Charts; today is the tile's own. */
function openFacts({ tasks, events }: DashSet, days: number[]): TileFacts {
  const gap = gapOf(events);
  if (gap !== null || events instanceof ApiError) return { gap: gap ?? undefined };
  const burn = burnUp(tasks, events.rows, days);
  const series = burn.days.map((day) => day.active + day.notStarted);
  return { caption: `${signed(series.at(-1)! - series[0]!)} in ${PANEL_DAYS} days`, trend: { series, tone: 'sky', shape: 'steps' }, approximate: unloggedNote(burn) ?? undefined };
}

const TOO_MANY: TileFacts = { gap: 'too many tasks for a trend' };

/** What each tile says under its figure. Every fact comes from the set the figure was counted in. */
export function tileFacts(set: DashSet | undefined, now: number): Partial<Record<CardId, TileFacts>> {
  if (set === undefined) return {};
  if (set.cards === null) return { open: TOO_MANY, completed: TOO_MANY };
  const { tasks, at } = set;
  const days = lastDays(at, PANEL_DAYS);
  const first = (rows: TaskRow[], key: (row: TaskRow) => number) =>
    rows.reduce<TaskRow | undefined>((best, row) => (best === undefined || key(row) < key(best) ? row : best), undefined);
  const running = first(tasks.filter((row) => row.status === 'active' && row.active_since !== null), (row) => since(row.active_since));
  const late = first(tasks.filter((row) => isOverdue(row, at)), (row) => deadline(row.due));
  const blocked = first(tasks.filter((row) => row.blocked), (row) => -row.urgency);
  const done = dailyCounts(tasks.map((row) => row.completed), days);
  const sum = (part: number[]) => part.reduce((total, n) => total + n, 0);
  return {
    open: openFacts(set, days),
    active: running && { caption: `#${running.short_id} · ${elapsed(now - since(running.active_since))}`, lead: running.title },
    overdue: late && { caption: `#${late.short_id} · ${ago(at - deadline(late.due))}`, lead: late.title },
    blocked: blocked && { caption: `#${blocked.short_id}`, lead: blocked.title },
    completed: {
      caption: `${signed(sum(done.slice(-WEEK_DAYS)) - sum(done.slice(0, -WEEK_DAYS)))} vs 7 days before`,
      trend: { series: done, tone: 'mint', shape: 'columns' },
    },
  };
}
