import type { ConnectionState } from '../api/connection';
import type { TaskRow } from '../api/types';
import { clock, dueDay, elapsed } from '../state/due';
import type { Cards } from '../state/store';
import { useNow } from '../state/useNow';
import { Icon } from '../ui/icons';
import { cx } from '../ui/primitives';
import type { NavCount, SavedView } from './AppShell';
import type { Several } from '../state/selection';
import type { KeyHint } from './KeyStrip';
import { formatRoute } from './router';
import type { Screen } from './router';
import { filterQuery, SAVED_VIEWS, viewOf } from '../screens/views';

/**
 * What the shell shows around a screen, derived from the store and the
 * connection and nothing else (D307): a count appears only where a read
 * already supplies it, and data no read supplies is left out, not made up.
 */

export function navCounts(cards: Cards, projects: number): Partial<Record<Screen, NavCount>> {
  const counts: Partial<Record<Screen, NavCount>> = {};
  if (cards.overdue > 0) counts.dashboard = { count: cards.overdue, noun: 'overdue', warn: true };
  // What the link opens, which leaves out blocked, waiting and backlog tasks: the open total is the dashboard's.
  if (cards.working > 0) counts.tasks = { count: cards.working, noun: 'to work on' };
  if (projects > 0) counts.projects = { count: projects, noun: projects === 1 ? 'project' : 'projects' };
  return counts;
}

/** `counted` is false until the window has a copy: no count beats a made-up 0. */
export function savedViews(cards: Cards, screen: Screen, filter: string | undefined, counted = true): SavedView[] {
  const current = screen === 'tasks' ? viewOf(filter ?? '@working')?.id : SAVED_VIEWS.find((view) => view.screen === screen)?.id;
  // Working is the Tasks link itself; the sidebar lists the others under it.
  return SAVED_VIEWS.filter((view) => view.id !== 'working').map((view) => ({
    id: view.id,
    label: view.label,
    href: formatRoute(view.screen === undefined ? { screen: 'tasks', query: filterQuery(view.filter) } : { screen: view.screen, query: {} }),
    count: view.count === undefined || !counted ? undefined : cards[view.count],
    current: current === view.id,
  }));
}

/**
 * Each running task with its own Stop (core allows several). `active` says how
 * many run in all: a timer that is not among `running` is counted, never invented.
 */
export function RunningCard({
  running,
  active,
  now,
  stands,
  writable,
  onStop,
}: {
  running: TaskRow[];
  active: number;
  now: number;
  /** Set when `now` is the last time this was known to be so. */
  stands: boolean;
  writable: boolean;
  onStop: (row: TaskRow) => void;
}) {
  if (active === 0) return null;
  const lead = running[0];
  return (
    <section className={cx('running-card', stands && 'running-card-seen')} aria-label={`Running, ${active}`}>
      <div className="running-top">
        <Icon name="play" />
        <span className="running-label">{stands ? `Last seen ${clock(now)}` : `Running · ${active}`}</span>
        {lead && <span className="running-clock">{elapsed(now - Date.parse(lead.active_since!))}</span>}
      </div>
      {running.map((row) => (
        <div className="running-task" key={row.short_id}>
          <a className="running-title" href={formatRoute({ screen: 'tasks', query: { sel: String(row.short_id) } })}>
            <span className="running-id">#{row.short_id}</span>
            {row.title}
          </a>
          <div className="running-meta">
            {row.due !== null && <span>due {dueDay(row.due, now)}</span>}
            <button
              type="button"
              className="icon-btn running-stop"
              aria-label={`Stop #${row.short_id}`}
              title={`Stop #${row.short_id}`}
              disabled={!writable || stands}
              onClick={() => onStop(row)}
            >
              <Icon name="stop" />
            </button>
          </div>
        </div>
      ))}
      {active > running.length && (
        <a className="running-more" href={formatRoute({ screen: 'tasks', query: { filter: 'status:active' } })}>
          {running.length === 0
            ? `Show ${active === 1 ? 'the running task' : `the ${active} running`}`
            : `${active - running.length} more running`}
        </a>
      )}
    </section>
  );
}

/**
 * The connection at the sidebar's foot. The word is the controller's own
 * status, which the e2e harness and the tauri smoke wait on.
 */
export function ConnectionLine({ state }: { state: ConnectionState }) {
  const tone = state.status === 'live' ? 'live' : state.status === 'synchronizing' ? 'sync' : 'off';
  const qualifier =
    state.status === 'live' ? 'this machine' : state.stopped ? 'stopped' : state.status === 'synchronizing' ? 'catching up' : 'retrying';
  return (
    <span className="connection-line" title={state.socket ?? undefined}>
      <span className={cx('conn-dot', `conn-dot-${tone}`)} aria-hidden="true" />
      <span className="connection-words">
        <span data-testid="connection-status">{state.status}</span>
        <span className="connection-qualifier"> · {qualifier}</span>
      </span>
    </span>
  );
}

/** The strip's right side: the connection in a few words, and the app's own version. */
export function StripStatus({ state, version }: { state: ConnectionState; version: string }) {
  const now = useNow(1000);
  if (state.status === 'live') {
    return (
      <>
        <span className="strip-live">● live</span>
        <span>tasqx {version}</span>
      </>
    );
  }
  if (state.status === 'synchronizing') return <span>synchronising…</span>;
  if (state.stopped) {
    return (
      <>
        <span className="strip-warn">○ offline · stopped</span>
        <span>
          <b>r</b>try again
        </span>
      </>
    );
  }
  const seconds = state.nextRetryAt === null ? null : Math.max(0, Math.ceil((state.nextRetryAt - now) / 1000));
  return (
    <>
      <span className="strip-warn">○ offline</span>
      {seconds !== null && <span aria-hidden="true">next try {seconds} s</span>}
      <span>
        <b>r</b>retry
      </span>
    </>
  );
}

/** "Working view · 14 tasks · 1 overdue · ▶ 1 running": whole facts, each from a read. */
export function TasksSummary({
  filter,
  total,
  loading,
  failed,
  counts,
}: {
  filter: string;
  total: number;
  loading: boolean;
  /** The read failed, or could not be made: `total` is then none, or that of the list before it. */
  failed: boolean;
  /** Of the same list; null while they are not known. */
  counts: { overdue: number; running: number } | null;
}) {
  if (loading && total === 0) return <span>loading…</span>;
  const view = viewOf(filter);
  return (
    <>
      <span>{view === undefined ? 'Custom view' : `${view.label} view`}</span>
      {!failed && (
        <span>
          {total} {total === 1 ? 'task' : 'tasks'}
        </span>
      )}
      {!failed && counts !== null && <LateAndRunning {...counts} />}
    </>
  );
}

function LateAndRunning({ overdue, running }: { overdue: number; running: number }) {
  return (
    <>
      {overdue > 0 && (
        <span className="summary-drop">
          <b>{overdue} overdue</b>
        </span>
      )}
      {running > 0 && <span className="summary-run summary-drop">▶ {running} running</span>}
    </>
  );
}

/** The dashboard's line in the top bar (D307): what is open, overdue and running. */
export function DashboardSummary({ cards }: { cards: Cards }) {
  return (
    <>
      <span>{cards.open} open</span>
      <LateAndRunning overdue={cards.overdue} running={cards.active} />
    </>
  );
}

/** What the task pane answers besides the row keys; its own buttons show them, so the strip does not (D329). */
const PANE_KEYS: KeyHint[] = [
  { keys: 'e', label: 'edit the task in the pane', write: true, sheet: true },
  { keys: 'a', label: 'annotate the task in the pane', write: true, sheet: true },
];

/** How several rows are selected (D397). The strip has no room for them. */
const SELECT_KEYS: KeyHint[] = [
  { keys: 'mod+click', label: 'add a task to the selection, or take it out', sheet: true },
  { keys: 'Shift click', label: 'select up to there', sheet: true },
  { keys: 'Shift ↑↓', label: 'select more or fewer', sheet: true },
  { keys: 'mod+↑↓', label: 'move without selecting', sheet: true },
  { keys: 'Space', label: 'select this row too, or take it out', sheet: true },
  { keys: 'mod+a', label: 'select all that the filter gives, on every page', sheet: true },
];

/** What the keys do while several rows are selected. Esc is then the screen's, before it closes the pane. */
const SEVERAL_KEYS: KeyHint[] = [
  { keys: 'Esc', label: 'clear the selection', esc: true },
  { keys: 'd', label: 'complete the selection', write: true },
  { keys: '↵', label: 'change' },
  { keys: '?', label: 'keys' },
  ...SELECT_KEYS,
];

/** Each screen's keys as the strip and the ? sheet show them. Write keys leave the strip while offline.
 *  `chart`: the arrows of the chart that has the focus, last because the strip drops keys from the end. */
export function screenKeys(screen: Screen, chart?: KeyHint[], selection: Several['at'] = 'none'): KeyHint[] {
  if (chart) return [...screenKeys(screen), ...chart];
  if (selection === 'reading') return [{ keys: 'Esc', label: 'stop selecting', esc: true }];
  if (selection === 'asking') return [{ keys: 'Esc', label: 'close the question', esc: true }];
  if (selection === 'several') return SEVERAL_KEYS;
  if (screen === 'tasks') {
    return [
      { keys: 'j/k', label: 'move' },
      { keys: '↵', label: 'read' },
      { keys: '/', label: 'filter' },
      { keys: 'n', label: 'new', write: true },
      { keys: 's', label: 'start/stop row', write: true },
      { keys: 'd', label: 'done', write: true },
      { keys: '[ ]', label: 'page' },
      { keys: '?', label: 'keys' },
      ...SELECT_KEYS,
      ...PANE_KEYS,
    ];
  }
  if (screen === 'triage') {
    return [
      { keys: 'j/k', label: 'move' },
      { keys: 'y', label: 'accept', write: true },
      { keys: 'x', label: 'decline', write: true },
      { keys: 'u', label: 'duplicate of', write: true },
      { keys: '?', label: 'keys' },
      ...PANE_KEYS,
    ];
  }
  if (screen === 'dashboard') {
    return [
      { keys: 'j/k', label: 'move' },
      { keys: '↵', label: 'read' },
      { keys: '?', label: 'keys' },
      ...PANE_KEYS,
    ];
  }
  if (screen === 'charts') {
    return [
      { keys: '1–4', label: 'chart' },
      { keys: '?', label: 'keys' },
    ];
  }
  return [
    // Ctrl on a Mac too, where ⌘ does the same.
    ...(screen === 'graph' ? [{ keys: 'Ctrl wheel', label: 'zoom' }] : []),
    { keys: 'mod+k', label: 'search' },
    { keys: 'r', label: 'refresh' },
    { keys: '?', label: 'keys' },
  ];
}
