import { ChartFrame } from './ChartFrame';
import { DataTable } from './DataTable';
import { Gridlines } from './Gridlines';
import { dayName, round, ticks, weekday } from './scale';
import type { Frame } from './useFrame';

const TOP = 18;
const BOTTOM = 132;

function plotOf(counts: number[]) {
  // Today is not over, so it is outlined and does not pull the average down.
  const whole = counts.slice(0, -1);
  const average = whole.reduce((sum, n) => sum + n, 0) / Math.max(1, whole.length);
  const mean = `avg ${average.toFixed(1)}`;
  const scale = ticks(Math.max(...counts), 5);
  const top = scale.at(-1)!;
  const left = ({ ch }: Frame) => Math.max(20, String(top).length * ch + 12);
  const edge = ({ width, ch }: Frame) => width - (mean.length * ch + 8);
  const step = (frame: Frame) => (edge(frame) - left(frame)) / counts.length;
  return {
    average,
    mean,
    scale,
    left,
    edge,
    step,
    middle: (at: number, frame: Frame) => left(frame) + step(frame) * (at + 0.5),
    y: (value: number) => BOTTOM - (value / top) * (BOTTOM - TOP),
  };
}

type Parts = { plot: ReturnType<typeof plotOf>; frame: Frame };

/** Style B1 of the owner's ruling: a column per day with a line at the average of the days before today. */
export function DoneColumns({ days, counts, now }: { days: number[]; counts: number[]; now: number }) {
  const plot = plotOf(counts);
  return (
    <ChartFrame
      label={`Done per day over ${days.length} days, average ${plot.average.toFixed(1)} before today, ${counts.at(-1)} today`}
      height={({ em }) => BOTTOM + em * 2}
      count={days.length}
      indexAt={(x, _y, frame) => {
        const at = Math.floor((x - plot.left(frame)) / plot.step(frame));
        return at >= 0 && at < days.length ? at : null;
      }}
      anchor={(at, frame) => ({ x: plot.middle(at, frame), y: TOP })}
      readout={(at) => ({ title: dayName(days[at]!, now), values: [`done ${counts[at]}`] })}
      table={
        <DataTable
          label="Done per day"
          head={['Day', 'Done']}
          rows={[...days.map((day, at) => [dayName(day, now), counts[at]!]).reverse(), ['Average before today', plot.average.toFixed(1)]]}
        />
      }
    >
      {(frame, index) => (
        <>
          <Gridlines scale={plot.scale} y={plot.y} from={plot.left(frame)} to={plot.edge(frame)} frame={frame} />
          {index !== null && (
            <rect x={plot.left(frame) + plot.step(frame) * index} y={TOP} width={plot.step(frame)} height={BOTTOM - TOP} className="viz-band" />
          )}
          <Columns counts={counts} plot={plot} frame={frame} />
          <Weekdays days={days} plot={plot} frame={frame} />
          <Average plot={plot} frame={frame} />
          <Peak counts={counts} plot={plot} frame={frame} />
        </>
      )}
    </ChartFrame>
  );
}

function Columns({ counts, plot, frame }: Parts & { counts: number[] }) {
  const bar = Math.max(4, Math.min(24, plot.step(frame) - 6));
  return counts.map((value, at) => {
    if (value === 0) return null;
    const tall = BOTTOM - plot.y(value);
    const r = Math.min(4, tall);
    return (
      <path
        key={at}
        d={`M${round(plot.middle(at, frame) - bar / 2)},${BOTTOM}v${round(r - tall)}q0,${-r} ${r},${-r}h${round(bar - 2 * r)}q${r},0 ${r},${r}v${round(tall - r)}z`}
        className={at === counts.length - 1 ? 'viz-column viz-column-today' : 'viz-column'}
      />
    );
  });
}

function Weekdays({ days, plot, frame }: Parts & { days: number[] }) {
  // Two letters and room: larger text names every second or third day, counted from today.
  const every = Math.max(1, Math.ceil((2 * frame.ch + 4) / plot.step(frame)));
  return days.map((day, at) =>
    (days.length - 1 - at) % every === 0 ? (
      <text key={day} x={plot.middle(at, frame)} y={BOTTOM + frame.em * 1.6} textAnchor="middle" className={at === days.length - 1 ? 'viz-tick viz-value' : 'viz-tick'}>
        {weekday(day).slice(0, 2)}
      </text>
    ) : null,
  );
}

function Average({ plot: { average, mean, left, edge, y }, frame }: Parts) {
  if (average === 0) return null;
  return (
    <>
      <line x1={left(frame)} x2={edge(frame)} y1={y(average)} y2={y(average)} className="viz-average" />
      <text x={edge(frame) + 6} y={y(average) + frame.em / 3}>
        {mean}
      </text>
    </>
  );
}

function Peak({ counts, plot, frame }: Parts & { counts: number[] }) {
  const peak = Math.max(...counts);
  if (peak === 0) return null;
  return (
    <text x={plot.middle(counts.indexOf(peak), frame)} y={plot.y(peak) - 5} textAnchor="middle" className="viz-value">
      {peak}
    </text>
  );
}
