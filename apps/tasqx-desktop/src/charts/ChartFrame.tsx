import { useEffect, useState } from 'react';
import type { KeyboardEvent, PointerEvent, ReactNode } from 'react';

import { cx } from '../ui/primitives';
import { setChartKeys } from './chartKeys';
import { useFrame } from './useFrame';
import type { Frame } from './useFrame';

/** What one point of a chart says: its name, then each value with its word. */
export type Readout = { title: string; values: string[] };

export interface ChartFrameProps {
  label: string;
  height: (frame: Frame) => number;
  count: number;
  /** How many points ←/→ move; ↑/↓ always move one. A calendar's columns are weeks. */
  column?: number;
  /** The point under the pointer, or null for none. */
  indexAt: (x: number, y: number, frame: Frame) => number | null;
  /** Where a point's readout hangs. */
  anchor: (index: number, frame: Frame) => { x: number; y: number };
  readout: (index: number) => Readout;
  table?: ReactNode;
  tableLabel?: string;
  children: (frame: Frame, index: number | null) => ReactNode;
}

/** Where a key takes the readout from `from`, or null for a key that moves nothing. */
function stepTo(key: string, from: number, count: number, column: number): number | null {
  const moves: Record<string, number> = {
    ArrowLeft: from - column,
    ArrowRight: from + column,
    ArrowUp: from - 1,
    ArrowDown: from + 1,
    Home: 0,
    End: count - 1,
  };
  const next = moves[key];
  if (next === undefined || count === 0) return null;
  if (next >= 0 && next < count) return next;
  // A step off the calendar's edge stays put rather than landing on another weekday.
  return column === 1 ? Math.max(0, Math.min(count - 1, next)) : from;
}

/** The point the arrow keys or the pointer are on, and the handlers that move it. */
function usePick({ count, column = 1, indexAt }: ChartFrameProps, frame: Frame) {
  const [picked, setPicked] = useState<number | null>(null);
  // Fewer days after a range change: a pick past the end is no pick.
  const index = picked !== null && picked < count ? picked : null;
  // A chart that leaves the screen with the focus in it blurs nothing.
  useEffect(() => () => setChartKeys(false), []);
  return {
    index,
    onKeyDown(event: KeyboardEvent): void {
      if (event.ctrlKey || event.metaKey || event.altKey) return;
      const next = stepTo(event.key, index ?? count - 1, count, column);
      if (next === null) return;
      event.preventDefault();
      setPicked(next);
    },
    onFocus(event: { target: Element }): void {
      setChartKeys(true);
      if (event.target.matches(':focus-visible') && index === null) setPicked(count - 1);
    },
    onBlur(): void {
      setChartKeys(false);
      setPicked(null);
    },
    onPointerMove(event: PointerEvent<HTMLElement>): void {
      const box = event.currentTarget.getBoundingClientRect();
      setPicked(indexAt(event.clientX - box.left, event.clientY - box.top, frame));
    },
    onPointerLeave: () => setPicked(null),
  };
}

/**
 * The part every drawn chart shares (D328): one Tab stop that the arrow keys
 * walk and the pointer follows, with the same readout for both. It is a slider
 * to a screen reader, because that is the control whose arrows speak a value;
 * the drawing itself is hidden, and `table` holds every number in it.
 */
export function ChartFrame(props: ChartFrameProps) {
  const { label, height, count, anchor, readout, table, tableLabel = 'Data table', children } = props;
  const [plot, probe, frame] = useFrame();
  const { index, ...handlers } = usePick(props, frame);
  const tall = height(frame);
  const spoken = readout(index ?? count - 1);
  return (
    <div className="viz">
      <div
        className="viz-plot"
        ref={plot}
        role="slider"
        tabIndex={0}
        aria-label={label}
        aria-orientation="horizontal"
        aria-valuemin={1}
        aria-valuemax={count}
        aria-valuenow={(index ?? count - 1) + 1}
        aria-valuetext={[spoken.title, ...spoken.values].join(', ')}
        {...handlers}
      >
        <i className="viz-probe" ref={probe} aria-hidden="true">
          0000000000
        </i>
        <svg width={frame.width} height={tall} viewBox={`0 0 ${frame.width} ${tall}`} aria-hidden="true">
          {children(frame, index)}
        </svg>
        {index !== null && <Tip readout={spoken} at={anchor(index, frame)} width={frame.width} />}
      </div>
      {table !== undefined && (
        <details className="viz-data">
          <summary>{tableLabel}</summary>
          <div className="viz-data-scroll">{table}</div>
        </details>
      )}
    </div>
  );
}

function Tip({ readout, at, width }: { readout: Readout; at: { x: number; y: number }; width: number }) {
  return (
    <div className={cx('viz-tip', at.x > width / 2 && 'viz-tip-left')} style={{ left: at.x, top: at.y }} aria-hidden="true">
      <b>{readout.title}</b>
      {readout.values.map((value) => (
        <span key={value}>{value}</span>
      ))}
    </div>
  );
}
