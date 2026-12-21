import { useConnection } from '../api';
import { ApiError } from '../api/envelope';
import { BurnUpChart } from '../charts/BurnUpChart';
import { PanelError } from '../charts/PanelError';
import type { ChartSet } from '../state/chartSet';
import { calendarDay } from '../state/due';
import type { BurnDay } from '../state/history';
import type { LiveRead } from '../state/useLiveRead';
import { Button, Panel, Skeleton } from '../ui/primitives';
import { QUARTER, setWeeks } from './chartsRoute';

export type FlowRead = LiveRead<ChartSet>;

/** The burn-up, or why there is none. `days` is null when they cannot all be drawn: a part is never drawn as the whole. */
export function BurnUpPanel({
  days,
  events,
  at,
  read,
  first,
  weeks,
  scope,
  note,
}: {
  days: BurnDay[] | null;
  events: ChartSet['events'];
  at: number;
  read: FlowRead;
  first: number;
  weeks: number;
  scope: string | null;
  note: string | null;
}) {
  return (
    <Panel
      title="Burn-up"
      className="viz-panel"
      // A task is drawn where it is now; which project it was in on an earlier day is not replayed.
      actions={<span className="panel-side">{scope === null ? 'all projects' : `the tasks now in ${scope}`}</span>}
    >
      {days !== null ? <BurnUp days={days} at={at} weeks={weeks} note={note} /> : <NoHistory events={events} read={read} first={first} weeks={weeks} />}
    </Panel>
  );
}

function NoHistory({ events, read, first, weeks }: { events: ChartSet['events']; read: FlowRead; first: number; weeks: number }) {
  const { status } = useConnection().state;
  // Told to try again, the old failure is no longer the answer.
  const error = read.error ?? (events instanceof ApiError && read.fresh ? events : null);
  if (error !== null)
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
        <p>{status === 'live' ? `Reading the event log for ${weeks} weeks…` : `Not connected: the event log of these ${weeks} weeks was not read yet.`}</p>
      </div>
    );
  // Cut short: which days are whole cannot be told, so none is drawn.
  return (
    <>
      <p className="panel-none">No burn-up: these {weeks} weeks hold more than the 10,000 changes one read answers.</p>
      {weeks > 4 && <Button onClick={() => setWeeks(4)}>Show 4 weeks</Button>}
    </>
  );
}

function BurnUp({ days, at, weeks, note }: { days: BurnDay[]; at: number; weeks: number; note: string | null }) {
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
      {drawn ? <BurnUpChart days={days} now={at} /> : weeks < QUARTER && <Button onClick={() => setWeeks(QUARTER)}>Show the quarter</Button>}
    </>
  );
}
