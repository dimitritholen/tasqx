import { useConnection } from '../api';
import { ApiError } from '../api/envelope';
import { BurnUpChart } from '../charts/BurnUpChart';
import { PanelError } from '../charts/PanelError';
import type { ChartSet } from '../state/chartSet';
import { lastSpan, WEEK_DAYS } from '../state/days';
import { calendarDay } from '../state/due';
import type { Burn, BurnDay } from '../state/history';
import type { LiveRead } from '../state/useLiveRead';
import { Button, Panel, Skeleton } from '../ui/primitives';
import { QUARTER, setWeeks } from './chartsRoute';
import { unloggedNote } from './unloggedNote';

export type FlowRead = LiveRead<ChartSet>;

interface BurnUpProps {
  burn: Burn | null;
  events: ChartSet['events'];
  at: number;
  read: FlowRead;
  weeks: number;
  /** What the scope is called, or null for every project. */
  scope: string | null;
}

/** The burn-up, or why there is none. `burn` is null when its days cannot all be drawn: a part is never drawn as the whole. */
export function BurnUpPanel({ burn, events, at, read, weeks, scope }: BurnUpProps) {
  // Which project a removed task was in cannot be told, so only the whole store can miss one.
  const note = burn && unloggedNote({ ...burn, removed: scope === null ? burn.removed : 0 });
  return (
    <Panel
      title="Burn-up"
      className="viz-panel"
      // A task is drawn where it is now; which project it was in on an earlier day is not replayed.
      actions={<span className="panel-side">{scope === null ? 'all projects' : `the tasks now in ${scope}`}</span>}
    >
      {burn !== null ? <BurnUp days={burn.days} at={at} weeks={weeks} /> : <NoHistory events={events} at={at} read={read} weeks={weeks} />}
      {note !== null && <p className="panel-none">{note}.</p>}
    </Panel>
  );
}

function NoHistory({ events, at, read, weeks }: Pick<BurnUpProps, 'events' | 'at' | 'read' | 'weeks'>) {
  const { status } = useConnection().state;
  // Told to try again, the old failure is no longer the answer.
  const error = read.error ?? (events instanceof ApiError && read.fresh ? events : null);
  if (error !== null)
    return (
      <PanelError
        title="Could not load the history"
        asked={`event.list entity=task from=${new Date(lastSpan(at, weeks * WEEK_DAYS).from).toISOString().slice(0, 10)}`}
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

function BurnUp({ days, at, weeks }: { days: BurnDay[]; at: number; weeks: number }) {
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
      </p>
      <p className="viz-legend">
        <span>
          <i className="swatch swatch-scope" aria-hidden="true" /> scope {last.scope}
        </span>
        <span>
          <i className="swatch swatch-mint" aria-hidden="true" /> done {last.done}
        </span>
        <span className="viz-legend-sum">
          open {last.active + last.notStarted}: {last.active} active, {last.notStarted} not started
        </span>
      </p>
      {drawn ? <BurnUpChart days={days} now={at} /> : weeks < QUARTER && <Button onClick={() => setWeeks(QUARTER)}>Show the quarter</Button>}
    </>
  );
}
