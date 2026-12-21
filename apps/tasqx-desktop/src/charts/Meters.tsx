import type { ReactNode } from 'react';

import { useWidth } from './ChartFrame';

export type MeterRow = {
  id: string;
  label: ReactNode;
  /** What the bar measures, for a screen reader. */
  name: string;
  value: number;
  limit: number;
  format: (value: number) => string;
  note: string;
};

/** Style F2 of the owner's ruling: a bar per limit, which passes its mark when the limit is passed. */
export function Meters({ rows }: { rows: MeterRow[] }) {
  return (
    <ul className="meters">
      {rows.map((row) => (
        <Meter row={row} key={row.id} />
      ))}
    </ul>
  );
}

function Meter({ row }: { row: MeterRow }) {
  const [measure, width] = useWidth(320);
  const over = row.value > row.limit;
  // Past the limit the bar is the value and the mark moves in, so how far past it is can be seen.
  const full = Math.max(row.value, row.limit);
  const at = (value: number) => (value / full) * width;
  const said = `${row.format(row.value)} of ${row.format(row.limit)}`;
  return (
    <li className={over ? 'meter meter-over' : 'meter'}>
      <div className="meter-top">
        <span className="meter-label">{row.label}</span>
        <span className="meter-said">{said}</span>
      </div>
      <div
        ref={measure}
        role="meter"
        aria-label={row.name}
        aria-valuemin={0}
        aria-valuemax={full}
        aria-valuenow={row.value}
        aria-valuetext={over ? `${said}, over the limit` : said}
      >
        <svg width={width} height={16} viewBox={`0 0 ${width} 16`} aria-hidden="true">
          <rect x={0.5} y={4.5} width={Math.max(0, width - 1)} height={7} rx={3.5} className="meter-track" />
          <rect y={4} width={at(row.value)} height={8} rx={Math.min(4, at(row.value) / 2)} className="meter-fill" />
          {over && <rect x={at(row.limit) - 1} width={2} height={16} className="meter-limit" />}
        </svg>
      </div>
      <p className="meter-note">
        {over && <b>! over limit</b>}
        {row.note}
      </p>
    </li>
  );
}
