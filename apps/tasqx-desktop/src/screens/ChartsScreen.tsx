import { useMemo } from 'react';

import { useConnection } from '../api';
import { ApiError } from '../api/envelope';
import { PanelError, SetAge } from '../charts/PanelError';
import { useRoute } from '../shell/router';
import type { Query } from '../shell/router';
import { useShortcuts } from '../shell/shortcuts';
import { loadCharts } from '../state/chartSet';
import type { ChartSet } from '../state/chartSet';
import { firstDay, WEEK_DAYS } from '../state/days';
import { isOpen } from '../state/open';
import { useStore } from '../state/store';
import { drawnAt, useHeld, useLiveRead } from '../state/useLiveRead';
import type { LiveRead } from '../state/useLiveRead';
import { useNow } from '../state/useNow';
import { EmptyState, Skeleton } from '../ui/primitives';
import { useListFocus } from '../ui/useListFocus';
import { ChartControls } from './ChartControls';
import { Dag, Treemap } from './ChartPictures';
import { CHART_MODES, modeOf, nameOf, openMode, optionOf, RANGES, scopeFrom, scopeOf, weeksOf } from './chartsRoute';
import { ChartTabs } from './ChartTabs';
import { FlowView } from './FlowView';
import { SkyView } from './SkyView';

/**
 * The Charts screen (#741, restyled in D328): flow, dependencies, shape and
 * sky, read through `task.list` and `event.list` only and kept in step with
 * the daemon's events. What is drawn is in the address (`chartsRoute.ts`).
 */

/** The Charts line in the top bar: what is in the picture. */
export function ChartsSummary({ query }: { query: Query }) {
  return (
    <>
      <span>{nameOf(scopeOf(query))}</span>
      {modeOf(query) === 'flow' && <span className="summary-drop">{RANGES.find((range) => range.weeks === weeksOf(query))!.label.toLowerCase()}</span>}
    </>
  );
}

/**
 * What every tab draws from (D328). The tasks are all tabs' and ranges', so
 * the last ones read show while others are on their way; the events are only
 * their own range's, which `first` says.
 */
function useChartSet(weeks: number | null, now: number) {
  const { store } = useStore();
  const live = useConnection().state.status === 'live';
  const shown = useHeld<ChartSet>('charts').data;
  // Offline the range stays the one that was read, past midnight too.
  const first = weeks === null ? null : firstDay(live ? now : (shown?.at ?? now), weeks * WEEK_DAYS);
  const read = useLiveRead<ChartSet>('charts', String(first), 'charts', (client) => {
    const { data: held } = store.reads.get<ChartSet>('charts');
    return loadCharts(client, first, held?.events === undefined || held.first !== first || held.events instanceof ApiError);
  });
  return { read, events: read.data?.first === first ? read.data?.events : undefined };
}

export function ChartsScreen() {
  const { query } = useRoute();
  const now = useNow(60_000);
  const mode = modeOf(query);
  const weeks = weeksOf(query);
  const { read, events } = useChartSet(mode === 'flow' ? weeks : null, now);
  const { data: set } = read;
  const { list, ...focus } = useListFocus<HTMLDivElement>();
  const option = optionOf(scopeOf(query));
  useShortcuts(useMemo(() => CHART_MODES.map(({ id }, at) => ({ keys: String(at + 1), run: () => openMode(id) })), []));
  return (
    <div className="screen screen-wide charts">
      <ChartTabs mode={mode} />
      <div role="tabpanel" id="chart-panel" aria-labelledby={`chart-tab-${mode}`} className="chart-panel" ref={list} {...focus}>
        <ChartControls tasks={set?.tasks ?? NONE} option={option} weeks={mode === 'flow' ? weeks : null} includeDone={query['done'] === '1'} />
        {set === undefined ? (
          <NoSet read={read} />
        ) : (
          <>
            <SetAge read={read} at={set.at} />
            <Picture set={set} events={events} read={read} query={query} option={option} now={drawnAt(read, now)} />
          </>
        )}
      </div>
    </div>
  );
}

const NONE: never[] = [];

interface PictureProps {
  set: ChartSet;
  events: ChartSet['events'];
  read: LiveRead<ChartSet>;
  query: Query;
  option: string;
  now: number;
}

/** Nothing read yet: why, or that it is on its way. */
function NoSet({ read }: { read: LiveRead<ChartSet> }) {
  const { state } = useConnection();
  if (read.error !== null) return <PanelError title="Could not load the charts" error={read.error} onRetry={read.retry} />;
  if (state.status === 'disconnected') return <EmptyState title="Not connected" message="Connect to the tasqx daemon to draw the charts." />;
  return (
    <div className="viz-loading" aria-busy="true">
      <Skeleton />
      <p>Reading the tasks…</p>
    </div>
  );
}

/** The chosen tab, of the chosen project's tasks. `events` are those of the range on screen, or none yet. */
function Picture({ set, events, read, query, option, now }: PictureProps) {
  const { store } = useStore();
  const select = (shortId: number) => void store.selectTask(shortId);
  const includeDone = query['done'] === '1';
  const { tasks } = set;
  const scoped = useMemo(() => tasks.filter((task) => option === 'all' || optionOf({ all: false, project: task.project }) === option), [option, tasks]);
  const shown = useMemo(() => scoped.filter((task) => includeDone || isOpen(task)), [scoped, includeDone]);
  const mode = modeOf(query);
  if (mode === 'dag') return <Dag tasks={shown} onSelect={select} />;
  if (mode === 'treemap') return <Treemap tasks={shown} onSelect={select} />;
  if (mode === 'sky') return <SkyView tasks={shown} view={`${option} ${includeDone}`} onSelect={select} />;
  return <FlowView set={set} events={events} tasks={scoped} scope={option === 'all' ? null : nameOf(scopeFrom(option))} weeks={weeksOf(query)} now={now} read={read} onSelect={select} />;
}
