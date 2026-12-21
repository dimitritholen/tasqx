import { calendarDay } from '../state/due';
import type { BurnDay } from '../state/history';
import { ChartFrame } from './ChartFrame';
import { DataTable } from './DataTable';
import { Gridlines } from './Gridlines';
import { dayName, round, ticks } from './scale';
import type { Frame } from './useFrame';

const TOP = 12;
const BOTTOM = 206;

const open = (day: BurnDay) => day.active + day.notStarted;

/** Where everything stands: a day is a band as wide as every other, right of the figures and left of the end labels. */
function plotOf(days: BurnDay[]) {
  const last = days.at(-1)!;
  const scale = ticks(Math.max(...days.map((day) => day.scope)), 5);
  const top = scale.at(-1)!;
  const words = [`${open(last)} open`, `${last.done} done`];
  const left = ({ ch }: Frame) => Math.max(28, String(top).length * ch + 14);
  const edge = (frame: Frame) => frame.width - Math.max(...words.map((word) => word.length)) * frame.ch - 18;
  const band = (frame: Frame) => (edge(frame) - left(frame)) / days.length;
  const y = (value: number) => BOTTOM - (value / top) * (BOTTOM - TOP);
  return {
    last,
    scale,
    words,
    left,
    edge,
    band,
    y,
    middle: (at: number, frame: Frame) => left(frame) + (at + 0.5) * band(frame),
    steps: (value: (day: BurnDay) => number, frame: Frame) =>
      `M${round(left(frame))},${round(y(value(days[0]!)))}` +
      days.map((day, at) => `V${round(y(value(day)))}H${round(left(frame) + (at + 1) * band(frame))}`).join(''),
  };
}

type Parts = { plot: ReturnType<typeof plotOf>; frame: Frame };

/**
 * Style A3 of the owner's ruling: a stepped burn-up, where the gap between
 * scope and done is the open work. A day is a band, so today's level has a
 * length to be read by and an end.
 */
export function BurnUpChart({ days, now }: { days: BurnDay[]; now: number }) {
  const plot = plotOf(days);
  const { last } = plot;
  return (
    <ChartFrame
      label={`Burn-up from ${dayName(days[0]!.day, now)} to today: ${last.done} done, ${open(last)} open`}
      height={({ em }) => BOTTOM + em * 2}
      count={days.length}
      indexAt={(x, _y, frame) => {
        const at = Math.floor((x - plot.left(frame)) / plot.band(frame));
        return at >= 0 && at < days.length ? at : null;
      }}
      anchor={(at, frame) => ({ x: plot.middle(at, frame), y: TOP })}
      readout={(at) => {
        const day = days[at]!;
        return { title: dayName(day.day, now), values: [`scope ${day.scope}`, `done ${day.done}`, `active ${day.active}`, `not started ${day.notStarted}`] };
      }}
      tableLabel="Data table · ←/→ moves the day"
      table={
        <DataTable
          label="Burn-up by day"
          head={['Day', 'Scope', 'Done', 'Open', 'Active', 'Not started']}
          rows={[...days].reverse().map((day) => [dayName(day.day, now), day.scope, day.done, open(day), day.active, day.notStarted])}
        />
      }
    >
      {(frame, index) => (
        <>
          <Gridlines scale={plot.scale} y={plot.y} from={plot.left(frame)} to={plot.edge(frame)} frame={frame} />
          <Levels plot={plot} frame={frame} />
          <Dates days={days} plot={plot} frame={frame} now={now} />
          <Ends plot={plot} frame={frame} />
          {index !== null && <Cross x={plot.middle(index, frame)} scope={plot.y(days[index]!.scope)} done={plot.y(days[index]!.done)} />}
        </>
      )}
    </ChartFrame>
  );
}

function Levels({ plot, frame }: Parts) {
  const [scope, done] = [plot.steps((day) => day.scope, frame), plot.steps((day) => day.done, frame)];
  const close = `V${BOTTOM}H${round(plot.left(frame))}Z`;
  return (
    <>
      <path d={scope + close} className="viz-scope-area" />
      <path d={done + close} className="viz-ground" />
      <path d={done + close} className="viz-done-area" />
      <path d={scope} className="viz-line viz-scope" />
      <path d={done} className="viz-line viz-mint" />
    </>
  );
}

function Dates({ days, plot, frame, now }: Parts & { days: BurnDay[]; now: number }) {
  const { em, ch } = frame;
  const [start, edge] = [plot.left(frame), plot.edge(frame)];
  // As many dates as fit beside "today", each the length of "29 Dec".
  const fit = Math.max(1, Math.min(3, Math.floor((edge - start - 7 * ch) / (9 * ch))));
  const named = Array.from({ length: fit }, (_, at) => Math.round((at * (days.length - 1)) / fit));
  return (
    <>
      {named.map((at) => (
        <text key={at} x={at === 0 ? start : plot.middle(at, frame)} y={BOTTOM + em * 1.6} textAnchor={at === 0 ? 'start' : 'middle'} className="viz-tick">
          {calendarDay(days[at]!.day, now)}
        </text>
      ))}
      <text x={edge} y={BOTTOM + em * 1.6} textAnchor="end" className="viz-tick">
        today
      </text>
    </>
  );
}

/** Today's two levels, bracketed and named at the end of their lines. */
function Ends({ plot: { last, words, edge, y }, frame }: Parts) {
  const { em } = frame;
  const x = edge(frame);
  const doneAt = Math.min((y(last.done) + BOTTOM) / 2, BOTTOM - em * 0.4);
  // Two end labels nearer than a line is high would print over each other.
  const openAt = Math.min((y(last.scope) + y(last.done)) / 2, doneAt - em * 1.35);
  return (
    <>
      <circle cx={x} cy={y(last.scope)} r={3.5} className="viz-dot viz-dot-scope" />
      <circle cx={x} cy={y(last.done)} r={3.5} className="viz-dot viz-dot-mint" />
      {open(last) > 0 && <line x1={x + 7} x2={x + 7} y1={y(last.scope)} y2={y(last.done) - 1} className="viz-line viz-scope" />}
      {last.done > 0 && <line x1={x + 7} x2={x + 7} y1={y(last.done) + 1} y2={BOTTOM} className="viz-line viz-mint" />}
      <text x={x + 13} y={openAt + em / 3} className="viz-value">
        {words[0]}
      </text>
      <text x={x + 13} y={doneAt + em / 3} className="viz-value">
        {words[1]}
      </text>
    </>
  );
}

function Cross({ x, scope, done }: { x: number; scope: number; done: number }) {
  return (
    <>
      <line x1={x} x2={x} y1={TOP} y2={BOTTOM} className="viz-cross" />
      <circle cx={x} cy={scope} r={4} className="viz-dot viz-dot-scope" />
      <circle cx={x} cy={done} r={4} className="viz-dot viz-dot-mint" />
    </>
  );
}
