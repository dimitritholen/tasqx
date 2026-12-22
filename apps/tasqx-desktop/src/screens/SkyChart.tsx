import ForceGraph3D from '3d-force-graph';
import type { ForceGraph3DInstance } from '3d-force-graph';
import { useEffect, useRef } from 'react';

import { carryOver } from '../state/sky';
import type { Sky, SkyLink, SkyNode } from '../state/sky';

/**
 * The 3D "Sky" star map (#741): projects are stars, tasks orbit them, open
 * dependencies carry particles from blocker to blocked. It is its own chunk —
 * three.js stays out of every screen that does not open it — and it uses the
 * library's own spheres, so there is exactly one three.js instance in the page.
 * Pitfalls from the prototype: no d3ReheatSimulation() after graphData() (it
 * kills the render loop), and star size is capped upstream in buildSky.
 */

export interface SkyColors {
  star: string;
  status: Record<string, string>;
  orbit: string;
  open: string;
  closed: string;
}

/** What the nodes and links of whatever it draws look like. */
function paint(g: ForceGraph3DInstance, colors: SkyColors): ForceGraph3DInstance {
  return g
    .backgroundColor('rgba(0,0,0,0)')
    .nodeLabel((n: object) => (n as SkyNode).name)
    .nodeVal((n: object) => (n as SkyNode).val)
    .nodeColor((n: object) => {
      const task = (n as SkyNode).task;
      return task ? (colors.status[task.status] ?? colors.orbit) : colors.star;
    })
    .linkVisibility(true)
    .linkColor((l: object) => {
      const link = l as unknown as SkyLink;
      return link.kind === 'orbit' ? colors.orbit : link.open ? colors.open : colors.closed;
    })
    .linkOpacity(0.5)
    .linkDirectionalParticles((l: object) => ((l as unknown as SkyLink).kind === 'dep' && (l as unknown as SkyLink).open ? 3 : 0))
    .linkDirectionalParticleWidth(1.5);
}

export default function SkyChart({
  data,
  view,
  colors,
  onSelect,
  onFailed,
}: {
  data: Sky;
  /** What the reader chose to see. Another choice is laid out anew; the same one read again stays where it is (D350). */
  view: string;
  colors: SkyColors;
  onSelect(shortId: number): void;
  onFailed(reason: string): void;
}) {
  const host = useRef<HTMLDivElement>(null);
  // The graph is built once per mount; data and colours reach it below.
  const graph = useRef<ForceGraph3DInstance | null>(null);
  // `settled` once the layout came to rest, which is also when it is fitted to the frame: once per view.
  const drawn = useRef<Sky & { view: string | null; settled: boolean }>({ nodes: [], links: [], view: null, settled: false });
  const handlers = useRef({ onSelect, onFailed });
  useEffect(() => {
    handlers.current = { onSelect, onFailed };
  });

  useEffect(() => {
    const el = host.current;
    if (!el) return;
    try {
      const g = new ForceGraph3D(el, { controlType: 'orbit' }).width(el.clientWidth || 800).height(el.clientHeight || 520);
      g.onNodeClick((node) => {
        const task = (node as SkyNode).task;
        if (task) handlers.current.onSelect(task.short_id);
      });
      g.cooldownTime(4000).onEngineStop(() => {
        if (!drawn.current.settled) g.zoomToFit(400, 40);
        drawn.current.settled = true;
      });
      graph.current = g;
    } catch (err) {
      handlers.current.onFailed(err instanceof Error ? err.message : String(err));
      return;
    }
    const resize = new ResizeObserver(() => graph.current?.width(el.clientWidth).height(el.clientHeight));
    resize.observe(el);
    return () => {
      resize.disconnect();
      graph.current?._destructor();
      graph.current = null;
    };
  }, []);

  useEffect(() => {
    const g = graph.current;
    if (!g) return;
    const before = drawn.current;
    const settled = before.view === view && before.settled;
    const now = carryOver(before.view === view ? before : { nodes: [], links: [] }, data, settled);
    drawn.current = { ...now, view, settled };
    paint(g, colors).graphData(now);
  }, [data, view, colors]);

  return <div ref={host} className="sky-host" />;
}
