import { useMemo } from 'react';

import { useConnection } from '../api';
import { ApiError } from '../api/envelope';
import { PanelError, StaleNote } from '../charts/PanelError';
import { useRoute } from '../shell/router';
import type { Query } from '../shell/router';
import { useShortcuts } from '../shell/shortcuts';
import { loadCharts } from '../state/chartSet';
import type { ChartSet } from '../state/chartSet';
import { lastDays, WEEK_DAYS } from '../state/days';
import { clock } from '../state/due';
import type { Read } from '../state/liveReads';
import { isOpen } from '../state/open';
import { useStore } from '../state/store';
import { useHeld, useLiveRead } from '../state/useLiveRead';
import { useNow } from '../state/useNow';
import { EmptyState, Skeleton } from '../ui/primitives';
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

const TASKS_KEY = 'charts';

/** The chosen tab's set, kept whole: with the flow, the tasks and the events of its days (D328). */
function useChartSet(first: number | null) {
  const { store } = useStore();
  const key = first === null ? TASKS_KEY : `${TASKS_KEY}:${first}`;
  const read = useLiveRead<ChartSet>(key, 'charts', async (client) => {
    const held = store.reads.get<ChartSet>(key).data;
    const set = await loadCharts(client, first, held?.events !== undefined && !(held.events instanceof ApiError));
    // The tasks are every tab's, so another tab or range has something to show while its own set is read.
    if (first !== null) store.reads.keep(TASKS_KEY, set);
    return set;
  });
  const tasks = useHeld<ChartSet>(TASKS_KEY).data;
  return { read, set: read.data, tasksOnly: tasks };
}

export function ChartsScreen() {
  const { query } = useRoute();
  const now = useNow(60_000);
  const mode = modeOf(query);
  const weeks = weeksOf(query);
  const { read, set, tasksOnly } = useChartSet(mode === 'flow' ? lastDays(now, weeks * WEEK_DAYS)[0]! : null);
  const shown = set ?? tasksOnly;
  useShortcuts(useMemo(() => CHART_MODES.map(({ id }, at) => ({ keys: String(at + 1), run: () => openMode(id) })), []));
  return (
    <div className="screen screen-wide charts">
      <ChartTabs mode={mode} />
      <div role="tabpanel" id="chart-panel" aria-labelledby={`chart-tab-${mode}`} className="chart-panel">
        <ChartControls tasks={shown?.tasks ?? NONE} option={optionOf(scopeOf(query))} weeks={mode === 'flow' ? weeks : null} includeDone={query['done'] === '1'} />
        {set !== undefined && <StaleNote error={read.error} from={clock(set.at)} onRetry={read.retry} />}
        {shown === undefined ? <NoSet read={read} /> : <Picture set={shown} read={read} query={query} option={optionOf(scopeOf(query))} now={now} />}
      </div>
    </div>
  );
}

const NONE: never[] = [];
type ChartRead = Read<ChartSet> & { retry: () => void };

/** Nothing read yet: why, or that it is on its way. */
function NoSet({ read }: { read: ChartRead }) {
  const { state } = useConnection();
  if (read.error !== null && !read.loading) return <PanelError title="Could not load the charts" asked="task.list" error={read.error} onRetry={read.retry} />;
  if (state.status === 'disconnected') return <EmptyState title="Not connected" message="Connect to the tasqx daemon to draw the charts." />;
  return (
    <div className="viz-loading" aria-busy="true">
      <Skeleton />
      <p>Reading the tasks…</p>
    </div>
  );
}

/** The chosen tab, of the chosen project's tasks. */
function Picture({ set, read, query, option, now }: { set: ChartSet; read: ChartRead; query: Query; option: string; now: number }) {
  const { store } = useStore();
  const select = (shortId: number) => void store.selectTask(shortId);
  const includeDone = query['done'] === '1';
  const { tasks } = set;
  const scoped = useMemo(() => tasks.filter((task) => option === 'all' || optionOf({ all: false, project: task.project }) === option), [option, tasks]);
  const shown = useMemo(() => scoped.filter((task) => includeDone || isOpen(task)), [scoped, includeDone]);
  const mode = modeOf(query);
  if (mode === 'dag') return <Dag tasks={shown} onSelect={select} />;
  if (mode === 'treemap') return <Treemap tasks={shown} onSelect={select} />;
  if (mode === 'sky') return <SkyView tasks={shown} onSelect={select} />;
  return <FlowView set={set} tasks={scoped} scope={option === 'all' ? null : nameOf(scopeFrom(option))} weeks={weeksOf(query)} now={now} read={read} onSelect={select} />;
}
