import { useMemo } from 'react';

import type { TaskRow } from '../api/types';
import { ActivitySquares, squareDays } from '../charts/ActivitySquares';
import { BurnUpChart } from '../charts/BurnUpChart';
import { Meters } from '../charts/Meters';
import { PanelError, StaleNote } from '../charts/PanelError';
import { Spark } from '../charts/Spark';
import { calendarDay, elapsed } from '../state/due';
import { loadHistory, trackedAgainstEstimate } from '../state/charts';
import type { History } from '../state/charts';
import { addDays, burnUp, dailyCounts, lastDays, medianLead } from '../state/history';
import type { BurnDay } from '../state/history';
import { useLiveRead } from '../state/useLiveRead';
import { Button, cx, EmptyState, Panel, Skeleton } from '../ui/primitives';
import { SelectButton } from './ChartViews';

/**
 * The Flow tab (D328): the burn-up of the chosen weeks, three figures with
 * their trends, half a year of finished work a square a day, and the time on
 * each open task against its estimate.
 */

/** The meters shown before the rest are only counted. */
const METERS_SHOWN = 6;
const WEEK_DAYS = 7;

export function FlowView({
  tasks,
  scope,
  weeks,
  now,
  onWeeks,
  onSelect,
}: {
  tasks: TaskRow[];
  scope: string;
  weeks: number;
  now: number;
  onWeeks: (weeks: number) => void;
  onSelect: (shortId: number) => void;
}) {
  const first = lastDays(now, weeks * WEEK_DAYS)[0]!;
  const read = useLiveRead(`chart-history:${weeks}`, 'charts', (client) => loadHistory(client, first));
  const asked = `event.list entity=task from=${new Date(first).toISOString().slice(0, 10)}`;
  return (
    <div className="flow">
      {read.data !== undefined ? (
        <>
          <StaleNote error={read.error} onRetry={read.retry} />
          <History history={read.data} tasks={tasks} weeks={weeks} now={now} scope={scope} onWeeks={onWeeks} />
        </>
      ) : read.error !== null && !read.loading ? (
        <PanelError title="Could not load the history" asked={asked} error={read.error} onRetry={read.retry} />
      ) : (
        <div className="viz-loading" aria-busy="true">
          <Skeleton />
          <p>Reading the event log for {weeks} weeks…</p>
        </div>
      )}
      <Finished tasks={tasks} now={now} />
      <Limits tasks={tasks} now={now} onSelect={onSelect} />
    </div>
  );
}

function History({
  history,
  tasks,
  weeks,
  now,
  scope,
  onWeeks,
}: {
  history: History;
  tasks: TaskRow[];
  weeks: number;
  now: number;
  scope: string;
  onWeeks: (weeks: number) => void;
}) {
  const days = useMemo(() => {
    const asked = lastDays(now, weeks * WEEK_DAYS).filter((day) => day >= history.from);
    return burnUp(tasks, history.events, asked);
  }, [history, now, tasks, weeks]);
  const started = days.findIndex((day) => day.scope > 0);
  const last = days.at(-1);

  // A flow is a change over days: one day of it is a figure, not a chart.
  if (last === undefined || started < 0 || started === days.length - 1) {
    return (
      <EmptyState
        title="Not enough history to draw a flow"
        message={
          history.cut
            ? 'The newest 10,000 events do not reach back two whole days.'
            : `The chart needs tasks from at least two different days in the last ${weeks} weeks.`
        }
        action={weeks < QUARTER && !history.cut ? <Button onClick={() => onWeeks(QUARTER)}>Show the quarter</Button> : undefined}
      />
    );
  }
  return (
    <>
      <Panel title="Burn-up" className="viz-panel" actions={<span className="panel-side">{scope}</span>}>
        <p className="viz-says">
          Scope is every task there was to finish; the gap down to done is open work. Done counts from {calendarDay(days[0]!.day, now)}.
          {history.cut && ` Older history did not fit in one read of 10,000 events, so the chart starts there and not ${weeks} weeks back.`}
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
        <BurnUpChart days={days} now={now} />
      </Panel>
      <Figures tasks={tasks} days={days} weeks={weeks} now={now} />
    </>
  );
}

export const QUARTER = 13;

/** The three figures under the flow, each over the weeks on screen. */
function Figures({ tasks, days, weeks, now }: { tasks: TaskRow[]; days: BurnDay[]; weeks: number; now: number }) {
  const facts = useMemo(() => {
    const starts = Array.from({ length: weeks }, (_, at) => addDays(lastDays(now, weeks * WEEK_DAYS)[0]!, at * WEEK_DAYS));
    const done = tasks.filter((task) => task.status === 'done');
    const both = dailyCounts(done.map((task) => task.completed), lastDays(now, 2 * weeks * WEEK_DAYS));
    const sum = (counts: number[]) => counts.reduce((total, n) => total + n, 0);
    const half = weeks * WEEK_DAYS;
    const during = (from: number) =>
      medianLead(done.filter((task) => task.completed !== null && Date.parse(task.completed) < addDays(from, WEEK_DAYS)), from);
    const leads = starts.map(during);
    return {
      perWeek: sum(both.slice(half)) / weeks,
      before: sum(both.slice(0, half)) / weeks,
      byWeek: starts.map((_, at) => sum(both.slice(half + at * WEEK_DAYS, half + (at + 1) * WEEK_DAYS))),
      lead: medianLead(done, starts[0]!),
      leads: leads.every((lead) => lead !== null) ? leads : null,
    };
  }, [now, tasks, weeks]);
  const change = facts.perWeek - facts.before;
  const active = days.at(-1)!.active;
  return (
    <div className="figure-row">
      <Figure
        label="Done per week"
        value={facts.perWeek.toFixed(1)}
        note={`${change >= 0 ? '+' : '−'}${Math.abs(change).toFixed(1)} vs the ${weeks} weeks before`}
        series={facts.byWeek}
        tone="mint"
      />
      <Figure
        label="Median lead time"
        value={facts.lead === null ? '–' : elapsed(facts.lead)}
        note={facts.lead === null ? 'nothing finished in this time' : 'from added to done'}
        series={facts.leads ?? undefined}
        tone="sky"
      />
      <Figure label="Active now" value={String(active)} note="and at the end of each day" series={days.map((day) => day.active)} tone="sky" />
    </div>
  );
}

function Figure({ label, value, note, series, tone }: { label: string; value: string; note: string; series?: number[]; tone: 'mint' | 'sky' }) {
  return (
    <div className={cx('figure-tile', series && 'card-bleed')} role="group" aria-label={label}>
      <span className="card-value">{value}</span>
      <span className="card-label">{label}</span>
      <span className="card-caption">{note}</span>
      {series && <Spark series={series} tone={tone} />}
    </div>
  );
}

function Finished({ tasks, now }: { tasks: TaskRow[]; now: number }) {
  const days = useMemo(() => squareDays(now), [now]);
  const counts = useMemo(() => dailyCounts(tasks.map((task) => (task.status === 'done' ? task.completed : null)), days), [days, tasks]);
  return (
    <Panel title="Activity" className="viz-panel" actions={<span className="panel-side">tasks finished, by day</span>}>
      <ActivitySquares days={days} counts={counts} now={now} />
    </Panel>
  );
}

const hours = (secs: number) => elapsed(secs * 1000);

function Limits({ tasks, now, onSelect }: { tasks: TaskRow[]; now: number; onSelect: (shortId: number) => void }) {
  const rows = useMemo(() => trackedAgainstEstimate(tasks, now), [now, tasks]);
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
