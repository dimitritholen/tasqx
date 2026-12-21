import { useMemo } from 'react';
import type { ReactNode } from 'react';

import type { TaskRow } from '../api/types';
import { DataTable } from '../charts/DataTable';
import { Spark } from '../charts/Spark';
import { lastDays, WEEK_DAYS } from '../state/days';
import { calendarDay, elapsed } from '../state/due';
import { donePerDay, medianLead, sum } from '../state/history';
import type { BurnDay } from '../state/history';
import { cx } from '../ui/primitives';

interface Week {
  /** Its first day; it runs seven days, and the last one ends today. */
  from: number;
  done: number;
  lead: number | null;
}

/** What was finished over blocks of seven days ending today: the last block is the dashboard's tile. */
function weekly(tasks: TaskRow[], weeks: number, at: number) {
  const half = weeks * WEEK_DAYS;
  const days = lastDays(at, 2 * half);
  const done = donePerDay(tasks, days, at);
  const byWeek = Array.from({ length: weeks }, (_, week): Week => {
    const [from, to] = [half + week * WEEK_DAYS, half + (week + 1) * WEEK_DAYS];
    return { from: days[from]!, done: sum(done.slice(from, to)), lead: medianLead(tasks, days.slice(from, to), at) };
  });
  return { perWeek: sum(done.slice(half)) / weeks, before: sum(done.slice(0, half)) / weeks, byWeek, lead: medianLead(tasks, days.slice(half), at) };
}

/** The three figures under the burn-up, each with its trend, and the numbers of all three. */
export function FlowFigures({ tasks, days, weeks, at }: { tasks: TaskRow[]; days: BurnDay[] | null; weeks: number; at: number }) {
  const { perWeek, before, byWeek, lead } = useMemo(() => weekly(tasks, weeks, at), [at, tasks, weeks]);
  const change = perWeek - before;
  return (
    <div>
      <div className="figure-row">
        <Figure
          label="Done per week"
          value={perWeek.toFixed(1)}
          note={`${change >= 0 ? '+' : '−'}${Math.abs(change).toFixed(1)} vs the ${weeks} weeks before`}
          trend={<Spark series={byWeek.map((week) => week.done)} tone="mint" shape="columns" />}
        />
        <Figure
          label="Median lead time"
          value={lead === null ? '–' : elapsed(lead)}
          note={lead === null ? 'nothing finished in this time' : 'from added to done, by week'}
          trend={lead !== null && <Spark series={byWeek.map((week) => week.lead)} tone="sky" shape="points" />}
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
            rows={[...byWeek].reverse().map((week) => [calendarDay(week.from, at), week.done, week.lead === null ? '–' : elapsed(week.lead)])}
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
