import { useMemo } from 'react';
import type { ReactNode } from 'react';

import { useConnection, useRefresh } from '../api';
import { OPEN_FILTER, OVERDUE_FILTER } from '../api/baseline';
import { ApiError } from '../api/envelope';
import type { EventRow, TaskRow } from '../api/types';
import { DoneColumns } from '../charts/DoneColumns';
import { PanelError, StaleNote } from '../charts/PanelError';
import { ProjectBars } from '../charts/ProjectBars';
import type { ProjectLoad } from '../charts/ProjectBars';
import { Spark } from '../charts/Spark';
import { count as counted } from '../charts/scale';
import { formatRoute, navigate, useRoute } from '../shell/router';
import { useShortcuts } from '../shell/shortcuts';
import { activityItems, activityLine } from '../state/activity';
import type { ActivityItem, Names } from '../state/activity';
import { clock, elapsed, isOverdue } from '../state/due';
import { isOpen } from '../state/charts';
import { accountFor, burnUp, dailyCounts, doneFilter, lastDays, startOfDay, WEEK_DAYS } from '../state/history';
import type { Account } from '../state/history';
import { ACTIVITY_LIMIT, countCards, loadActivity, loadDash, PANEL_DAYS } from '../state/panels';
import type { ActivityData, DashSet } from '../state/panels';
import { relativeTime } from '../state/relative';
import { useStore } from '../state/store';
import type { Cards } from '../state/store';
import { DASH, useCards, useDashSet } from '../state/useCards';
import { useLiveRead } from '../state/useLiveRead';
import { useNow } from '../state/useNow';
import { Icon } from '../ui/icons';
import { Button, cx, ErrorState, Kbd, Panel, Skeleton } from '../ui/primitives';
import { screenRouteState, sortKeyOf, useRouteSync } from './route';
import { TaskTable } from './TaskTable';
import { DONE_LABEL } from './views';

/**
 * What is open, what is running, what is late (D328): six tiles, the head
 * of the working set, and beside it the load per project, what was finished per day and the
 * tail of the event log. The table is the Tasks table on a fixed `@working`
 * filter — the dashboard never pages, so the route's filter and page are the
 * screen's, not the query's.
 */

export type CardId = 'open' | 'active' | 'overdue' | 'blocked' | 'triage' | 'completed';

/** Each tile is a filter you can walk into, and the filter lists what the tile counts. */
export const CARDS: { id: CardId; label: string; filter: string }[] = [
  { id: 'open', label: 'Open', filter: OPEN_FILTER },
  { id: 'active', label: 'Running', filter: 'status:active' },
  { id: 'overdue', label: 'Overdue', filter: OVERDUE_FILTER },
  { id: 'blocked', label: 'Blocked', filter: '@blocked' },
  // D238: proposals waiting to be accepted, outside the working set.
  { id: 'triage', label: 'Triage', filter: 'status:triage' },
  {
    id: 'completed',
    label: DONE_LABEL,
    get filter() {
      return doneFilter();
    },
  },
];

export function openFilter(filter: string): void {
  navigate({ screen: 'tasks', query: { filter } });
}

/** Projects named before the rest become a link, so what was done stays in sight beside the queue. */
const PROJECTS_SHOWN = 5;
/** The queue is a preview at every width; the whole of it is one link away. */
const QUEUE_SHOWN = 8;

const signed = (n: number) => (n > 0 ? `+${n}` : n < 0 ? `−${-n}` : '±0');
const since = (at: string | null) => (at === null ? Number.NaN : Date.parse(at));

type TileFacts = {
  caption?: string;
  /** The task the caption is about. */
  lead?: string;
  trend?: { series: number[]; tone: 'mint' | 'sky'; shape: 'steps' | 'columns' };
  /** Why there is no trend where one belongs. */
  gap?: string;
};

/** Why the days before today cannot be drawn, or null when they can: a part is never drawn as the whole (D328). */
function historyGap({ cut, events }: DashSet): string | null {
  if (cut) return 'too many tasks for a trend';
  if (events instanceof ApiError) return 'history did not load';
  return events.cut ? 'too many changes for a trend' : null;
}

/** Open work at the end of each day, by the same replay as the burn-up on Charts; today is the tile's own count. */
function openFacts(set: DashSet, days: number[]): TileFacts {
  const gap = historyGap(set);
  if (gap !== null || set.events instanceof ApiError) return { gap: gap ?? undefined };
  const series = burnUp(set.tasks, set.events.rows, days).map((day) => day.active + day.waiting);
  return { caption: `${signed(series.at(-1)! - series[0]!)} in ${PANEL_DAYS} days`, trend: { series, tone: 'sky', shape: 'steps' } };
}

/** What each tile says under its figure. Every fact comes from the set the figure was counted in. */
function tileFacts(set: DashSet | undefined, now: number): Partial<Record<CardId, TileFacts>> {
  if (set === undefined) return {};
  if (set.cut) return { open: { gap: historyGap(set)! }, completed: { gap: historyGap(set)! } };
  const { tasks, at } = set;
  const days = lastDays(at, PANEL_DAYS);
  const first = (rows: TaskRow[], key: (row: TaskRow) => number) =>
    rows.reduce<TaskRow | undefined>((best, row) => (best === undefined || key(row) < key(best) ? row : best), undefined);
  const running = first(tasks.filter((row) => row.status === 'active' && row.active_since !== null), (row) => since(row.active_since));
  const late = first(tasks.filter((row) => isOverdue(row, at)), (row) => since(row.due));
  const blocked = first(tasks.filter((row) => row.blocked), (row) => -row.urgency);
  const done = dailyCounts(tasks.map((row) => row.completed), days);
  const sum = (part: number[]) => part.reduce((total, n) => total + n, 0);
  return {
    open: openFacts(set, days),
    active: running && { caption: `#${running.short_id} · ${elapsed(now - since(running.active_since))}`, lead: running.title },
    overdue: late && { caption: `#${late.short_id} · ${elapsed(at - since(late.due)).split(' ')[0]}`, lead: late.title },
    blocked: blocked && { caption: `#${blocked.short_id}`, lead: blocked.title },
    completed: {
      caption: `${signed(sum(done.slice(-WEEK_DAYS)) - sum(done.slice(0, -WEEK_DAYS)))} vs 7 days before`,
      trend: { series: done, tone: 'mint', shape: 'columns' },
    },
  };
}

/** What the open trend cannot vouch for, in words; null when it can for all of it. */
function caveat(set: DashSet | undefined): string | null {
  if (set === undefined || set.events instanceof ApiError || historyGap(set) !== null) return null;
  return accountOf(accountFor(set.tasks, set.events.rows, lastDays(set.at, PANEL_DAYS)[0]!, set.tasks));
}

/** The tasks a chart of earlier days cannot vouch for, said once beside it (D328). */
export function accountOf({ unexplained, imported }: Account): string | null {
  const said: string[] = [];
  if (unexplained > 0)
    said.push(`The log does not explain ${counted(unexplained, 'task')} in these days: removed since, or dated by a clock that was off.`);
  if (imported > 0) said.push(`${counted(imported, 'imported task')} ${imported === 1 ? 'is' : 'are'} drawn as now, without a history to go by.`);
  return said.length === 0 ? null : said.join(' ');
}

function Tiles({ cards, set, now }: { cards: Cards; set: DashSet | undefined; now: number }) {
  const { state } = useStore();
  const refresh = useRefresh();
  const facts = useMemo(() => tileFacts(set, now), [set, now]);
  const note = useMemo(() => caveat(set), [set]);
  const { error, data: summary } = state.summary;
  // A count that is not in yet is a placeholder, never a zero.
  const loading = set === undefined && (state.summary.loading || summary.report === null);

  if (error !== null && summary.report === null && set === undefined) return <ErrorState title="Could not load the summary" error={error} onRetry={refresh} />;
  const tiles = (
    <div className="card-row">
      {CARDS.map((card) => {
        const count = cards[card.id];
        const { caption, lead, trend, gap } = facts[card.id] ?? {};
        const nothing = !loading && count === 0;
        return (
          <button
            type="button"
            className={cx('card', trend && 'card-bleed')}
            key={card.id}
            aria-label={loading ? card.label : `${count} ${card.label}`}
            aria-describedby={`tile-${card.id}`}
            aria-busy={loading || undefined}
            onClick={() => openFilter(card.filter)}
          >
            <span className={cx('card-value', !nothing && `card-value-${card.id}`)}>{loading ? <Skeleton width="3ch" /> : count}</span>
            <span className="card-label">{card.label}</span>
            <span className="card-facts" id={`tile-${card.id}`}>
              <span className="card-caption">{caption ?? (card.id === 'triage' && count > 0 ? 'to sort' : nothing ? 'none' : ' ')}</span>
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
      })}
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

function SkeletonLines({ rows }: { rows: number }) {
  return (
    <div className="panel-skeleton" aria-busy="true">
      {Array.from({ length: rows }, (_, row) => (
        <Skeleton key={row} width={`${92 - ((row * 17) % 30)}%`} />
      ))}
    </div>
  );
}

/** Open work per project, the fullest first. */
export function projectLoads(tasks: TaskRow[], at: number): ProjectLoad[] {
  const loads = new Map<string | null, ProjectLoad>();
  for (const row of tasks.filter(isOpen)) {
    const load = loads.get(row.project) ?? { project: row.project, open: 0, blocked: 0, late: 0 };
    loads.set(row.project, load);
    load.open += 1;
    if (row.blocked) load.blocked += 1;
    if (isOverdue(row, at)) load.late += 1;
  }
  return [...loads.values()].sort((a, b) => b.open - a.open || (a.project ?? '~').localeCompare(b.project ?? '~'));
}

const TOO_MANY = <p className="panel-none">More than 10,000 tasks: too many to count here.</p>;

function Projects({ set }: { set: DashSet }) {
  const loads = useMemo(() => projectLoads(set.tasks, set.at), [set]);
  if (set.cut) return TOO_MANY;
  if (loads.length === 0) return <p className="panel-none">No open work in any project.</p>;
  const more = loads.length - PROJECTS_SHOWN;
  return (
    <>
      <ProjectBars rows={loads.slice(0, PROJECTS_SHOWN)} />
      {more > 0 && (
        <a className="panel-link" href={formatRoute({ screen: 'projects', query: {} })}>
          {more} more with open work →
        </a>
      )}
    </>
  );
}

function DonePerDay({ set }: { set: DashSet }) {
  const days = useMemo(() => lastDays(set.at, PANEL_DAYS), [set]);
  const counts = useMemo(() => dailyCounts(set.tasks.map((row) => row.completed), days), [set, days]);
  if (set.cut) return TOO_MANY;
  if (counts.every((n) => n === 0)) return <p className="panel-none">Nothing was finished in the last {PANEL_DAYS} days.</p>;
  return (
    <>
      <DoneColumns days={days} counts={counts} now={set.at} />
      <p className="panel-none">The average is of the {PANEL_DAYS - 1} days before today.</p>
    </>
  );
}

/** `12m`, `3h`, `14:05` earlier today, `2d ago`: short, because the sentence needs the room. */
function when(ts: string, now: number): string {
  const at = Date.parse(ts);
  if (now - at < 3_600_000) return elapsed(now - at);
  return at >= startOfDay(now) ? clock(at) : relativeTime(ts, now).relative;
}

function Activity({ now }: { now: number }) {
  const { state, store } = useStore();
  const read = useLiveRead('activity', 'activity', (client) => {
    const held = store.reads.get<ActivityData>('activity').data?.tasks;
    // A short id never changes, so a row on the page or the tail before this one names it for good.
    return loadActivity(client, new Map([...(held ?? []), ...store.getState().tasks.data.map((row) => [row.id, row.short_id] as const)]));
  });
  const projects = useMemo(() => new Map(state.projects.data.map((project) => [project.id, project.name])), [state.projects.data]);
  return (
    <DashPanel title="Activity" side="newest first" read={read} asked={`event.list limit=${ACTIVITY_LIMIT}`} failed="Could not load the activity" skeleton={6} stale>
      {(data) =>
        data.events.length === 0 ? (
          <p className="panel-none">Nothing yet. Changes to tasks, notes and projects show up here.</p>
        ) : (
          <ul className="activity-list">
            {activityItems(data.events, ACTIVITY_LIMIT).map((item) => (
              <ActivityRow key={item.events[0]!.id} item={item} names={{ tasks: data.tasks, projects }} now={now} />
            ))}
          </ul>
        )
      }
    </DashPanel>
  );
}

const KINDS: Record<string, string> = { task: 'task', project: 'project', note: 'note' };

/** One event as a sentence, or a run of imports as one line that opens on what they were. */
function ActivityRow({ item, names, now }: { item: ActivityItem; names: Names; now: number }) {
  const [event] = item.events as [EventRow, ...EventRow[]];
  const line = activityLine(event, names);
  const many = item.events.length > 1;
  return (
    <li className="activity-item" title={many ? undefined : `${line.text} · ${relativeTime(event.ts, now).absolute}`}>
      <Icon name={line.icon} />
      {many ? (
        <details className="activity-group">
          <summary>
            Imported {item.more && 'at least '}
            {counted(item.events.length, KINDS[event.entity] ?? 'item')}
          </summary>
          <p>{item.events.map((one) => activityLine(one, names).text.replace(/^Imported /, '')).join(', ')}</p>
          {item.more && <p>The panel reads the last {ACTIVITY_LIMIT} changes; the import may go on before them.</p>}
        </details>
      ) : (
        <span className="activity-text">{line.text}</span>
      )}
      <time className="activity-when" dateTime={event.ts}>
        {when(event.ts, now)}
      </time>
    </li>
  );
}

/** One side panel: its own loading and failed states, so one failure leaves the others standing. `stale`: it reads for itself, so it says itself when a newer answer did not come. */
function DashPanel<T>({
  title,
  side,
  read,
  asked,
  failed,
  skeleton,
  stale = false,
  children,
}: {
  title: string;
  side?: ReactNode;
  read: ReturnType<typeof useLiveRead<T>>;
  asked: string;
  failed: string;
  skeleton: number;
  stale?: boolean;
  children: (data: T) => ReactNode;
}) {
  return (
    <Panel title={title} className="dash-panel" actions={side !== undefined && <span className="panel-side">{side}</span>}>
      {read.data !== undefined ? (
        <>
          {stale && <StaleNote error={read.error} onRetry={read.retry} />}
          {children(read.data)}
        </>
      ) : read.error !== null && !read.loading ? (
        <PanelError title={failed} asked={asked} error={read.error} onRetry={read.retry} />
      ) : (
        <SkeletonLines rows={skeleton} />
      )}
    </Panel>
  );
}

const FIRST_STEPS: [string, string][] = [
  ['Add a first task here, or from any terminal:', 'tasqx add "Ship the pricing page" project:website due:fri'],
  ['Give your agents a memory to search:', 'tasqx memory import docs/'],
  ['Connect Claude Code, Codex or another MCP client:', 'tasqx setup'],
];

/** A store with no task in it at all: what to do first, instead of six zeros. */
function FirstRun() {
  const add = () => navigate({ screen: 'tasks', query: {} });
  useShortcuts(useMemo(() => [{ keys: 'n', run: add }], []));
  return (
    <div className="screen screen-wide">
      <div className="first-run">
        <h2>Nothing to track yet</h2>
        <p>tasqx keeps your tasks, your project memory and what your agents did. Start with any of these; the dashboard fills in as you go.</p>
        <div className="empty-actions">
          <Button variant="primary" aria-keyshortcuts="n" onClick={add}>
            <Icon name="plus" />
            Add a task <Kbd keys="n" />
          </Button>
          <Button onClick={() => navigate({ screen: 'memory', query: {} })}>
            <Icon name="memory" />
            Memory
          </Button>
        </div>
        <ol className="first-steps">
          {FIRST_STEPS.map(([why, command]) => (
            <li key={command}>
              {why}
              <code className="cli-sample">
                <span className="cli-prompt" aria-hidden="true">
                  ${' '}
                </span>
                {command}
              </code>
            </li>
          ))}
        </ol>
      </div>
    </div>
  );
}

/** `by urgency`: the order the table is in, which its headers can change. */
const orderOf = (sort: string[]): string => {
  const key = sortKeyOf(sort[0] ?? '') ?? 'urgency';
  return `by ${key === 'short_id' ? 'ID' : key}`;
};

export function DashboardScreen() {
  const route = useRoute();
  useRouteSync(screenRouteState(route)!);
  const { state, store } = useStore();
  const now = useNow(30_000);
  const read = useLiveRead<DashSet>(DASH, 'charts', (client) => {
    const held = store.reads.get<DashSet>(DASH).data;
    return loadDash(client, held !== undefined && !(held.events instanceof ApiError));
  });
  const set = read.data;
  const cards = useCards();
  const current = useDashSet();
  const { status } = useConnection().state;
  const { tasks, taskPage } = state;

  if (taskPage.store_empty && !tasks.loading && tasks.error === null) return <FirstRun />;

  const { total } = taskPage;
  return (
    <div className="screen screen-wide dash">
      {set !== undefined && <StaleNote error={read.error} from={clock(set.at)} onRetry={read.retry} />}
      <Tiles cards={cards} set={current} now={now} />
      {/* Live, the newer set is a moment away; without the daemon the difference stays. */}
      {set !== current && status !== 'live' && <p className="panel-none">Projects and done per day are as they were at {clock(set!.at)}.</p>}
      <div className="dash-body">
        <section className="dash-queue" aria-labelledby="dash-queue">
          <header className="dash-head">
            <h2 className="dash-title" id="dash-queue">
              Queue
            </h2>
            <span className="panel-side">{orderOf(state.route.sort)}</span>
          </header>
          <TaskTable label="Working set" limit={QUEUE_SHOWN} />
          <a className="panel-link" href={formatRoute({ screen: 'tasks', query: {} })}>
            {total > 0 ? `All ${counted(total, 'task')} →` : 'Tasks →'}
          </a>
        </section>
        <div className="dash-side">
          <DashPanel title="Projects" side="open tasks" read={read} asked="task.list" failed="Could not load the projects" skeleton={5}>
            {(data) => <Projects set={data} />}
          </DashPanel>
          <DashPanel title="Done per day" side={`${set === undefined || set.cut ? cards.completed : countCards(set).completed} in the last 7 days`} read={read} asked="task.list" failed="Could not load what was done" skeleton={5}>
            {(data) => <DonePerDay set={data} />}
          </DashPanel>
          <Activity now={now} />
        </div>
      </div>
    </div>
  );
}
