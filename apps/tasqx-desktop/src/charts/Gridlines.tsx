import type { Frame } from './useFrame';

/** The value lines of a chart with their figures left of them; the line at zero is its axis. */
export function Gridlines({ scale, y, from, to, frame }: { scale: number[]; y: (value: number) => number; from: number; to: number; frame: Frame }) {
  return scale.map((value) => (
    <g key={value}>
      <line x1={from} x2={to} y1={y(value)} y2={y(value)} className={value === 0 ? 'viz-axis' : 'viz-grid'} />
      <text x={from - 8} y={y(value) + frame.em / 3} textAnchor="end">
        {value}
      </text>
    </g>
  ));
}
