import { useLayoutEffect, useState } from 'react';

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
export function useFrame(): [plot: (node: HTMLElement | null) => void, probe: (node: HTMLElement | null) => void, frame: Frame] {
  const [plot, width] = useWidth(640);
  const [probe, ten] = useWidth(72);
  const ch = ten / 10;
  // Plex Mono is 0.6 em wide.
  return [plot, probe, { width, ch, em: ch / 0.6 }];
}
