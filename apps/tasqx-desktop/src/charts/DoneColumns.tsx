import { ChartFrame, DataTable } from './ChartFrame';
import { dayName, round, ticks, weekday } from './scale';

const H = 208;
const PLOT = { top: 16, bottom: 182, left: 28, right: 56 } as const;

/** Style B1 of the owner's ruling: a column per day with a line at the average of the finished days. */
export function DoneColumns({ days, counts, now }: { days: number[]; counts: number[]; now: number }) {
  // Today is not over, so it is drawn lighter and does not pull the average down.
  const whole = counts.slice(0, -1);
  const average = whole.reduce((sum, n) => sum + n, 0) / Math.max(1, whole.length);
  const peak = Math.max(...counts);
  const peakAt = counts.indexOf(peak);
  const scale = ticks(peak, 5);
  const y = (value: number) => PLOT.bottom - (value / scale.at(-1)!) * (PLOT.bottom - PLOT.top);
  const step = (width: number) => (width - PLOT.left - PLOT.right) / days.length;
  const middle = (at: number, width: number) => PLOT.left + step(width) * (at + 0.5);

  return (
    <ChartFrame
      label={`Done per day over ${days.length} days, average ${average.toFixed(1)}, ${counts.at(-1)} today`}
      height={H}
      count={days.length}
      indexAt={(px, _py, width) => {
        const at = Math.floor((px - PLOT.left) / step(width));
        return at >= 0 && at < days.length ? at : null;
      }}
      anchor={(at, width) => ({ x: middle(at, width), y: PLOT.top })}
      readout={(at) => ({ title: dayName(days[at]!, now), values: [`done ${counts[at]}`] })}
      table={
        <DataTable
          label="Done per day"
          head={['Day', 'Done']}
          rows={days.map((day, at) => [dayName(day, now), counts[at]!]).reverse()}
        />
      }
    >
      {(width, index) => {
        const bar = Math.max(4, Math.min(24, step(width) - 6));
        const edge = width - PLOT.right;
        return (
          <>
            {scale.map((value) => (
              <g key={value}>
                <line x1={PLOT.left} x2={edge} y1={y(value)} y2={y(value)} className={value === 0 ? 'viz-axis' : 'viz-grid'} />
                <text x={PLOT.left - 8} y={y(value) + 4} textAnchor="end">
                  {value}
                </text>
              </g>
            ))}
            {index !== null && (
              <rect x={PLOT.left + step(width) * index} y={PLOT.top} width={step(width)} height={PLOT.bottom - PLOT.top} className="viz-band" />
            )}
            {counts.map((value, at) => {
              const today = at === days.length - 1;
              const tall = PLOT.bottom - y(value);
              const r = Math.min(4, tall);
              return (
                <g key={days[at]}>
                  {value > 0 && (
                    <path
                      d={`M${round(middle(at, width) - bar / 2)},${PLOT.bottom}v${round(r - tall)}q0,${-r} ${r},${-r}h${round(bar - 2 * r)}q${r},0 ${r},${r}v${round(tall - r)}z`}
                      className={today ? 'viz-column viz-column-today' : 'viz-column'}
                    />
                  )}
                  <text x={middle(at, width)} y={H - 6} textAnchor="middle" className={today ? 'viz-value' : undefined}>
                    {weekday(days[at]!).slice(0, 2)}
                  </text>
                </g>
              );
            })}
            {average > 0 && (
              <>
                <line x1={PLOT.left} x2={edge} y1={y(average)} y2={y(average)} className="viz-average" />
                <text x={edge + 6} y={y(average) + 4}>
                  avg {average.toFixed(1)}
                </text>
              </>
            )}
            {peak > 0 && (
              <text x={middle(peakAt, width)} y={y(peak) - 5} textAnchor="middle" className="viz-value">
                {peak}
              </text>
            )}
          </>
        );
      }}
    </ChartFrame>
  );
}
