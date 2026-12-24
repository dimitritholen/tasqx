import { useEffect, useLayoutEffect, useRef } from 'react';
import type { MutableRefObject } from 'react';

import type { GraphModel } from '../state/graph';
import type { GraphCamera } from '../state/graphViews';
import { createRenderer, followBox, guardWheel, holdFrame, readPalette, recolour, watchGestures } from './graphRenderer';
import type { Palette, Renderer } from './graphRenderer';

/**
 * The WebGL view of the graph model: Sigma.js drawing the Graphology instance
 * the screen owns. Sigma is imported on mount, not with the app — it is the
 * heaviest thing the app loads, and `sigma/rendering` needs a WebGL context
 * type jsdom does not have. On unmount the renderer's listeners are removed
 * and `kill()` releases its WebGL context and its listeners on the graph.
 */

/** True when this webview can hand out a WebGL context — else the list is the view. */
export function hasWebGL(): boolean {
  if (typeof WebGLRenderingContext === 'undefined') return false;
  try {
    const canvas = document.createElement('canvas');
    return Boolean(canvas.getContext('webgl2') ?? canvas.getContext('webgl'));
  } catch {
    return false;
  }
}

export interface GraphCanvasProps {
  graph: GraphModel;
  /** Another object whenever the model was brought in line; `inPlace` when what was drawn kept its places. */
  drawn: { inPlace: boolean };
  selectedNode: string | null;
  selectedEdge: string | null;
  focus: { id: string; seq: number } | null;
  /** A saved view's camera to move to; `seq` makes applying the same one twice a new request. */
  camera: { state: GraphCamera; seq: number } | null;
  /** Kept current with the camera, so a view can be saved with it. */
  cameraRef: MutableRefObject<GraphCamera | null>;
  theme: string;
  onNode(id: string): void;
  onEdge(id: string): void;
  /** A click on the canvas where there is nothing. */
  onStage(): void;
  onExpand(id: string): void;
  onHoverEdge(id: string | null): void;
  /** The reader drags, pans or zooms, or stopped. */
  onMoving(moving: boolean): void;
  /** WebGL was promised and then refused — the screen falls back to the list. */
  onFailed(reason: string): void;
}

function reducedMotion(): boolean {
  return typeof window.matchMedia === 'function' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

/** One renderer per graph instance, from mount to unmount; everything else reaches it through refs. */
function useRenderer(props: GraphCanvasProps) {
  const container = useRef<HTMLDivElement>(null);
  const renderer = useRef<Renderer | null>(null);
  const live = useRef(props);
  const palette = useRef<Palette>(null as unknown as Palette);
  palette.current ??= readPalette();

  useEffect(() => {
    live.current = props;
  });

  useEffect(() => {
    const element = container.current;
    if (element === null) return;
    let cancelled = false;
    let unwatch = () => {};
    let unfollow = () => {};
    const unguard = guardWheel(element);
    createRenderer(element, { props: live, palette }, () => !cancelled)
      .then((sigma) => {
        if (sigma === null) return;
        renderer.current = sigma;
        unfollow = followBox(sigma, element);
        unwatch = watchGestures(sigma, element, (moving) => live.current.onMoving(moving));
      })
      .catch((err: unknown) => {
        if (!cancelled) live.current.onFailed(err instanceof Error ? err.message : String(err));
      });
    return () => {
      cancelled = true;
      unwatch();
      unfollow();
      unguard();
      const sigma = renderer.current;
      renderer.current = null;
      sigma?.getCamera().removeAllListeners();
      sigma?.removeAllListeners();
      sigma?.kill();
    };
  }, [props.graph]);

  // The theme changed: re-read the colours and redraw.
  useEffect(() => {
    palette.current = readPalette();
    if (renderer.current !== null) recolour(renderer.current, palette.current);
  }, [props.theme]);

  return { container, renderer };
}

export function GraphCanvas(props: GraphCanvasProps) {
  const { container, renderer } = useRenderer(props);

  useLayoutEffect(() => {
    if (renderer.current !== null) holdFrame(renderer.current, props.drawn.inPlace);
  }, [renderer, props.drawn]);

  useEffect(() => {
    renderer.current?.refresh();
  }, [renderer, props.selectedNode, props.selectedEdge]);

  useEffect(() => {
    const sigma = renderer.current;
    const focus = props.focus;
    if (sigma === null || focus === null) return;
    const at = sigma.getNodeDisplayData(focus.id);
    if (at === undefined) return;
    void sigma.getCamera().animate({ x: at.x, y: at.y, ratio: 0.5 }, { duration: reducedMotion() ? 0 : 300 });
  }, [renderer, props.focus]);

  useEffect(() => {
    const sigma = renderer.current;
    if (sigma === null || props.camera === null) return;
    sigma.getCamera().setState(props.camera.state);
  }, [renderer, props.camera]);

  return (
    <div
      className="graph-canvas"
      ref={container}
      data-testid="graph-canvas"
      role="img"
      aria-label="Graph of the loaded neighbourhood. Use the list view for a keyboard-navigable table of the same nodes and edges."
    />
  );
}
