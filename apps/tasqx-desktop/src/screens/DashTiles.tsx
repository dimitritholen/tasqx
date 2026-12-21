import { useMemo } from 'react';

import { useRefresh } from '../api';
import { Spark } from '../charts/Spark';
import { PANEL_DAYS } from '../state/panels';
import type { DashSet } from '../state/panels';
import { useStore } from '../state/store';
import type { Cards } from '../state/store';
import { cx, ErrorState, Skeleton } from '../ui/primitives';
import { caveat } from './account';
import { CARDS, openFilter } from './cards';
import { tileFacts } from './tileFacts';
import type { TileFacts } from './tileFacts';

/** The six figures over the dashboard. `count` is null while it is not known: a placeholder, never a zero. */
export function Tiles({ cards, set, now }: { cards: Cards; set: DashSet | undefined; now: number }) {
  const { state } = useStore();
  const refresh = useRefresh();
  const facts = useMemo(() => tileFacts(set, now), [set, now]);
  const note = useMemo(() => caveat(set), [set]);
  const { error, data: summary } = state.summary;
  const loading = set === undefined && (state.summary.loading || summary.report === null);

  if (error !== null && summary.report === null && set === undefined) return <ErrorState title="Could not load the summary" error={error} onRetry={refresh} />;
  const tiles = (
    <div className="card-row">
      {CARDS.map((card) => (
        <Tile card={card} count={loading ? null : cards[card.id]} facts={facts[card.id] ?? {}} key={card.id} />
      ))}
    </div>
  );
  if (note === null) return tiles;
  return (
    <div className="dash-tiles">
      {tiles}
      <p className="panel-none">Open, last {PANEL_DAYS} days: {note}</p>
    </div>
  );
}

function captionOf(id: string, count: number | null, { caption }: TileFacts): string {
  if (caption !== undefined) return caption;
  if (count === 0) return 'none';
  return id === 'triage' && count !== null ? 'to sort' : ' ';
}

function Tile({ card, count, facts }: { card: (typeof CARDS)[number]; count: number | null; facts: TileFacts }) {
  const { lead, trend, gap } = facts;
  return (
    <button
      type="button"
      className={cx('card', trend && 'card-bleed')}
      aria-label={count === null ? card.label : `${count} ${card.label}`}
      aria-describedby={`tile-${card.id}`}
      aria-busy={count === null || undefined}
      onClick={() => openFilter(card.filter)}
    >
      <span className={cx('card-value', count !== 0 && `card-value-${card.id}`)}>{count ?? <Skeleton width="3ch" />}</span>
      <span className="card-label">{card.label}</span>
      <span className="card-facts" id={`tile-${card.id}`}>
        <span className="card-caption">{captionOf(card.id, count, facts)}</span>
        {lead !== undefined && <span className="card-lead">{lead}</span>}
        {gap !== undefined && <span className="card-gap">{gap}</span>}
        {trend && (
          <span className="sr-only">
            , from {Math.min(...trend.series)} to {Math.max(...trend.series)} a day
          </span>
        )}
      </span>
      {trend && <Spark {...trend} />}
    </button>
  );
}
