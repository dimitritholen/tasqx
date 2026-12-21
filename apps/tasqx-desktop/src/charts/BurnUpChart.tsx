import { calendarDay } from '../state/due';
import type { BurnDay } from '../state/history';
import { ChartFrame, DataTable } from './ChartFrame';
import { dayName, round, ticks } from './scale';

const H = 232;
const PLOT = { top: 12, bottom: 206, left: 40, right: 84 } as const;
/** Two end labels nearer than this would print over each other. */
const LABEL_GAP = 16;

/** Style A3 of the owner's ruling: a stepped burn-up, where the gap between scope and done is the open work. */
export function BurnUpChart({ days, now }: { days: BurnDay[]; now: number }) {
  const last = days.at(-1)!;
  const open = (day: BurnDay) => day.active + day.waiting;
  const scale = ticks(Math.max(...days.map((day) => day.scope)), 5);
  const top = scale.at(-1)!;
  const y = (value: number) => PLOT.bottom - (value / top) * (PLOT.bottom - PLOT.top);
  const x = (at: number, width: number) => PLOT.left + (at / Math.max(1, days.length - 1)) * (width - PLOT.left - PLOT.right);
  const step = (value: (day: BurnDay) => number, width: number) =>
    days.map((day, at) => (at === 0 ? `M${PLOT.left},${round(y(value(day)))}` : `H${round(x(at, width))}V${round(y(value(day)))}`)).join('');

  return (
    <ChartFrame
      label={`Burn-up from ${dayName(days[0]!.day, now)} to today: ${last.done} done, ${open(last)} open`}
      height={H}
      count={days.length}
      indexAt={(px, _py, width) => {
        const at = Math.round(((px - PLOT.left) / (width - PLOT.left - PLOT.right)) * (days.length - 1));
        return at >= 0 && at < days.length ? at : null;
      }}
      anchor={(at, width) => ({ x: x(at, width), y: PLOT.top })}
      readout={(at) => {
        const day = days[at]!;
        return { title: dayName(day.day, now), values: [`scope ${day.scope}`, `done ${day.done}`, `active ${day.active}`, `waiting ${day.waiting}`] };
      }}
      tableLabel="Data table · ←/→ moves the day"
      table={
        <DataTable
          label="Burn-up by day"
          head={['Day', 'Scope', 'Done', 'Active', 'Waiting']}
          rows={[...days].reverse().map((day) => [dayName(day.day, now), day.scope, day.done, day.active, day.waiting])}
        />
      }
    >
      {(width, index) => {
        const [scope, done] = [step((day) => day.scope, width), step((day) => day.done, width)];
        const edge = width - PLOT.right;
        const close = `V${PLOT.bottom}H${PLOT.left}Z`;
        const doneAt = (y(last.done) + PLOT.bottom) / 2;
        const openAt = Math.min((y(last.scope) + y(last.done)) / 2, doneAt - LABEL_GAP);
        const named = [0, 1, 2].map((third) => Math.round((third * (days.length - 1)) / 3));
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
            <path d={scope + close} className="viz-scope-area" />
            <path d={done + close} className="viz-ground" />
            <path d={done + close} className="viz-done-area" />
            {named.map((at) => (
              <text key={at} x={x(at, width)} y={H - 6} textAnchor={at === 0 ? 'start' : 'middle'}>
                {calendarDay(days[at]!.day, now)}
              </text>
            ))}
            <text x={edge} y={H - 6} textAnchor="end">
              today
            </text>
            <path d={scope} className="viz-line viz-scope" />
            <path d={done} className="viz-line viz-mint" />
            {open(last) > 0 && <line x1={edge + 5} x2={edge + 5} y1={y(last.scope)} y2={y(last.done) - 1} className="viz-line viz-scope" />}
            {last.done > 0 && <line x1={edge + 5} x2={edge + 5} y1={y(last.done) + 1} y2={PLOT.bottom} className="viz-line viz-mint" />}
            <text x={edge + 12} y={openAt + 4} className="viz-value">
              {open(last)} open
            </text>
            <text x={edge + 12} y={doneAt + 4} className="viz-value">
              {last.done} done
            </text>
            {index !== null && (
              <>
                <line x1={x(index, width)} x2={x(index, width)} y1={PLOT.top} y2={PLOT.bottom} className="viz-cross" />
                <circle cx={x(index, width)} cy={y(days[index]!.scope)} r={4} className="viz-dot viz-dot-scope" />
                <circle cx={x(index, width)} cy={y(days[index]!.done)} r={4} className="viz-dot viz-dot-mint" />
              </>
            )}
          </>
        );
      }}
    </ChartFrame>
  );
}
