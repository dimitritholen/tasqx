import { ChartFrame, DataTable } from './ChartFrame';
import type { Frame } from './ChartFrame';
import { dayName, round, ticks, weekday } from './scale';

const TOP = 18;
const BOTTOM = 166;

/** Style B1 of the owner's ruling: a column per day with a line at the average of the days before today. */
export function DoneColumns({ days, counts, now }: { days: number[]; counts: number[]; now: number }) {
  // Today is not over, so it is outlined and does not pull the average down.
  const whole = counts.slice(0, -1);
  const average = whole.reduce((sum, n) => sum + n, 0) / Math.max(1, whole.length);
  const peak = Math.max(...counts);
  const peakAt = counts.indexOf(peak);
  const scale = ticks(peak, 5);
  const y = (value: number) => BOTTOM - (value / scale.at(-1)!) * (BOTTOM - TOP);
  const mean = `avg ${average.toFixed(1)}`;
  const left = ({ ch }: Frame) => Math.max(20, String(scale.at(-1)).length * ch + 12);
  const edgeOf = ({ width, ch }: Frame) => width - (mean.length * ch + 8);
  const step = (frame: Frame) => (edgeOf(frame) - left(frame)) / days.length;
  const middle = (at: number, frame: Frame) => left(frame) + step(frame) * (at + 0.5);

  return (
    <ChartFrame
      label={`Done per day over ${days.length} days, average ${average.toFixed(1)} before today, ${counts.at(-1)} today`}
      height={({ em }) => BOTTOM + em * 2}
      count={days.length}
      indexAt={(px, _py, frame) => {
        const at = Math.floor((px - left(frame)) / step(frame));
        return at >= 0 && at < days.length ? at : null;
      }}
      anchor={(at, frame) => ({ x: middle(at, frame), y: TOP })}
      readout={(at) => ({ title: dayName(days[at]!, now), values: [`done ${counts[at]}`] })}
      table={
        <DataTable
          label="Done per day"
          head={['Day', 'Done']}
          rows={days.map((day, at) => [dayName(day, now), counts[at]!]).reverse()}
        />
      }
    >
      {(frame, index) => {
        const { em, ch } = frame;
        const wide = step(frame);
        const bar = Math.max(4, Math.min(24, wide - 6));
        const [start, edge] = [left(frame), edgeOf(frame)];
        // Two letters and room: larger text names every second or third day, counted from today.
        const every = Math.max(1, Math.ceil((2 * ch + 4) / wide));
        return (
          <>
            {scale.map((value) => (
              <g key={value}>
                <line x1={start} x2={edge} y1={y(value)} y2={y(value)} className={value === 0 ? 'viz-axis' : 'viz-grid'} />
                <text x={start - 8} y={y(value) + em / 3} textAnchor="end">
                  {value}
                </text>
              </g>
            ))}
            {index !== null && <rect x={start + wide * index} y={TOP} width={wide} height={BOTTOM - TOP} className="viz-band" />}
            {counts.map((value, at) => {
              const today = at === days.length - 1;
              const tall = BOTTOM - y(value);
              const r = Math.min(4, tall);
              return (
                <g key={days[at]}>
                  {value > 0 && (
                    <path
                      d={`M${round(middle(at, frame) - bar / 2)},${BOTTOM}v${round(r - tall)}q0,${-r} ${r},${-r}h${round(bar - 2 * r)}q${r},0 ${r},${r}v${round(tall - r)}z`}
                      className={today ? 'viz-column viz-column-today' : 'viz-column'}
                    />
                  )}
                  {(days.length - 1 - at) % every === 0 && (
                    <text x={middle(at, frame)} y={BOTTOM + em * 1.6} textAnchor="middle" className={today ? 'viz-tick viz-value' : 'viz-tick'}>
                      {weekday(days[at]!).slice(0, 2)}
                    </text>
                  )}
                </g>
              );
            })}
            {average > 0 && (
              <>
                <line x1={start} x2={edge} y1={y(average)} y2={y(average)} className="viz-average" />
                <text x={edge + 6} y={y(average) + em / 3}>
                  {mean}
                </text>
              </>
            )}
            {peak > 0 && (
              <text x={middle(peakAt, frame)} y={y(peak) - 5} textAnchor="middle" className="viz-value">
                {peak}
              </text>
            )}
          </>
        );
      }}
    </ChartFrame>
  );
}
