import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { KeyboardEvent, PointerEvent, ReactNode } from 'react';

import { cx } from '../ui/primitives';
import { setChartKeys } from './chartKeys';

/** An element's own width, so a chart draws its text at the size the tokens give it, never scaled. */
export function useWidth(fallback: number): [(node: HTMLElement | null) => void, number] {
  const [node, setNode] = useState<HTMLElement | null>(null);
  const [width, setWidth] = useState(fallback);
  useLayoutEffect(() => {
    if (node === null) return;
    const read = () => setWidth((was) => (node.clientWidth > 0 ? node.clientWidth : was));
    read();
    if (typeof ResizeObserver === 'undefined') return;
    const watch = new ResizeObserver(read);
    watch.observe(node);
    return () => watch.disconnect();
  }, [node]);
  return [setNode, width];
}

/** The room a chart draws in: its width, and the size its labels have right now, so its margins and ticks follow the text. */
export interface Frame {
  width: number;
  /** How wide one character of a label is. */
  ch: number;
  /** The labels' font size. */
  em: number;
}

/** The width of the plot and of ten characters in its own font, both kept while either changes. */
function useFrame(): [plot: (node: HTMLElement | null) => void, probe: (node: HTMLElement | null) => void, frame: Frame] {
  const [plot, width] = useWidth(640);
  const [probe, ten] = useWidth(72);
  const ch = ten / 10;
  // Plex Mono is 0.6 em wide.
  return [plot, probe, { width, ch, em: ch / 0.6 }];
}

/** What one point of a chart says: its name, then each value with its word. */
export type Readout = { title: string; values: string[] };

/**
 * The part every drawn chart shares (D328): one Tab stop that the arrow keys
 * walk and the pointer follows, with the same readout for both. It is a slider
 * to a screen reader, because that is the control whose arrows speak a value;
 * the drawing itself is hidden, and `table` holds every number in it.
 */
export function ChartFrame({
  label,
  height,
  count,
  column = 1,
  indexAt,
  anchor,
  readout,
  table,
  tableLabel = 'Data table',
  children,
}: {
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
}) {
  const [setPlot, setProbe, frame] = useFrame();
  const { width } = frame;
  const [picked, setPicked] = useState<number | null>(null);
  const plot = useRef<HTMLDivElement | null>(null);
  // Fewer days after a range change: a pick past the end is no pick.
  const index = picked !== null && picked < count ? picked : null;

  function onKeyDown(event: KeyboardEvent): void {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const from = index ?? count - 1;
    const moves: Record<string, number> = {
      ArrowLeft: from - column,
      ArrowRight: from + column,
      ArrowUp: from - 1,
      ArrowDown: from + 1,
      Home: 0,
      End: count - 1,
    };
    const next = moves[event.key];
    if (next === undefined || count === 0) return;
    event.preventDefault();
    // A step off the calendar's edge stays put rather than landing on another weekday.
    if (next >= 0 && next < count) setPicked(next);
    else if (column === 1) setPicked(Math.max(0, Math.min(count - 1, next)));
  }

  function onPointerMove(event: PointerEvent): void {
    const box = plot.current?.getBoundingClientRect();
    if (box !== undefined) setPicked(indexAt(event.clientX - box.left, event.clientY - box.top, frame));
  }

  // A chart that leaves the screen with the focus in it blurs nothing.
  useEffect(() => () => setChartKeys(false), []);

  const tall = height(frame);
  const spoken = readout(index ?? count - 1);
  const at = index === null ? null : anchor(index, frame);
  return (
    <div className="viz">
      <div
        className="viz-plot"
        ref={(node) => {
          plot.current = node;
          setPlot(node);
        }}
        role="slider"
        tabIndex={0}
        aria-label={label}
        aria-orientation="horizontal"
        aria-valuemin={1}
        aria-valuemax={count}
        aria-valuenow={(index ?? count - 1) + 1}
        aria-valuetext={[spoken.title, ...spoken.values].join(', ')}
        onKeyDown={onKeyDown}
        onFocus={(event) => {
          setChartKeys(true);
          if (event.target.matches(':focus-visible') && index === null) setPicked(count - 1);
        }}
        onBlur={() => {
          setChartKeys(false);
          setPicked(null);
        }}
        onPointerMove={onPointerMove}
        onPointerLeave={() => setPicked(null)}
      >
        <i className="viz-probe" ref={setProbe} aria-hidden="true">
          0000000000
        </i>
        <svg width={width} height={tall} viewBox={`0 0 ${width} ${tall}`} aria-hidden="true">
          {children(frame, index)}
        </svg>
        {at !== null && (
          <div
            className={cx('viz-tip', at.x > width / 2 && 'viz-tip-left')}
            style={{ left: at.x, top: at.y }}
            aria-hidden="true"
          >
            <b>{spoken.title}</b>
            {spoken.values.map((value) => (
              <span key={value}>{value}</span>
            ))}
          </div>
        )}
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

/** A numbers table under a chart: the first column names the row. */
export function DataTable({ label, head, rows }: { label: string; head: string[]; rows: (string | number)[][] }) {
  return (
    <table className="viz-table" aria-label={label}>
      <thead>
        <tr>
          {head.map((name) => (
            <th scope="col" key={name}>
              {name}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {rows.map((row) => (
          <tr key={row[0]}>
            <th scope="row">{row[0]}</th>
            {row.slice(1).map((value, at) => (
              <td key={head[at + 1]}>{value}</td>
            ))}
          </tr>
        ))}
      </tbody>
    </table>
  );
}
