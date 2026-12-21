import { addDays } from '../state/history';
import { ChartFrame, DataTable } from './ChartFrame';
import type { Frame } from './ChartFrame';
import { count, dayName } from './scale';

const MAX_PITCH = 18;
const DAYS = ['Mo', 'Tu', 'We', 'Th', 'Fr', 'Sa', 'Su'];
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
export const SQUARE_WEEKS = 26;

/** Which of the five steps a day's count falls in: 0, 1–2, 3–4, 5–6, 7 or more. */
export const heat = (n: number): number => Math.min(4, Math.ceil(n / 2));

/** How much of its cell a step fills, so a day is read by size as well as by colour (D328). */
const FILL = [0, 0.4, 0.6, 0.8, 1];

/** The Monday-first weeks up to today: 26 columns, the last one unfinished. */
export function squareDays(today: number): number[] {
  const sinceMonday = (new Date(today).getDay() + 6) % 7;
  const first = addDays(today, -sinceMonday - (SQUARE_WEEKS - 1) * 7);
  return Array.from({ length: (SQUARE_WEEKS - 1) * 7 + sinceMonday + 1 }, (_, at) => addDays(first, at));
}

/** Style E1 of the owner's ruling: a square per day, a column per week. */
export function ActivitySquares({ days, counts, now }: { days: number[]; counts: number[]; now: number }) {
  const total = counts.reduce((sum, n) => sum + n, 0);
  const leftOf = ({ ch }: Frame) => 2 * ch + 8;
  const topOf = ({ em }: Frame) => em * 1.4;
  const pitchOf = (frame: Frame) => Math.min(MAX_PITCH, (frame.width - leftOf(frame)) / SQUARE_WEEKS);
  const weeks = days.filter((_, at) => at % 7 === 0);

  return (
    <>
      <ChartFrame
        label={`Done per day over ${SQUARE_WEEKS} weeks, ${total} in all`}
        height={(frame) => topOf(frame) + 7 * MAX_PITCH}
        count={days.length}
        column={7}
        indexAt={(px, py, frame) => {
          const pitch = pitchOf(frame);
          const [week, day] = [Math.floor((px - leftOf(frame)) / pitch), Math.floor((py - topOf(frame)) / pitch)];
          const at = week * 7 + day;
          return week >= 0 && day >= 0 && day < 7 && at < days.length ? at : null;
        }}
        anchor={(at, frame) => ({ x: leftOf(frame) + (Math.floor(at / 7) + 0.5) * pitchOf(frame), y: topOf(frame) + (at % 7) * pitchOf(frame) })}
        readout={(at) => ({ title: dayName(days[at]!, now), values: [`done ${counts[at]}`] })}
        tableLabel="Data table · ←/→ moves the week, ↑/↓ the day"
        table={
          <DataTable
            label="Done per day, a week a row"
            head={['Week from', ...DAYS, 'Week']}
            rows={weeks
              .map((day, week) => {
                const own = counts.slice(week * 7, week * 7 + 7);
                // The days still to come are blank, not zero.
                return [dayName(day, now), ...DAYS.map((_, at) => own[at] ?? ''), own.reduce((sum, n) => sum + n, 0)];
              })
              .reverse()}
          />
        }
      >
        {(frame, index) => {
          const pitch = pitchOf(frame);
          const [LEFT, TOP, name3] = [leftOf(frame), topOf(frame), 3 * frame.ch + 8];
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
                const near = Math.ceil(name3 / pitch);
                const tail = week === 0 && weeks.slice(1, near).some((_, at) => turns(at + 1));
                if (!turns(week) || tail || x - named < name3) return null;
                named = x;
                return (
                  <text key={day} x={x} y={frame.em * 0.85}>
                    {MONTHS[month]}
                  </text>
                );
              })}
              {DAYS.map((name, at) =>
                // Every second day, or fewer when a row is lower than the text.
                at % Math.max(2, Math.ceil(frame.em / pitch)) === 0 && at < 6 ? (
                  <text key={name} x={0} y={TOP + at * pitch + size / 2 + frame.em / 3}>
                    {name}
                  </text>
                ) : null,
              )}
              {days.map((day, at) => {
                const step = heat(counts[at]!);
                const [x, y] = [LEFT + Math.floor(at / 7) * pitch, TOP + (at % 7) * pitch];
                const side = Math.max(2, size * FILL[step]!);
                const inset = (size - side) / 2;
                return (
                  <g key={day}>
                    <rect x={x} y={y} width={size} height={size} rx={2.5} className={at === index ? 'viz-cell viz-cell-on' : 'viz-cell'} />
                    {step > 0 && <rect x={x + inset} y={y + inset} width={side} height={side} rx={1.5} className="viz-square" data-heat={step} />}
                  </g>
                );
              })}
            </>
          );
        }}
      </ChartFrame>
      <p className="viz-key">
        <span>{count(total, 'task')} done</span>
        <span className="viz-key-scale" aria-hidden="true">
          less
          {[0, 1, 2, 3, 4].map((step) => (
            <i key={step}>
              <b data-heat={step} />
            </i>
          ))}
          more
        </span>
      </p>
    </>
  );
}
