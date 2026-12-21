import { useId } from 'react';

import { cx } from '../ui/primitives';
import { monotone } from './scale';

const H = 48;
const PAD = 4;

/**
 * Style C1 of the owner's ruling: a trend that runs to the edges of its tile.
 * It shows shape only, so the tile says the numbers in words beside it.
 */
export function Spark({ series, tone }: { series: number[]; tone: 'mint' | 'sky' }) {
  const id = useId();
  const [low, high] = [Math.min(...series), Math.max(...series)];
  const points = series.map((value, at): [number, number] => [
    (at / Math.max(1, series.length - 1)) * 100,
    // A trend that never moved is a line through the middle, not along an edge.
    high === low ? H / 2 : H - PAD - ((value - low) / (high - low)) * (H - 2 * PAD),
  ]);
  const line = monotone(points);
  return (
    <svg className={cx('spark', `spark-${tone}`)} viewBox={`0 0 100 ${H}`} preserveAspectRatio="none" aria-hidden="true">
      <defs>
        <linearGradient id={id} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" className="spark-from" />
          <stop offset="1" className="spark-to" />
        </linearGradient>
      </defs>
      <path d={`${line}V${H}H0Z`} fill={`url(#${id})`} />
      <path d={line} className="spark-line" vectorEffect="non-scaling-stroke" />
    </svg>
  );
}
