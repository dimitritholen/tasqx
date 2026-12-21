import { useMemo } from 'react';
import type { ReactNode } from 'react';

import { useRefresh } from '../api';
import { COMPLETED_FILTER, OPEN_FILTER } from '../api/baseline';
import type { EventRow, TaskRow } from '../api/types';
import { DoneColumns } from '../charts/DoneColumns';
import { PanelError, StaleNote } from '../charts/PanelError';
import { ProjectBars } from '../charts/ProjectBars';
import type { ProjectLoad } from '../charts/ProjectBars';
import { Spark } from '../charts/Spark';
import { formatRoute, navigate, useRoute } from '../shell/router';
import { useShortcuts } from '../shell/shortcuts';
import { activityLine } from '../state/activity';
import { clock, elapsed } from '../state/due';
import { dailyCounts, lastDays, openTrend, startOfDay } from '../state/history';
import { ACTIVITY_LIMIT, FINISHED_FILTER, loadActivity, loadEvents, loadTasks, PANEL_DAYS } from '../state/panels';
import type { Rows } from '../state/panels';
import { relativeTime } from '../state/relative';
import { selectCards, useStore } from '../state/store';
import type { Cards } from '../state/store';
import { useLiveRead } from '../state/useLiveRead';
import { useNow } from '../state/useNow';
import { Icon } from '../ui/icons';
import { Button, cx, ErrorState, Kbd, Panel, Skeleton } from '../ui/primitives';
import { screenRouteState, useRouteSync } from './route';
import { TaskTable } from './TaskTable';

/**
 * What is open, what is running, what is late (D328): six tiles, the working
 * set, and beside it the load per project, what was finished per day and the
 * tail of the event log. The table is the Tasks table on a fixed `@working`
 * filter — the dashboard never pages, so the route's filter and page are the
 * screen's, not the query's.
 */

export type CardId = 'open' | 'active' | 'overdue' | 'blocked' | 'triage' | 'completed';

/** Each tile is a filter you can walk into, and the filter lists what the tile counts. */
export const CARDS: { id: CardId; label: string; filter: string }[] = [
  { id: 'open', label: 'Open', filter: OPEN_FILTER },
  { id: 'active', label: 'Running', filter: 'status:active' },
  { id: 'overdue', label: 'Overdue', filter: `due.before:now (${OPEN_FILTER})` },
  { id: 'blocked', label: 'Blocked', filter: '@blocked' },
  // D238: proposals waiting to be accepted, outside the working set.
  { id: 'triage', label: 'Triage', filter: 'status:triage' },
  { id: 'completed', label: 'Done this week', filter: COMPLETED_FILTER },
];

export function openFilter(filter: string): void {
  navigate({ screen: 'tasks', query: { filter } });
}

const DAY = 86_400_000;
/** Projects named before the rest become a link to the Projects screen. */
const PROJECTS_SHOWN = 8;

const signed = (n: number) => (n > 0 ? `+${n}` : n < 0 ? `−${-n}` : '±0');
const since = (at: string | null) => (at === null ? Number.NaN : Date.parse(at));
const isLate = (row: TaskRow, now: number) => since(row.due) < now;

type TileFacts = {
  caption?: string;
  /** The task the caption is about. */
  lead?: string;
  trend?: { series: number[]; tone: 'mint' | 'sky' };
  /** Said where a trend would be, because the store keeps none. */
  gap?: string;
};

/** The three reads the tiles draw on; each may be in flight or have failed on its own. */
interface TileReads {
  open: ReturnType<typeof useLiveRead<Rows<TaskRow>>>;
  finished: ReturnType<typeof useLiveRead<Rows<TaskRow>>>;
  events: ReturnType<typeof useLiveRead<Rows<EventRow>>>;
}

/** Fourteen days of open counts need all three reads, whole and from the same moment. */
function openFacts({ open, finished, events }: TileReads, days: number[]): TileFacts {
  if ([open, finished, events].some((read) => read.error !== null)) return { gap: 'history did not load' };
  if (!open.data || !finished.data || !events.data) return {};
  if (open.data.cut || finished.data.cut || events.data.cut) return { gap: 'too many tasks to draw' };
  const trend = openTrend([...open.data.rows, ...finished.data.rows], events.data.rows, days);
  return { caption: `${signed(trend.at(-1)! - trend[0]!)} in 14 days`, trend: { series: trend, tone: 'sky' } };
}

/** What each tile says under its figure. Every fact comes from a row or an event that was read. */
function tileFacts(reads: TileReads, now: number): Record<CardId, TileFacts> {
  const days = lastDays(now, PANEL_DAYS);
  const first = (rows: TaskRow[], key: (row: TaskRow) => number) =>
    rows.reduce<TaskRow | undefined>((best, row) => (best === undefined || key(row) < key(best) ? row : best), undefined);
  const open = reads.open.data?.rows ?? [];
  const running = first(open.filter((row) => row.status === 'active' && row.active_since !== null), (row) => since(row.active_since));
  const late = first(open.filter((row) => isLate(row, now)), (row) => since(row.due));
  const blocked = first(open.filter((row) => row.blocked), (row) => row.short_id);
  const done = reads.finished.data?.cut ? undefined : reads.finished.data?.rows;
  // The tile counts seven times 24 hours, so what it is compared with does too.
  const finished = (done ?? []).map((row) => now - since(row.completed));
  const [recent, before] = [finished.filter((age) => age < 7 * DAY).length, finished.filter((age) => age >= 7 * DAY && age < 14 * DAY).length];
  return {
    open: openFacts(reads, days),
    active: running === undefined ? {} : { caption: `#${running.short_id} · ${elapsed(now - since(running.active_since))}`, lead: running.title },
    overdue: { ...(late && { caption: `#${late.short_id} · ${elapsed(now - since(late.due)).split(' ')[0]}`, lead: late.title }), gap: 'no daily history kept' },
    blocked: { ...(blocked && { caption: `#${blocked.short_id}`, lead: blocked.title }), gap: 'no daily history kept' },
    triage: {},
    completed:
      done === undefined
        ? {}
        : { caption: `${signed(recent - before)} vs last`, trend: { series: dailyCounts(done.map((row) => row.completed), days), tone: 'mint' } },
  };
}

function Tiles({ cards, reads, now }: { cards: Cards; reads: TileReads; now: number }) {
  const { state } = useStore();
  const refresh = useRefresh();
  const { open, finished, events } = reads;
  const facts = useMemo(() => tileFacts({ open, finished, events }, now), [open, finished, events, now]);
  const { error, data: summary } = state.summary;
  // A count that is not in yet is a placeholder, never a zero.
  const loading = state.summary.loading || summary.report === null;

  if (error !== null && summary.report === null) return <ErrorState title="Could not load the summary" error={error} onRetry={refresh} />;
  return (
    <div className="card-row">
      {CARDS.map((card) => {
        const count = cards[card.id];
        const { caption, lead, trend, gap } = facts[card.id];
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
            </span>
            {trend && <Spark series={trend.series} tone={trend.tone} />}
          </button>
        );
      })}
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
export function projectLoads(open: TaskRow[], now: number): ProjectLoad[] {
  const loads = new Map<string | null, ProjectLoad>();
  for (const row of open) {
    const load = loads.get(row.project) ?? { project: row.project, open: 0, blocked: 0, late: 0 };
    loads.set(row.project, load);
    load.open += 1;
    if (row.blocked) load.blocked += 1;
    if (isLate(row, now)) load.late += 1;
  }
  return [...loads.values()].sort((a, b) => b.open - a.open || (a.project ?? '~').localeCompare(b.project ?? '~'));
}

function Projects({ data, now }: { data: Rows<TaskRow>; now: number }) {
  const loads = useMemo(() => projectLoads(data.rows, now), [data, now]);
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
      {data.cut && <p className="panel-none">Counted from the first 10,000 open tasks.</p>}
    </>
  );
}

function DonePerDay({ data, today }: { data: Rows<TaskRow>; today: number }) {
  const days = useMemo(() => lastDays(today, PANEL_DAYS), [today]);
  const counts = useMemo(() => dailyCounts(data.rows.map((row) => row.completed), days), [data, days]);
  if (counts.every((count) => count === 0)) return <p className="panel-none">Nothing was finished in the last {PANEL_DAYS} days.</p>;
  return (
    <>
      <DoneColumns days={days} counts={counts} now={today} />
      {data.cut && <p className="panel-none">Counted from the first 10,000 finished tasks.</p>}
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
    const held = store.reads.get<{ tasks: Map<string, number | null> }>('activity').data?.tasks;
    // A short id never changes, so a row on the page or an earlier answer names it for good.
    return loadActivity(client, new Map([...(held ?? []), ...store.getState().tasks.data.map((row) => [row.id, row.short_id] as const)]));
  });
  const projects = useMemo(() => new Map(state.projects.data.map((project) => [project.id, project.name])), [state.projects.data]);
  return (
    <DashPanel title="Activity" side="newest first" read={read} asked={`event.list limit=${ACTIVITY_LIMIT}`} failed="Could not load the activity" skeleton={6}>
      {(data) =>
        data.events.length === 0 ? (
          <p className="panel-none">Nothing yet. Changes to tasks, notes and projects show up here.</p>
        ) : (
          <ul className="activity-list">
            {data.events.map((event) => {
              const line = activityLine(event, { tasks: data.tasks, projects });
              return (
                <li className="activity-item" key={event.id} title={`${line.text} · ${relativeTime(event.ts, now).absolute}`}>
                  <Icon name={line.icon} />
                  <span className="activity-text">{line.text}</span>
                  <time className="activity-when" dateTime={event.ts}>
                    {when(event.ts, now)}
                  </time>
                </li>
              );
            })}
          </ul>
        )
      }
    </DashPanel>
  );
}

/** One side panel: its own loading, failed and could-not-refresh states, so one failure leaves the others standing. */
function DashPanel<T>({
  title,
  side,
  read,
  asked,
  failed,
  skeleton,
  children,
}: {
  title: string;
  side?: ReactNode;
  read: ReturnType<typeof useLiveRead<T>>;
  asked: string;
  failed: string;
  skeleton: number;
  children: (data: T) => ReactNode;
}) {
  return (
    <Panel title={title} className="dash-panel" actions={side !== undefined && <span className="panel-side">{side}</span>}>
      {read.data !== undefined ? (
        <>
          <StaleNote error={read.error} onRetry={read.retry} />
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

export function DashboardScreen() {
  const route = useRoute();
  useRouteSync(screenRouteState(route)!);
  const { state } = useStore();
  const now = useNow(30_000);
  const today = startOfDay(now);
  const open = useLiveRead('dash-open', 'charts', (client) => loadTasks(client, OPEN_FILTER));
  const finished = useLiveRead('dash-finished', 'charts', (client) => loadTasks(client, FINISHED_FILTER));
  const events = useLiveRead('dash-events', 'charts', (client) => loadEvents(client));
  const cards = selectCards(state);
  const { tasks, taskPage, summary } = state;

  if (taskPage.store_empty && !tasks.loading && tasks.error === null) return <FirstRun />;

  const done = summary.data.report === null ? undefined : `${cards.completed} this week`;
  const { total } = taskPage;
  return (
    <div className="screen screen-wide dash">
      <Tiles cards={cards} reads={{ open, finished, events }} now={now} />
      <div className="dash-body">
        <section className="dash-queue" aria-labelledby="dash-queue">
          <header className="dash-head">
            <h2 className="dash-title" id="dash-queue">
              Queue
            </h2>
            <span className="panel-side">ready to work on</span>
            <a className="panel-link" href={formatRoute({ screen: 'tasks', query: {} })}>
              {total > 0 ? `All ${total} ready →` : 'Tasks →'}
            </a>
          </header>
          <TaskTable label="Working set" />
        </section>
        <div className="dash-side">
          <DashPanel title="Projects" side="open tasks" read={open} asked="task.list open tasks" failed="Could not load the projects" skeleton={5}>
            {(data) => <Projects data={data} now={now} />}
          </DashPanel>
          <DashPanel title="Done per day" side={done} read={finished} asked={`task.list ${FINISHED_FILTER}`} failed="Could not load what was done" skeleton={5}>
            {(data) => <DonePerDay data={data} today={today} />}
          </DashPanel>
          <Activity now={now} />
        </div>
      </div>
    </div>
  );
}
