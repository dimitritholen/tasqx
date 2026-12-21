import { ChartFrame } from './ChartFrame';
import { DataTable } from './DataTable';
import { count, dayName } from './scale';
import { gridOf, heat, MAX_PITCH, monthNames, SQUARE_WEEKS } from './squares';
import type { Frame } from './useFrame';

const DAYS = ['Mo', 'Tu', 'We', 'Th', 'Fr', 'Sa', 'Su'];

/** How much of its cell a step fills, so a day is read by size as well as by colour (D328). */
const FILL = [0, 0.4, 0.6, 0.8, 1];

type Squares = { days: number[]; counts: number[] };

/** Style E1 of the owner's ruling: a square per day, a column per week. */
export function ActivitySquares({ days, counts, now }: Squares & { now: number }) {
  const total = counts.reduce((sum, n) => sum + n, 0);
  return (
    <>
      <ChartFrame
        label={`Done per day over ${SQUARE_WEEKS} weeks, ${total} in all`}
        height={(frame) => gridOf(frame).top + 7 * MAX_PITCH}
        count={days.length}
        column={7}
        indexAt={(x, y, frame) => {
          const at = gridOf(frame).dayAt(x, y);
          return at !== null && at < days.length ? at : null;
        }}
        anchor={(at, frame) => {
          const { corner, pitch } = gridOf(frame);
          return { x: corner(at).x + pitch / 2, y: corner(at).y };
        }}
        readout={(at) => ({ title: dayName(days[at]!, now), values: [`done ${counts[at]}`] })}
        tableLabel="Data table · ←/→ moves the week, ↑/↓ the day"
        table={<WeeksTable days={days} counts={counts} now={now} />}
      >
        {(frame, index) => <Calendar days={days} counts={counts} frame={frame} index={index} />}
      </ChartFrame>
      <HeatKey total={total} />
    </>
  );
}

function WeeksTable({ days, counts, now }: Squares & { now: number }) {
  const rows = days
    .filter((_, at) => at % 7 === 0)
    .map((day, week) => {
      const own = counts.slice(week * 7, week * 7 + 7);
      // The days still to come are blank, not zero.
      return [dayName(day, now), ...DAYS.map((_, at) => own[at] ?? ''), own.reduce((sum, n) => sum + n, 0)];
    });
  return <DataTable label="Done per day, a week a row" head={['Week from', ...DAYS, 'Week']} rows={rows.reverse()} />;
}

function Calendar({ days, counts, frame, index }: Squares & { frame: Frame; index: number | null }) {
  const { top, pitch, size, corner } = gridOf(frame);
  // Every second weekday is named, or fewer when a row is lower than the text.
  const every = Math.max(2, Math.ceil(frame.em / pitch));
  return (
    <>
      {monthNames(days.filter((_, at) => at % 7 === 0), frame).map(({ day, x, name }) => (
        <text key={day} x={x} y={frame.em * 0.85}>
          {name}
        </text>
      ))}
      {DAYS.map((name, at) =>
        at % every === 0 && at < 6 ? (
          <text key={name} x={0} y={top + at * pitch + size / 2 + frame.em / 3}>
            {name}
          </text>
        ) : null,
      )}
      {days.map((day, at) => (
        <Square key={day} {...corner(at)} size={size} step={heat(counts[at]!)} on={at === index} />
      ))}
    </>
  );
}

function Square({ x, y, size, step, on }: { x: number; y: number; size: number; step: number; on: boolean }) {
  const side = Math.max(2, size * FILL[step]!);
  const inset = (size - side) / 2;
  return (
    <g>
      <rect x={x} y={y} width={size} height={size} rx={2.5} className={on ? 'viz-cell viz-cell-on' : 'viz-cell'} />
      {step > 0 && <rect x={x + inset} y={y + inset} width={side} height={side} rx={1.5} className="viz-square" data-heat={step} />}
    </g>
  );
}

function HeatKey({ total }: { total: number }) {
  return (
    <p className="viz-key">
      <span>{count(total, 'task')} done</span>
      <span className="viz-key-scale" aria-hidden="true">
        less
        {FILL.map((_, step) => (
          <i key={step}>
            <b data-heat={step} />
          </i>
        ))}
        more
      </span>
    </p>
  );
}
