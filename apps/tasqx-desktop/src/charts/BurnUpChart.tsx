import { calendarDay } from '../state/due';
import type { BurnDay } from '../state/history';
import { ChartFrame, DataTable } from './ChartFrame';
import type { Frame } from './ChartFrame';
import { dayName, round, ticks } from './scale';

const TOP = 12;
const BOTTOM = 206;

/**
 * Style A3 of the owner's ruling: a stepped burn-up, where the gap between
 * scope and done is the open work. A day is a band as wide as every other, so
 * today's level has a length to be read by and an end.
 */
export function BurnUpChart({ days, now }: { days: BurnDay[]; now: number }) {
  const last = days.at(-1)!;
  const open = (day: BurnDay) => day.active + day.waiting;
  const scale = ticks(Math.max(...days.map((day) => day.scope)), 5);
  const top = scale.at(-1)!;
  const words = [`${open(last)} open`, `${last.done} done`];
  const left = ({ ch }: Frame) => Math.max(28, String(top).length * ch + 14);
  const edgeOf = (frame: Frame) => frame.width - Math.max(...words.map((word) => word.length)) * frame.ch - 18;
  const band = (frame: Frame) => (edgeOf(frame) - left(frame)) / days.length;
  const middle = (at: number, frame: Frame) => left(frame) + (at + 0.5) * band(frame);
  const y = (value: number) => BOTTOM - (value / top) * (BOTTOM - TOP);
  const step = (value: (day: BurnDay) => number, frame: Frame) =>
    `M${round(left(frame))},${round(y(value(days[0]!)))}` +
    days.map((day, at) => `V${round(y(value(day)))}H${round(left(frame) + (at + 1) * band(frame))}`).join('');

  return (
    <ChartFrame
      label={`Burn-up from ${dayName(days[0]!.day, now)} to today: ${last.done} done, ${open(last)} open`}
      height={({ em }) => BOTTOM + em * 2}
      count={days.length}
      indexAt={(px, _py, frame) => {
        const at = Math.floor((px - left(frame)) / band(frame));
        return at >= 0 && at < days.length ? at : null;
      }}
      anchor={(at, frame) => ({ x: middle(at, frame), y: TOP })}
      readout={(at) => {
        const day = days[at]!;
        return { title: dayName(day.day, now), values: [`scope ${day.scope}`, `done ${day.done}`, `active ${day.active}`, `waiting ${day.waiting}`] };
      }}
      tableLabel="Data table · ←/→ moves the day"
      table={
        <DataTable
          label="Burn-up by day"
          head={['Day', 'Scope', 'Done', 'Open', 'Active', 'Waiting']}
          rows={[...days].reverse().map((day) => [dayName(day.day, now), day.scope, day.done, open(day), day.active, day.waiting])}
        />
      }
    >
      {(frame, index) => {
        const { em, ch } = frame;
        const [scope, done] = [step((day) => day.scope, frame), step((day) => day.done, frame)];
        const [start, edge] = [left(frame), edgeOf(frame)];
        const close = `V${BOTTOM}H${round(start)}Z`;
        const doneAt = Math.min((y(last.done) + BOTTOM) / 2, BOTTOM - em * 0.4);
        // Two end labels nearer than a line is high would print over each other.
        const openAt = Math.min((y(last.scope) + y(last.done)) / 2, doneAt - em * 1.35);
        // As many dates as fit beside "today", each the length of "29 Dec".
        const fit = Math.max(1, Math.min(3, Math.floor((edge - start - 7 * ch) / (9 * ch))));
        const named = Array.from({ length: fit }, (_, at) => Math.round((at * (days.length - 1)) / fit));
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
            <path d={scope + close} className="viz-scope-area" />
            <path d={done + close} className="viz-ground" />
            <path d={done + close} className="viz-done-area" />
            {named.map((at) => (
              <text key={at} x={at === 0 ? start : middle(at, frame)} y={BOTTOM + em * 1.6} textAnchor={at === 0 ? 'start' : 'middle'} className="viz-tick">
                {calendarDay(days[at]!.day, now)}
              </text>
            ))}
            <text x={edge} y={BOTTOM + em * 1.6} textAnchor="end" className="viz-tick">
              today
            </text>
            <path d={scope} className="viz-line viz-scope" />
            <path d={done} className="viz-line viz-mint" />
            <circle cx={edge} cy={y(last.scope)} r={3.5} className="viz-dot viz-dot-scope" />
            <circle cx={edge} cy={y(last.done)} r={3.5} className="viz-dot viz-dot-mint" />
            {open(last) > 0 && <line x1={edge + 7} x2={edge + 7} y1={y(last.scope)} y2={y(last.done) - 1} className="viz-line viz-scope" />}
            {last.done > 0 && <line x1={edge + 7} x2={edge + 7} y1={y(last.done) + 1} y2={BOTTOM} className="viz-line viz-mint" />}
            <text x={edge + 13} y={openAt + em / 3} className="viz-value">
              {words[0]}
            </text>
            <text x={edge + 13} y={doneAt + em / 3} className="viz-value">
              {words[1]}
            </text>
            {index !== null && (
              <>
                <line x1={middle(index, frame)} x2={middle(index, frame)} y1={TOP} y2={BOTTOM} className="viz-cross" />
                <circle cx={middle(index, frame)} cy={y(days[index]!.scope)} r={4} className="viz-dot viz-dot-scope" />
                <circle cx={middle(index, frame)} cy={y(days[index]!.done)} r={4} className="viz-dot viz-dot-mint" />
              </>
            )}
          </>
        );
      }}
    </ChartFrame>
  );
}
