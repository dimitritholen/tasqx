import { useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { CSSProperties, KeyboardEvent as ReactKeyboardEvent, ReactNode } from 'react';

import { useConnection, useRefresh } from '../api';
import { isRefusedQuery } from '../api/baseline';
import type { TaskRow } from '../api/types';
import { usePane } from '../shell/pane';
import { dueCell, URGENCY_FULL, urgencyBand, urgencyCells } from '../state/due';
import { relativeTime } from '../state/relative';
import { useNow, usePageStopped } from '../state/useNow';
import { useStore } from '../state/store';
import { cx, EmptyState, ErrorState, Pill, Skeleton } from '../ui/primitives';
import type { Status } from '../ui/primitives';
import { setSelection, setSort, sortKeyOf, toggleSort } from './route';
import type { SortKey } from './route';
import { ContextLine, Rail, Tags } from './TaskCells';
import { useListEntry } from './useListEntry';

/**
 * The one task table: the dashboard's working set and the Tasks page are the
 * same rows out of the same store slice, because the route decides which page
 * the store holds. It never reads a task of its own — a `task.get` per row is
 * exactly what D160 forbids — so every column comes from the `task.list` row.
 *
 * Its look is the TUI queue's (D307, after D117): a state rail, the id, the
 * title, then project, tags, the urgency cell and a whole deadline. It is
 * fitted to its own container, not the window: tags drop first, then the
 * project, then the gauge, and the deadline cell never gives way.
 */

/** Urgency runs 0–19, but 12 is "overdue" and the gauge is read against that (D1). */
export const URGENCY_MAX = URGENCY_FULL;

/** Enough rows to fill a pane while the first page is in flight. */
const SKELETON_ROWS = 8;

type Column = { key: string; label: string; className: string; sort?: SortKey };

const COLUMNS: Column[] = [
  { key: 'rail', label: 'State', className: 'cell-rail' },
  { key: 'short_id', label: 'ID', className: 'cell-id', sort: 'short_id' },
  { key: 'title', label: 'Task', className: 'cell-title', sort: 'title' },
  { key: 'project', label: 'Project', className: 'cell-proj' },
  { key: 'tags', label: 'Tags', className: 'cell-tags' },
  { key: 'urgency', label: 'Urgency', className: 'cell-urg', sort: 'urgency' },
  { key: 'due', label: 'Due', className: 'cell-due', sort: 'due' },
];

/** D160's semantic colours. A status this build never heard of reads muted. */
const STATUS_PILL: Record<string, Status> = {
  backlog: 'backlog',
  pending: 'pending',
  active: 'active',
  done: 'done',
  // Cancelled is not a state to be drawn to; muted, like pending.
  cancelled: 'pending',
};

export function urgencySteps(urgency: number): number {
  return Math.max(0, Math.min(4, Math.ceil((urgency / URGENCY_MAX) * 4)));
}

/**
 * The house-style urgency cell (§5–§6): the priority letter, a four-cell gauge
 * full at 12 and the figure, coloured by band. It is one meter to a screen
 * reader, read as its letter and figure.
 */
export function UrgencyMeter({ urgency, priority = null }: { urgency: number; priority?: string | null }) {
  const text = urgency.toFixed(1);
  const letter = priority ?? '–';
  return (
    <span
      className={cx('urg', `urg-${urgencyBand(urgency)}`)}
      role="meter"
      aria-label="Urgency"
      aria-valuemin={0}
      aria-valuemax={URGENCY_MAX}
      aria-valuenow={Math.min(urgency, URGENCY_MAX)}
      aria-valuetext={priority === null ? text : `${priority} ${text}`}
      title={`urgency ${text}`}
    >
      <span className="urg-p" aria-hidden="true">
        {letter}
      </span>
      <span className="gauge" aria-hidden="true">
        {urgencyCells(urgency).map((fill, cell) => (
          <i key={cell} style={{ '--fill': fill } as CSSProperties} />
        ))}
      </span>
      <span className="urg-fig" aria-hidden="true">
        {text}
      </span>
    </span>
  );
}

export function StatusPill({ status }: { status: string }) {
  return <Pill status={STATUS_PILL[status] ?? 'pending'}>{status}</Pill>;
}

export function PriorityPill({ priority }: { priority: string | null }) {
  if (priority === null) return <Dash />;
  return <Pill status={priority === 'H' ? 'warning' : 'pending'}>{priority}</Pill>;
}

/** An empty column, so a row never has a hole in it. */
export function Dash() {
  return <span className="muted">—</span>;
}

/** A date as the inspector reads it: relative in mono, the instant in the tooltip. */
export function When({ iso, danger }: { iso: string | null; danger?: boolean }) {
  const { relative, absolute } = relativeTime(iso);
  return (
    <span className={cx('mono', danger && 'cell-danger')} title={absolute || undefined}>
      {relative}
    </span>
  );
}

function SkeletonRows() {
  return (
    <>
      {Array.from({ length: SKELETON_ROWS }, (_, row) => (
        <div className="task-row" role="row" key={row} aria-hidden="true">
          {COLUMNS.map((column) => (
            <span className={column.className} role="gridcell" key={column.key}>
              {column.key === 'title' && <Skeleton width={`${50 + ((row * 37) % 40)}%`} />}
              {column.key === 'short_id' && <Skeleton width="3ch" />}
              {column.key === 'urgency' && <Skeleton width="10ch" />}
            </span>
          ))}
        </div>
      ))}
    </>
  );
}

/** Rows a screen read itself, with the time to read them by. */
export type OwnRows = { rows: TaskRow[]; now: number };

/**
 * The table and its in-table states. `empty` is what the screen shows when the
 * page came back with nothing, because only the screen knows whether that is
 * an empty store or a filter that excludes everything. `preview` shows the
 * first `limit` rows only, of `own` where the dashboard's set is in.
 */
export function TaskTable({ label, empty, preview }: { label: string; empty?: ReactNode; preview?: { limit: number; own?: OwnRows } }) {
  const { state } = useStore();
  const { state: connection } = useConnection();
  const refresh = useRefresh();
  const pane = usePane();
  const [focused, setFocused] = useState(0);
  const rowRefs = useRef<(HTMLDivElement | null)[]>([]);

  const { limit, own } = preview ?? {};
  const clock = useNow(30_000);
  const stopped = usePageStopped();
  const now = own?.now ?? stopped ?? clock;
  const { data, error, loading } = own === undefined ? state.tasks : { data: own.rows, error: null, loading: false };
  const rows = useMemo(() => data.slice(0, limit), [data, limit]);
  const { sel, sort } = state.route;
  const term = sort[0] ?? '';
  // The list's one Tab stop is the selected row when it is on this page, so
  // Tab into the list lands where row commands act (D307); else the last row
  // that had focus.
  const selIndex = rows.findIndex((row) => row.short_id === sel);
  const stop = selIndex >= 0 ? selIndex : rows.length === 0 ? -1 : Math.min(focused, rows.length - 1);
  // Before the first copy lands the table is loading, not empty: with no
  // connection yet, "no tasks" would be a claim about the store nobody read.
  const noCopy = connection.status !== 'live' && state.summary.data.report === null;
  const skeleton = error === null && (loading || noCopy) && rows.length === 0;

  useListEntry(rowRefs, () => selIndex);

  // An event can take the focused row off the list (D307). The browser then
  // drops focus on the body, where no list key works: it goes to the row now
  // in that place instead, or to the screen when none is left.
  const held = useRef<{ id: number; at: number } | null>(null);
  useLayoutEffect(() => {
    const was = held.current;
    if (was === null || rows.some((row) => row.short_id === was.id)) return;
    held.current = null;
    if (document.activeElement !== document.body) return;
    const next = rowRefs.current[Math.min(was.at, rows.length - 1)];
    (next ?? document.getElementById('main-content'))?.focus();
  }, [rows]);

  function onKeyDown(event: ReactKeyboardEvent<HTMLDivElement>): void {
    // A chord with Ctrl, ⌘ or Alt is the shell's (mod+k), never a list step.
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    // Only a focused row drives the table; a header's sort button keeps Enter.
    if (!(event.target instanceof HTMLDivElement) || event.target.getAttribute('role') !== 'row') return;
    // Steps start from the row that has focus, wherever the Tab stop is.
    const at = rowRefs.current.indexOf(event.target);
    if (at < 0) return;
    if (event.key === 'Enter') {
      event.preventDefault();
      const row = rows[at];
      if (row === undefined) return;
      setSelection(row.short_id);
      // Enter reads the row: it opens the pane, and Esc brings focus back here.
      pane.open(event.target);
      return;
    }
    const step = event.key === 'j' || event.key === 'ArrowDown' ? 1 : event.key === 'k' || event.key === 'ArrowUp' ? -1 : 0;
    if (step === 0) return;
    event.preventDefault();
    const next = Math.max(0, Math.min(rows.length - 1, at + step));
    setFocused(next);
    // Focus and selection move together (roving tabindex, one Tab stop).
    const row = rows[next];
    if (row !== undefined && row.short_id !== sel) setSelection(row.short_id);
    rowRefs.current[next]?.focus();
  }

  // A refused filter is not a failed load: Retry would be refused the same way,
  // and the screen that owns the field says so there (D307).
  const saidByField = empty !== undefined && isRefusedQuery(error);
  if (error !== null && rows.length === 0 && !saidByField) {
    return <ErrorState title="Could not load tasks" error={error} onRetry={refresh} />;
  }
  if (!skeleton && rows.length === 0) {
    if (empty !== undefined) return <>{empty}</>;
    // The dashboard answers an empty store itself (D328), so a table without a
    // screen of its own is only ever empty because of its filter.
    return <EmptyState title="Nothing in this list" message="The store has tasks; this filter excludes all of them." />;
  }

  return (
    <div className="task-table-wrap">
      <div
        className="task-table"
        role="grid"
        aria-label={label}
        data-row-actions
        aria-rowcount={(own?.rows.length ?? state.taskPage.total) + 1}
        aria-busy={loading || connection.stale || undefined}
        onKeyDown={onKeyDown}
      >
        <div className="task-row task-head" role="row" aria-rowindex={1}>
          {COLUMNS.map((column) => {
            const key = column.sort;
            const active = key !== undefined && sortKeyOf(term) === key;
            return (
              <span
                className={cx(column.className, active && 'sorted')}
                role="columnheader"
                key={column.key}
                aria-sort={active ? (term.startsWith('-') ? 'descending' : 'ascending') : 'none'}
              >
                {key === undefined ? (
                  <span className={column.key === 'rail' ? 'sr-only' : undefined}>{column.label}</span>
                ) : (
                  <button type="button" className="sort-btn" onClick={() => setSort(toggleSort(sort, key))}>
                    {column.label}
                    {active && <span aria-hidden="true">{term.startsWith('-') ? ' ↓' : ' ↑'}</span>}
                  </button>
                )}
              </span>
            );
          })}
        </div>
        {skeleton && <SkeletonRows />}
        {!skeleton &&
          rows.map((row, at) => {
            const selected = row.short_id === sel;
            const due = dueCell(row, now);
            return (
              <div
                className={cx('task-row', selected && !pane.shown && 'task-row-open')}
                role="row"
                key={row.short_id}
                ref={(node) => {
                  rowRefs.current[at] = node;
                }}
                aria-rowindex={state.taskPage.offset + at + 2}
                aria-selected={selected}
                data-short-id={row.short_id}
                data-task-id={row.id}
                tabIndex={at === Math.max(stop, 0) ? 0 : -1}
                onClick={() => setSelection(row.short_id)}
                onFocus={() => {
                  held.current = { id: row.short_id, at };
                  setFocused(at);
                }}
                onBlur={() => void (held.current = null)}
              >
                <span className="cell-rail" role="gridcell">
                  <Rail row={row} now={now} />
                </span>
                <span className="cell-id" role="gridcell">
                  {row.short_id}
                </span>
                <span className="cell-title" role="gridcell" title={row.title}>
                  {row.title}
                </span>
                <span className="cell-proj" role="gridcell">
                  {row.project ?? ''}
                </span>
                <span className="cell-tags" role="gridcell">
                  <Tags tags={row.tags} />
                </span>
                <span className="cell-urg" role="gridcell">
                  <UrgencyMeter urgency={row.urgency} priority={row.priority} />
                </span>
                <span className={cx('cell-due', `due-${due.tone}`)} role="gridcell" title={row.due ?? undefined}>
                  {due.text}
                </span>
                {selected && !pane.shown && <ContextLine row={row} detail={state.selected.data} now={now} columns={COLUMNS.length} />}
              </div>
            );
          })}
      </div>
    </div>
  );
}
