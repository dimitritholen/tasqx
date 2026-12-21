import { lazy, Suspense, useMemo, useRef, useState } from 'react';
import type { KeyboardEvent } from 'react';

import { useConnection } from '../api';
import { ApiError } from '../api/envelope';
import type { TaskRow } from '../api/types';
import { PanelError, StaleNote } from '../charts/PanelError';
import { updateQuery, useRoute } from '../shell/router';
import type { Query } from '../shell/router';
import { useShortcuts } from '../shell/shortcuts';
import { useTheme } from '../shell/theme';
import { buildDag, buildSky, buildTreemap, isOpen, layoutDag, layoutTreemap, loadCharts, NO_PROJECT } from '../state/charts';
import type { ChartSet } from '../state/charts';
import { clock } from '../state/due';
import { lastDays, WEEK_DAYS } from '../state/history';
import { useStore } from '../state/store';
import { useHeld, useLiveRead } from '../state/useLiveRead';
import { useNow } from '../state/useNow';
import { EmptyState, Skeleton } from '../ui/primitives';
import { DagChart, Figure, SelectButton, TreemapChart } from './ChartViews';
import { FlowView, QUARTER } from './FlowView';
import { hasWebGL } from './GraphCanvas';
import type { SkyColors } from './SkyChart';

/**
 * The Charts screen (#741, restyled in D328): flow, dependencies, shape and
 * sky, read through `task.list` and `event.list` only and kept in step with
 * the daemon's events. The tab, the project, the weeks and the include-done
 * switch live in the hash query like every other screen's state, so a chart is
 * a link.
 */

export const CHART_MODES = [
  { id: 'dag', label: 'Dependencies', hint: 'DAG' },
  { id: 'treemap', label: 'Shape', hint: 'treemap' },
  { id: 'flow', label: 'Flow', hint: 'burn-up' },
  { id: 'sky', label: 'Sky', hint: '3D' },
] as const;
type Mode = (typeof CHART_MODES)[number]['id'];
/** What the screen opens on; the address leaves it out. */
const FIRST: Mode = 'flow';

/** An unknown tab, and the flow's old name, are the first one. */
export const modeOf = (query: Query): Mode => CHART_MODES.find((mode) => mode.id === query['chart'])?.id ?? FIRST;
const openMode = (id: Mode) => updateQuery({ chart: id === FIRST ? null : id });

const RANGES = [
  { weeks: 4, label: '4 weeks' },
  { weeks: 8, label: '8 weeks' },
  { weeks: QUARTER, label: 'Quarter' },
];
const DEFAULT_WEEKS = 8;
const weeksOf = (query: Query): number => RANGES.find((range) => String(range.weeks) === query['weeks'])?.weeks ?? DEFAULT_WEEKS;
const setWeeks = (weeks: number) => updateQuery({ weeks: weeks === DEFAULT_WEEKS ? null : String(weeks) });

/**
 * Which tasks are in the picture. Any text can be a project's name, so "all"
 * and "no project" are never one: they are the absence of the `project` key
 * and a key of their own.
 */
type Scope = { all: true } | { all: false; project: string | null };
const scopeOf = (query: Query): Scope => {
  if (query['unassigned'] === '1') return { all: false, project: null };
  return query['project'] === undefined ? { all: true } : { all: false, project: query['project'] };
};
const setScope = (scope: Scope) =>
  updateQuery({ project: scope.all ? null : scope.project, unassigned: !scope.all && scope.project === null ? '1' : null });
const nameOf = (scope: Scope): string => (scope.all ? 'all projects' : (scope.project ?? NO_PROJECT));

/** A select's values are text: a project's is marked as one, so its name cannot be read as another option. */
const optionOf = (scope: Scope): string => (scope.all ? 'all' : scope.project === null ? 'none' : `=${scope.project}`);
const scopeFrom = (option: string): Scope => (option === 'all' ? { all: true } : { all: false, project: option === 'none' ? null : option.slice(1) });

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

/** The tabs as one Tab stop: the arrows walk them, and the one walked to opens. */
function Tabs({ mode }: { mode: Mode }) {
  const list = useRef<HTMLDivElement>(null);
  function onKeyDown(event: KeyboardEvent): void {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const at = CHART_MODES.findIndex((item) => item.id === mode);
    const last = CHART_MODES.length - 1;
    const next = { ArrowLeft: at === 0 ? last : at - 1, ArrowRight: at === last ? 0 : at + 1, Home: 0, End: last }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    openMode(CHART_MODES[next]!.id);
    list.current?.querySelectorAll<HTMLElement>('[role=tab]')[next]?.focus();
  }
  return (
    <div role="tablist" aria-label="Chart" className="chart-tabs" ref={list} onKeyDown={onKeyDown}>
      {CHART_MODES.map((item, at) => (
        <button
          key={item.id}
          type="button"
          role="tab"
          id={`chart-tab-${item.id}`}
          className="chart-tab"
          aria-selected={item.id === mode}
          aria-controls="chart-panel"
          tabIndex={item.id === mode ? 0 : -1}
          aria-keyshortcuts={String(at + 1)}
          onClick={() => openMode(item.id)}
        >
          {item.label} <span className="chart-hint">{item.hint}</span>
        </button>
      ))}
    </div>
  );
}

export function ChartsScreen() {
  const { state: connection } = useConnection();
  const { query } = useRoute();
  const { store } = useStore();
  const now = useNow(60_000);
  const select = (shortId: number) => void store.selectTask(shortId);
  const mode = modeOf(query);
  const weeks = weeksOf(query);
  const option = optionOf(scopeOf(query));
  const everything = option === 'all';
  const includeDone = query['done'] === '1';
  const first = lastDays(now, weeks * WEEK_DAYS)[0]!;
  const { read, set, tasksOnly } = useChartSet(mode === 'flow' ? first : null);
  const shownSet = set ?? tasksOnly;
  const tasks = shownSet?.tasks;
  useShortcuts(useMemo(() => CHART_MODES.map(({ id }, at) => ({ keys: String(at + 1), run: () => openMode(id) })), []));

  const options = useMemo(() => {
    const all = (tasks ?? []).map((task) => optionOf({ all: false, project: task.project }));
    // The chosen one stays on the list while its tasks load, or once it has none.
    const named = new Set([...all, option]);
    named.delete('all');
    return [...named].sort();
  }, [option, tasks]);
  const scoped = useMemo(() => (tasks ?? []).filter((task) => everything || optionOf({ all: false, project: task.project }) === option), [everything, option, tasks]);
  const shown = useMemo(() => scoped.filter((task) => includeDone || isOpen(task)), [scoped, includeDone]);

  function body() {
    if (shownSet === undefined) {
      if (read.error !== null && !read.loading)
        return <PanelError title="Could not load the charts" asked="task.list" error={read.error} onRetry={read.retry} />;
      if (connection.status === 'disconnected')
        return <EmptyState title="Not connected" message="Connect to the tasqx daemon to draw the charts." />;
      return (
        <div className="viz-loading" aria-busy="true">
          <Skeleton />
          <p>Reading the tasks…</p>
        </div>
      );
    }
    if (mode === 'dag') return <Dag tasks={shown} onSelect={select} />;
    if (mode === 'treemap') return <Treemap tasks={shown} onSelect={select} />;
    if (mode === 'sky') return <Sky tasks={shown} onSelect={select} />;
    return (
      <FlowView set={shownSet} tasks={scoped} scope={everything ? null : nameOf(scopeFrom(option))} weeks={weeks} now={now} read={read} onWeeks={setWeeks} onSelect={select} />
    );
  }

  return (
    <div className="screen screen-wide charts">
      <Tabs mode={mode} />
      <div role="tabpanel" id="chart-panel" aria-labelledby={`chart-tab-${mode}`} className="chart-panel">
        <div className="chart-controls">
          <label className="chart-project">
            Project
            <select value={option} onChange={(event) => setScope(scopeFrom(event.target.value))}>
              <option value="all">All</option>
              {options.map((value) => (
                <option key={value} value={value}>
                  {nameOf(scopeFrom(value))}
                </option>
              ))}
            </select>
          </label>
          {mode === 'flow' ? (
            <div role="group" aria-label="Time" className="segments">
              {RANGES.map((range) => (
                <button key={range.weeks} type="button" aria-pressed={range.weeks === weeks} onClick={() => setWeeks(range.weeks)}>
                  {range.label}
                </button>
              ))}
            </div>
          ) : (
            <label className="chart-toggle">
              <input type="checkbox" checked={includeDone} onChange={(event) => updateQuery({ done: event.target.checked ? '1' : null })} /> Include closed and proposed
            </label>
          )}
        </div>
        {set !== undefined && <StaleNote error={read.error} from={clock(set.at)} onRetry={read.retry} />}
        {body()}
      </div>
    </div>
  );
}

function Dag({ tasks, onSelect }: { tasks: TaskRow[]; onSelect(shortId: number): void }) {
  const layout = useMemo(() => layoutDag(buildDag(tasks)), [tasks]);
  if (layout.nodes.length === 0)
    return <EmptyState title="No dependencies" message="No task in this selection depends on, or blocks, another." />;
  return (
    <>
      <p className="viz-legend">
        <span>
          <i className="edge-key edge-key-open" aria-hidden="true" /> dashed: the blocker is still open
        </span>
        <span>
          <i className="edge-key edge-key-critical" aria-hidden="true" /> thick: the longest chain of open work
        </span>
      </p>
      <DagChart layout={layout} onSelect={onSelect} />
    </>
  );
}

function Treemap({ tasks, onSelect }: { tasks: TaskRow[]; onSelect(shortId: number): void }) {
  const root = useMemo(() => layoutTreemap(buildTreemap(tasks), 1000, 600), [tasks]);
  if (tasks.length === 0) return <EmptyState title="No tasks" message="Nothing to draw for this selection." />;
  return (
    <>
      <p className="viz-says">Area is the estimate, or 30 minutes when there is none. The stronger the colour, the more urgent.</p>
      <TreemapChart root={root} onSelect={onSelect} />
    </>
  );
}

// Its own chunk: three.js loads only when the Sky is opened.
const SkyChart = lazy(() => import('./SkyChart'));

function skyColors(): SkyColors {
  const style = getComputedStyle(document.documentElement);
  const token = (name: string, fallback: string) => style.getPropertyValue(name).trim() || fallback;
  const muted = token('--color-muted', '#98A2B3');
  return {
    star: token('--color-warning', '#FFD60A'),
    status: {
      backlog: token('--color-purple', '#BF5AF2'),
      pending: muted,
      active: token('--color-accent', '#6AC4DC'),
      done: token('--color-success', '#32D74B'),
      cancelled: token('--color-border', '#2A313A'),
    },
    orbit: token('--color-border', '#2A313A'),
    open: token('--color-danger', '#FF453A'),
    closed: muted,
  };
}

function Sky({ tasks, onSelect }: { tasks: TaskRow[]; onSelect(shortId: number): void }) {
  const theme = useTheme();
  const data = useMemo(() => buildSky(tasks), [tasks]);
  // The tokens are read off the live document, so a theme change re-reads them.
  const colors = useMemo(() => (void theme, skyColors()), [theme]);
  const [failed, setFailed] = useState<string | null>(null);
  if (tasks.length === 0) return <EmptyState title="No tasks" message="Nothing to draw for this selection." />;
  const title = `Sky: ${tasks.length} tasks around ${data.nodes.length - tasks.length} project stars`;
  return (
    <>
      <p className="viz-says">Stars are projects; a task is bigger the more urgent it is. Moving dots run from an open blocker to what it blocks.</p>
      <Figure
        id="sky"
        title={title}
        table={
          <table aria-label="Tasks">
            <thead>
              <tr>
                <th scope="col">Task</th>
                <th scope="col">Project</th>
                <th scope="col">Status</th>
                <th scope="col">Urgency</th>
              </tr>
            </thead>
            <tbody>
              {tasks.map((task) => (
                <tr key={task.short_id}>
                  <td>
                    <SelectButton task={task} onSelect={onSelect} />
                  </td>
                  <td>{task.project ?? NO_PROJECT}</td>
                  <td>{task.status}</td>
                  <td>{task.urgency.toFixed(1)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        }
      >
        {hasWebGL() && failed === null ? (
          <Suspense fallback={<Skeleton />}>
            <div className="sky-frame" role="img" aria-label={title}>
              <SkyChart data={data} colors={colors} onSelect={onSelect} onFailed={setFailed} />
            </div>
          </Suspense>
        ) : (
          <EmptyState title="3D view unavailable" message={failed ?? 'This window has no WebGL. The data table below lists the same tasks.'} />
        )}
      </Figure>
    </>
  );
}
