import { useMemo } from 'react';

import { ApiError } from '../api/envelope';
import type { TaskRow } from '../api/types';
import { ActivitySquares } from '../charts/ActivitySquares';
import { Meters } from '../charts/Meters';
import { squareDays } from '../charts/squares';
import { trackedAgainstEstimate } from '../state/chartSet';
import type { ChartSet } from '../state/chartSet';
import { lastDays, WEEK_DAYS } from '../state/days';
import { elapsed } from '../state/due';
import { accountFor, burnUp, dailyCounts } from '../state/history';
import { Panel } from '../ui/primitives';
import { accountOf } from './account';
import { BurnUpPanel } from './BurnUpPanel';
import type { FlowRead } from './BurnUpPanel';
import { SelectButton } from './ChartViews';
import { FlowFigures } from './FlowFigures';

/**
 * The Flow tab (D328): the burn-up of the chosen weeks, three figures with
 * their trends, half a year of finished work a square a day, and the time on
 * each open task against its estimate. All of it is drawn from one set of
 * tasks and events, and every day in it from that set's own clock.
 */

/** The meters shown before the rest are only counted. */
const METERS_SHOWN = 6;

interface FlowProps {
  set: ChartSet;
  events: ChartSet['events'];
  /** The set's tasks in the chosen scope. */
  tasks: TaskRow[];
  /** What the scope is called, or null for every project. */
  scope: string | null;
  weeks: number;
  now: number;
  read: FlowRead;
  onSelect: (shortId: number) => void;
}

export function FlowView({ set, events, tasks, scope, weeks, now, read, onSelect }: FlowProps) {
  const { at } = set;
  const first = lastDays(at, weeks * WEEK_DAYS)[0]!;
  const whole = events === undefined || events instanceof ApiError || events.cut ? null : events.rows;
  const days = useMemo(() => (whole === null ? null : burnUp(tasks, whole, lastDays(at, weeks * WEEK_DAYS))), [at, tasks, weeks, whole]);
  const note = useMemo(
    // Which project a removed task was in cannot be told, so only the whole store can miss one.
    () => (whole === null ? null : accountOf(accountFor(tasks, whole, first, scope === null ? set.tasks : undefined))),
    [first, scope, set, tasks, whole],
  );
  return (
    <div className="flow">
      <BurnUpPanel days={days} events={events} at={at} read={read} first={first} weeks={weeks} scope={scope} note={note} />
      <FlowFigures tasks={tasks} days={days} weeks={weeks} at={at} />
      <Finished tasks={tasks} at={at} />
      <Limits tasks={tasks} at={at} now={now} onSelect={onSelect} />
    </div>
  );
}

function Finished({ tasks, at }: { tasks: TaskRow[]; at: number }) {
  const days = useMemo(() => squareDays(at), [at]);
  const counts = useMemo(() => dailyCounts(tasks.map((task) => (task.status === 'done' ? task.completed : null)), days), [days, tasks]);
  return (
    <Panel title="Activity" className="viz-panel" actions={<span className="panel-side">tasks finished, by day</span>}>
      <ActivitySquares days={days} counts={counts} now={at} />
    </Panel>
  );
}

const hours = (secs: number) => elapsed(secs * 1000);

function Limits({ tasks, at, now, onSelect }: { tasks: TaskRow[]; at: number; now: number; onSelect: (shortId: number) => void }) {
  const rows = useMemo(() => trackedAgainstEstimate(tasks, at, now), [at, now, tasks]);
  const more = rows.length - METERS_SHOWN;
  return (
    <Panel title="Time against estimate" className="viz-panel" actions={<span className="panel-side">open tasks</span>}>
      {rows.length === 0 ? (
        <p className="panel-none">No open task has both an estimate and time tracked on it.</p>
      ) : (
        <Meters
          rows={rows.slice(0, METERS_SHOWN).map(({ task, tracked, estimate }) => ({
            id: task.id,
            label: <SelectButton task={task} onSelect={onSelect} />,
            name: `Time tracked on #${task.short_id} against its estimate`,
            value: tracked,
            limit: estimate,
            format: hours,
            note: tracked > estimate ? `by ${hours(tracked - estimate)}` : `${hours(estimate - tracked)} left`,
          }))}
        />
      )}
      {more > 0 && <p className="panel-none">{more} more with time on them, all further from their limit.</p>}
      <p className="panel-none">A week goal and a limit on running tasks are not shown: tasqx does not store either yet.</p>
    </Panel>
  );
}
