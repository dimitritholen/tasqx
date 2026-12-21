import { cx } from '../ui/primitives';
import { round } from './scale';

const H = 48;
const PAD = 4;

/**
 * Style C1 of the owner's ruling: a trend that runs to the edges of its tile,
 * drawn from zero and never between two values nobody counted (D328). A count
 * that holds until it changes is `steps`; what each day or week brought is
 * `columns`; a value that a week may not have is `points`. The last column is
 * outlined: it is not over. The numbers are in the Charts screen's tables.
 */
export function Spark({ series, tone, shape }: { series: (number | null)[]; tone: 'mint' | 'sky'; shape: 'steps' | 'columns' | 'points' }) {
  const top = Math.max(1, ...series.map((value) => value ?? 0));
  const band = 100 / Math.max(1, series.length);
  const y = (value: number) => round(H - (value / top) * (H - PAD));
  const step = series.map((value, at) => `${at === 0 ? 'M0,' : 'V'}${y(value ?? 0)}H${round((at + 1) * band)}`).join('');
  return (
    <svg className={cx('spark', `spark-${tone}`)} viewBox={`0 0 100 ${H}`} preserveAspectRatio="none" aria-hidden="true" data-shape={shape}>
      {shape === 'steps' && (
        <>
          <path d={`${step}V${H}H0Z`} className="spark-area" />
          <path d={step} className="spark-line" vectorEffect="non-scaling-stroke" />
        </>
      )}
      {shape === 'columns' &&
        series.map((value, at) =>
          value === null || value === 0 ? null : (
            <rect
              key={at}
              x={round(at * band + band * 0.12)}
              y={y(value)}
              width={round(band * 0.76)}
              height={round(H - y(value))}
              className={at === series.length - 1 ? 'spark-column spark-column-now' : 'spark-column'}
              vectorEffect="non-scaling-stroke"
            />
          ),
        )}
      {shape === 'points' &&
        // A dot is a line of no length with a round end, so stretching the drawing leaves it round.
        series.map((value, at) =>
          value === null ? null : <path key={at} d={`M${round((at + 0.5) * band)},${Math.min(H - PAD, y(value))}h0`} className="spark-point" vectorEffect="non-scaling-stroke" />,
        )}
    </svg>
  );
}
