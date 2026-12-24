import { useState } from 'react';
import type { ReactNode } from 'react';

import { useConnection } from '../api';
import type { TaskDetail } from '../api/types';
import { calendarDay, dueDate, dueDay, elapsed, isOverdue } from '../state/due';
import { paneKey } from '../state/paneFields';
import { durationMs, formatDuration, relativeTime } from '../state/relative';
import { useStore } from '../state/store';
import { useNow } from '../state/useNow';
import { cx } from '../ui/primitives';
import { useWrites } from './paneWrites';
import { When } from './TaskTable';
import { TaskTags } from './TaskTags';

/** The task's facts, and the clock they are read by (D329). */

/** Run times and "in 1h" move by the minute; a finer clock would only re-render. */
const TICK_MS = 15_000;

/** The clock the pane reads: stopped at the moment the daemon was last heard, while offline. */
export function usePaneClock(): { now: number; since: number | null } {
  const { state } = useConnection();
  const now = useNow(TICK_MS);
  const since = state.status === 'live' ? null : state.offlineSince;
  return { now: since ?? now, since };
}

function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <>
      <dt>{label}</dt>
      <dd>{children}</dd>
    </>
  );
}

/** A date as the table spells it, and how far off it is. */
function DateFact({
  label,
  iso,
  now,
  deadline = false,
  danger = false,
  past = false,
}: {
  label: string;
  iso: string | null;
  now: number;
  /** Without a time it is that date everywhere; any other date is a moment, on the day it falls on here. */
  deadline?: boolean;
  danger?: boolean;
  /** A date that is only looked up: how long ago it was says nothing. */
  past?: boolean;
}) {
  if (iso === null) return null;
  const at = Date.parse(iso);
  const { relative, absolute } = relativeTime(iso, now);
  return (
    <Fact label={label}>
      <span className={cx('mono', danger && 'cell-danger')} title={(deadline ? dueDate(iso) : null) ?? absolute}>
        {Number.isNaN(at) ? iso : deadline ? dueDay(iso, now) : calendarDay(at, now)}
      </span>
      {!past && !Number.isNaN(at) && <span className="muted"> · {relative}</span>}
    </Fact>
  );
}

/** The daemon's total already counts the running clock, as it stood when the task was read. */
function Tracked({ task, now }: { task: TaskDetail; now: number }) {
  const [read, setRead] = useState({ task, at: now });
  if (read.task !== task) setRead({ task, at: now });
  const total = durationMs(task.tracked);
  const started = task.active_since === null ? NaN : Date.parse(task.active_since);
  if (Number.isNaN(started) || total === null) return <span className="mono">{formatDuration(task.tracked)}</span>;
  return (
    <span className="mono">
      {elapsed(total + Math.max(0, now - read.at))}
      <span className="muted"> · this run {elapsed(now - started)}</span>
    </span>
  );
}

/** Only what the task has: a date nobody set is left out, not drawn as a dash. */
export function TaskFacts({ task }: { task: TaskDetail }) {
  const { now } = usePaneClock();
  const { state } = useStore();
  const { offers } = useWrites();
  // A tag typed before the daemon stopped taking them is still there to copy.
  const typed = state.paneText[paneKey(task.id, 'tag')] !== undefined;
  return (
    <div className="pane-s">
      <dl className="pane-facts">
        {/* D236: only a live claim is answered, so a row here is always one. */}
        {task.claimed_by != null && (
          <Fact label="Claimed">
            {task.claimed_by} until <When iso={task.claim_expires ?? null} />
          </Fact>
        )}
        {task.project !== null && <Fact label="Project">{task.project}</Fact>}
        <DateFact label="Due" iso={task.due} now={now} deadline danger={isOverdue(task, now)} />
        <DateFact label="Scheduled" iso={task.scheduled} now={now} />
        <DateFact label="Wait" iso={task.wait} now={now} />
        {task.estimate !== null && (
          <Fact label="Estimate">
            <span className="mono">{formatDuration(task.estimate)}</span>
          </Fact>
        )}
        <Fact label="Tracked">
          <Tracked task={task} now={now} />
        </Fact>
        {(task.tags.length > 0 || typed || offers('tag.add')) && (
          <Fact label="Tags">
            <TaskTags task={task} />
          </Fact>
        )}
        <DateFact label="Created" iso={task.created} now={now} past />
      </dl>
    </div>
  );
}
