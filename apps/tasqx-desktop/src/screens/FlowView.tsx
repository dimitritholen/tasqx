import { useMemo } from 'react';
import type { ReactNode } from 'react';

import { ApiError } from '../api/envelope';
import type { TaskRow } from '../api/types';
import { ActivitySquares, squareDays } from '../charts/ActivitySquares';
import { BurnUpChart } from '../charts/BurnUpChart';
import { DataTable } from '../charts/ChartFrame';
import { Meters } from '../charts/Meters';
import { PanelError } from '../charts/PanelError';
import { Spark } from '../charts/Spark';
import { calendarDay, elapsed } from '../state/due';
import { trackedAgainstEstimate } from '../state/charts';
import type { ChartSet } from '../state/charts';
import { accountFor, addDays, burnUp, dailyCounts, lastDays, medianLead, WEEK_DAYS } from '../state/history';
import type { BurnDay } from '../state/history';
import type { Read } from '../state/liveReads';
import { Button, cx, Panel, Skeleton } from '../ui/primitives';
import { SelectButton } from './ChartViews';
import { accountOf } from './DashboardScreen';

/**
 * The Flow tab (D328): the burn-up of the chosen weeks, three figures with
 * their trends, half a year of finished work a square a day, and the time on
 * each open task against its estimate. All of it is drawn from one set of
 * tasks and events, and every day in it from that set's own clock.
 */

/** The meters shown before the rest are only counted. */
const METERS_SHOWN = 6;
export const QUARTER = 13;

export function FlowView({
  set,
  tasks,
  scope,
  weeks,
  now,
  read,
  onWeeks,
  onSelect,
}: {
  set: ChartSet;
  /** The set's tasks in the chosen scope. */
  tasks: TaskRow[];
  /** What the scope is called, or null for every project. */
  scope: string | null;
  weeks: number;
  now: number;
  read: Read<ChartSet> & { retry: () => void };
  onWeeks: (weeks: number) => void;
  onSelect: (shortId: number) => void;
}) {
  const { at, events } = set;
  const first = lastDays(at, weeks * WEEK_DAYS)[0]!;
  const whole = events === undefined || events instanceof ApiError || events.cut ? null : events.rows;
  const days = useMemo(() => (whole === null ? null : burnUp(tasks, whole, lastDays(at, weeks * WEEK_DAYS))), [at, tasks, weeks, whole]);
  const note = useMemo(
    // Which project a removed task was in cannot be told, so only the whole store can miss one.
    () => (whole === null ? null : accountOf(accountFor(tasks, whole, first, scope === null ? set.tasks : undefined))),
    [first, scope, set, tasks, whole],
  );

  function burnUpPanel(): ReactNode {
    if (days !== null) return <BurnUp days={days} at={at} weeks={weeks} note={note} onWeeks={onWeeks} />;
    const error = events instanceof ApiError ? events : read.error;
    if (error !== null && !read.loading)
      return (
        <PanelError
          title="Could not load the history"
          asked={`event.list entity=task from=${new Date(first).toISOString().slice(0, 10)}`}
          error={error}
          onRetry={read.retry}
        />
      );
    if (events === undefined || events instanceof ApiError)
      return (
        <div className="viz-loading" aria-busy="true">
          <Skeleton />
          <p>Reading the event log for {weeks} weeks…</p>
        </div>
      );
    // Cut short: which days are whole cannot be told, so none is drawn.
    return (
      <>
        <p className="panel-none">No burn-up: these {weeks} weeks hold more than the 10,000 changes one read answers.</p>
        {weeks > 4 && <Button onClick={() => onWeeks(4)}>Show 4 weeks</Button>}
      </>
    );
  }

  return (
    <div className="flow">
      <Panel
        title="Burn-up"
        className="viz-panel"
        // A task is drawn where it is now; which project it was in on an earlier day is not replayed.
        actions={<span className="panel-side">{scope === null ? 'all projects' : `the tasks now in ${scope}`}</span>}
      >
        {burnUpPanel()}
      </Panel>
      <Figures tasks={tasks} days={days} weeks={weeks} at={at} />
      <Finished tasks={tasks} at={at} />
      <Limits tasks={tasks} at={at} now={now} onSelect={onSelect} />
    </div>
  );
}

function BurnUp({ days, at, weeks, note, onWeeks }: { days: BurnDay[]; at: number; weeks: number; note: string | null; onWeeks: (weeks: number) => void }) {
  const started = days.findIndex((day) => day.scope > 0);
  const last = days.at(-1)!;
  if (started < 0) return <p className="panel-none">No open or finished work in the last {weeks} weeks.</p>;
  // A flow is a change over days: with one day of it there are figures, and nothing to draw between.
  const drawn = started < days.length - 1;
  return (
    <>
      <p className="viz-says">
        {drawn
          ? `Scope is every task there was to finish; the gap down to done is open work. A task counts as done on each day that ends with it done, from its last completion on, starting ${calendarDay(days[0]!.day, at)}.`
          : `One day of history in these ${weeks} weeks: today’s figures are here, and the chart starts tomorrow.`}
        {note !== null && ` ${note}`}
      </p>
      <p className="viz-legend">
        <span>
          <i className="swatch swatch-scope" aria-hidden="true" /> scope {last.scope}
        </span>
        <span>
          <i className="swatch swatch-mint" aria-hidden="true" /> done {last.done}
        </span>
        <span className="viz-legend-sum">
          open {last.active + last.waiting}: {last.active} active, {last.waiting} waiting
        </span>
      </p>
      {drawn ? <BurnUpChart days={days} now={at} /> : weeks < QUARTER && <Button onClick={() => onWeeks(QUARTER)}>Show the quarter</Button>}
    </>
  );
}

interface Week {
  /** Its first day; it runs seven days, and the last one ends today. */
  from: number;
  done: number;
  lead: number | null;
}

/** The three figures under the flow, over blocks of seven days ending today: the last block is the dashboard's tile. */
function Figures({ tasks, days, weeks, at }: { tasks: TaskRow[]; days: BurnDay[] | null; weeks: number; at: number }) {
  const facts = useMemo(() => {
    const done = tasks.filter((task) => task.status === 'done' && task.completed !== null);
    const both = dailyCounts(done.map((task) => task.completed), lastDays(at, 2 * weeks * WEEK_DAYS));
    const sum = (counts: number[]) => counts.reduce((total, n) => total + n, 0);
    const half = weeks * WEEK_DAYS;
    const blocks = lastDays(at, half).filter((_, day) => day % WEEK_DAYS === 0);
    const byWeek: Week[] = blocks.map((from, week) => ({
      from,
      done: sum(both.slice(half + week * WEEK_DAYS, half + (week + 1) * WEEK_DAYS)),
      lead: medianLead(done.filter((task) => Date.parse(task.completed!) < addDays(from, WEEK_DAYS)), from),
    }));
    return { perWeek: sum(both.slice(half)) / weeks, before: sum(both.slice(0, half)) / weeks, byWeek, lead: medianLead(done, blocks[0]!) };
  }, [at, tasks, weeks]);
  const change = facts.perWeek - facts.before;
  return (
    <div>
      <div className="figure-row">
        <Figure
          label="Done per week"
          value={facts.perWeek.toFixed(1)}
          note={`${change >= 0 ? '+' : '−'}${Math.abs(change).toFixed(1)} vs the ${weeks} weeks before`}
          trend={<Spark series={facts.byWeek.map((week) => week.done)} tone="mint" shape="columns" />}
        />
        <Figure
          label="Median lead time"
          value={facts.lead === null ? '–' : elapsed(facts.lead)}
          note={facts.lead === null ? 'nothing finished in this time' : 'from added to done, by week'}
          trend={facts.lead !== null && <Spark series={facts.byWeek.map((week) => week.lead)} tone="sky" shape="points" />}
        />
        <Figure
          label="Active now"
          value={String(tasks.filter((task) => task.status === 'active').length)}
          note={days === null ? 'no days to draw' : 'and at the end of each day'}
          trend={days !== null && <Spark series={days.map((day) => day.active)} tone="sky" shape="steps" />}
        />
      </div>
      <details className="viz-data">
        <summary>Data table · done and lead time by week, up to today</summary>
        <div className="viz-data-scroll">
          <DataTable
            label="Done and lead time by week"
            head={['Seven days from', 'Done', 'Median lead time']}
            rows={[...facts.byWeek].reverse().map((week) => [calendarDay(week.from, at), week.done, week.lead === null ? '–' : elapsed(week.lead)])}
          />
        </div>
      </details>
    </div>
  );
}

function Figure({ label, value, note, trend }: { label: string; value: string; note: string; trend: ReactNode }) {
  return (
    <div className={cx('figure-tile', Boolean(trend) && 'card-bleed')} role="group" aria-label={label}>
      <span className="card-value">{value}</span>
      <span className="card-label">{label}</span>
      <span className="card-caption">{note}</span>
      {trend}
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
