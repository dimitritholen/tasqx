import { addDays } from '../state/history';
import { ChartFrame, DataTable } from './ChartFrame';
import { count, dayName } from './scale';

const LEFT = 24;
const TOP = 16;
const MAX_PITCH = 18;
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
export const SQUARE_WEEKS = 26;

/** Which of the five steps a day's count falls in: 0, 1–2, 3–4, 5–6, 7 or more. */
export const heat = (n: number): number => Math.min(4, Math.ceil(n / 2));

/** The Monday-first weeks up to today: 26 columns, the last one unfinished. */
export function squareDays(today: number): number[] {
  const sinceMonday = (new Date(today).getDay() + 6) % 7;
  const first = addDays(today, -sinceMonday - (SQUARE_WEEKS - 1) * 7);
  return Array.from({ length: (SQUARE_WEEKS - 1) * 7 + sinceMonday + 1 }, (_, at) => addDays(first, at));
}

/** Style E1 of the owner's ruling: a square per day, a column per week. */
export function ActivitySquares({ days, counts, now }: { days: number[]; counts: number[]; now: number }) {
  const total = counts.reduce((sum, n) => sum + n, 0);
  const pitchOf = (width: number) => Math.min(MAX_PITCH, (width - LEFT) / SQUARE_WEEKS);
  const weeks = days.filter((_, at) => at % 7 === 0);

  return (
    <>
      <ChartFrame
        label={`Done per day over ${SQUARE_WEEKS} weeks, ${total} in all`}
        height={TOP + 7 * MAX_PITCH}
        count={days.length}
        column={7}
        indexAt={(px, py, width) => {
          const pitch = pitchOf(width);
          const [week, day] = [Math.floor((px - LEFT) / pitch), Math.floor((py - TOP) / pitch)];
          const at = week * 7 + day;
          return week >= 0 && day >= 0 && day < 7 && at < days.length ? at : null;
        }}
        anchor={(at, width) => ({ x: LEFT + (Math.floor(at / 7) + 0.5) * pitchOf(width), y: TOP + (at % 7) * pitchOf(width) })}
        readout={(at) => ({ title: dayName(days[at]!, now), values: [`done ${counts[at]}`] })}
        tableLabel="Data table · ←/→ moves the week, ↑/↓ the day"
        table={
          <DataTable
            label="Done per week"
            head={['Week from', 'Done']}
            rows={weeks
              .map((day, week) => [dayName(day, now), counts.slice(week * 7, week * 7 + 7).reduce((sum, n) => sum + n, 0)])
              .reverse()}
          />
        }
      >
        {(width, index) => {
          const pitch = pitchOf(width);
          const size = Math.max(2, pitch - 3);
          let named = Number.NEGATIVE_INFINITY;
          return (
            <>
              {weeks.map((day, week) => {
                const month = new Date(day).getMonth();
                const x = LEFT + week * pitch;
                const turns = (at: number) => at === 0 || new Date(weeks[at - 1]!).getMonth() !== new Date(weeks[at]!).getMonth();
                // Two names closer than a name is wide would print over each
                // other. The first column is often the tail of a month, so
                // that one gives way to the month after it.
                const near = Math.ceil(30 / pitch);
                const tail = week === 0 && weeks.slice(1, near).some((_, at) => turns(at + 1));
                if (!turns(week) || tail || x - named < 30) return null;
                named = x;
                return (
                  <text key={day} x={x} y={10}>
                    {MONTHS[month]}
                  </text>
                );
              })}
              {['Mo', 'We', 'Fr'].map((name, at) => (
                <text key={name} x={0} y={TOP + (at * 2 + 0.5) * pitch + 3}>
                  {name}
                </text>
              ))}
              {days.map((day, at) => (
                <rect
                  key={day}
                  x={LEFT + Math.floor(at / 7) * pitch}
                  y={TOP + (at % 7) * pitch}
                  width={size}
                  height={size}
                  rx={2.5}
                  className={at === index ? 'viz-square viz-square-on' : 'viz-square'}
                  data-heat={heat(counts[at]!)}
                />
              ))}
            </>
          );
        }}
      </ChartFrame>
      <p className="viz-key">
        <span>{count(total, 'task')} done</span>
        <span className="viz-key-scale" aria-hidden="true">
          less
          {[0, 1, 2, 3, 4].map((step) => (
            <i key={step} data-heat={step} />
          ))}
          more
        </span>
      </p>
    </>
  );
}
