import type { MutableRefObject } from 'react';
import type Sigma from 'sigma';

import type { GraphNodeType } from '../api/types';
import { isMac } from '../platform';
import type { EdgeAttrs, NodeAttrs } from '../state/graph';
import type { GraphCanvasProps } from './GraphCanvas';
import { drawNodeBox } from './graphNodeBox';

/** What Sigma is told: its settings, its colours, and who hears of a click or a gesture. */

export type Renderer = Sigma<NodeAttrs, EdgeAttrs>;

/** The D160 colours the WebGL draw needs as values, read from the live theme. */
export interface Palette {
  text: string;
  muted: string;
  accent: string;
  purple: string;
  warning: string;
  success: string;
  /** The box behind the label of a selected or hovered node, and its edge. */
  raised: string;
  outline: string;
}

export function readPalette(): Palette {
  const style = getComputedStyle(document.documentElement);
  const token = (name: string, fallback: string) => style.getPropertyValue(name).trim() || fallback;
  return {
    text: token('--color-text', '#E8ECF1'),
    muted: token('--color-muted', '#98A2B3'),
    accent: token('--color-accent', '#6AC4DC'),
    purple: token('--color-purple', '#BF5AF2'),
    warning: token('--color-warning', '#FFD60A'),
    success: token('--color-success', '#32D74B'),
    raised: token('--bg-raised', '#1A2A33'),
    outline: token('--border-control', '#6A8291'),
  };
}

const NODE_COLOR: Record<GraphNodeType, keyof Palette> = { task: 'accent', memory: 'purple', annotation: 'warning', project: 'success' };

/** Read on every frame, so a draw never closes over stale props or colours. */
export interface Live {
  props: MutableRefObject<GraphCanvasProps>;
  palette: MutableRefObject<Palette>;
}

function nodeReducer({ props, palette }: Live) {
  return (id: string, attrs: NodeAttrs) => {
    const selected = props.current.selectedNode === id;
    return {
      ...attrs,
      color: palette.current[NODE_COLOR[attrs.nodeType]],
      highlighted: selected,
      forceLabel: selected || attrs.fixed,
      zIndex: selected ? 1 : 0,
    };
  };
}

function edgeReducer({ props, palette }: Live) {
  return (id: string, attrs: EdgeAttrs) => {
    const colors = palette.current;
    const selected = props.current.selectedEdge === id;
    return {
      ...attrs,
      label: attrs.label ?? undefined,
      // Structural: the saturated accent, solid. Inferred: muted, dashed.
      color: selected ? colors.text : attrs.kind === 'inferred' ? colors.muted : colors.accent,
      size: selected ? attrs.size + 1 : attrs.size,
      forceLabel: selected,
    };
  };
}

/** How far the pointer may go between a press and its release for a click: a hand is not quite still. */
const CLICK_SLACK_PX = 4;

/**
 * Tell `onStage` of a click on the canvas where there is nothing. A drag that
 * ends there is none, wherever it began. Sigma goes by the number of moves, so
 * a quick drag is a click to it.
 */
function listenToStage(sigma: Renderer, onStage: () => void): void {
  let pressed: { x: number; y: number } | null = null;
  const press = ({ event }: { event: { x: number; y: number } }) => void (pressed = { x: event.x, y: event.y });
  for (const down of ['downNode', 'downEdge', 'downStage'] as const) sigma.on(down, press);
  sigma.on('clickStage', ({ event }) => {
    const isDrag = pressed !== null && Math.hypot(event.x - pressed.x, event.y - pressed.y) > CLICK_SLACK_PX;
    if (!isDrag) onStage();
  });
}

function listen(sigma: Renderer, { props }: Live): void {
  listenToStage(sigma, () => props.current.onStage());
  sigma.on('clickNode', ({ node }) => props.current.onNode(node));
  sigma.on('clickEdge', ({ edge }) => props.current.onEdge(edge));
  sigma.on('doubleClickNode', (event) => {
    event.preventSigmaDefault();
    props.current.onExpand(event.node);
  });
  sigma.on('enterEdge', ({ edge }) => props.current.onHoverEdge(edge));
  sigma.on('leaveEdge', () => props.current.onHoverEdge(null));
  sigma.getCamera().on('updated', (state) => {
    props.current.cameraRef.current = { ...state };
  });
}

/**
 * Sigma zooms on every turn of the wheel. Here only Ctrl and the wheel do, as
 * does a pinch on a touchpad, which arrives as that, and on a Mac ⌘ and the
 * wheel. Any other turn is kept from Sigma, so it scrolls the page. The result
 * stops listening.
 */
export function guardWheel(element: HTMLElement): () => void {
  const onWheel = (event: WheelEvent) => {
    // Without preventDefault the web view may zoom the whole page along.
    if (event.ctrlKey || (isMac() && event.metaKey)) event.preventDefault();
    else event.stopPropagation();
  };
  // Capture: Sigma listens on a canvas inside the element.
  element.addEventListener('wheel', onWheel, { capture: true, passive: false });
  return () => element.removeEventListener('wheel', onWheel, { capture: true });
}

/** The colours Sigma keeps as settings; it asks for all others on every frame. */
function labelColors(palette: Palette) {
  return { labelColor: { color: palette.text }, edgeLabelColor: { color: palette.muted } };
}

/** Draw in the colours of `palette` from now on. */
export function recolour(sigma: Renderer, palette: Palette): void {
  sigma.setSettings(labelColors(palette));
  sigma.refresh();
}

/** Sigma, imported when the first canvas mounts, or null when `wanted` says it is not needed any more. */
export async function createRenderer(element: HTMLElement, live: Live, wanted: () => boolean): Promise<Renderer | null> {
  const [{ default: SigmaClass }, { EdgeDashedProgram, EdgeLineProgram }] = await Promise.all([import('sigma'), import('./graphEdgeProgram')]);
  if (!wanted()) return null;
  const sigma = new SigmaClass<NodeAttrs, EdgeAttrs>(live.props.current.graph, element, {
    renderEdgeLabels: true,
    // The stage is sized by CSS; a collapsed layout must not throw.
    allowInvalidContainer: true,
    enableEdgeEvents: true,
    defaultEdgeType: 'line',
    edgeProgramClasses: { line: EdgeLineProgram, dashed: EdgeDashedProgram },
    ...labelColors(live.palette.current),
    defaultDrawNodeHover: (context, data, settings) => drawNodeBox(context, data, { palette: live.palette.current, settings }),
    nodeReducer: nodeReducer(live),
    edgeReducer: edgeReducer(live),
  });
  listen(sigma, live);
  return sigma;
}

/**
 * Sigma fits its frame to the outermost nodes, so one node more would shift
 * and scale all the others. What is drawn in place keeps the frame it had; one
 * node alone has none to keep.
 */
export function holdFrame(sigma: Renderer, inPlace: boolean): void {
  const frame = sigma.getCustomBBox() ?? sigma.getBBox();
  const isWide = frame.x[1] > frame.x[0] || frame.y[1] > frame.y[0];
  sigma.setCustomBBox(inPlace && isWide ? frame : null);
}

/**
 * Keep the drawing the size of its box: Sigma measures that only when the window
 * changes or at a refresh, and the pane beside it changes it without either. An
 * observer runs after layout and before the paint, so what is drawn there and
 * then never shows at the old size. The canvases have no part in the size of the
 * box, so a redraw does not call for another.
 *
 * An observer tells only of a size other than the last it told, and any redraw
 * may take a size before it has: the click that opens the pane does. If the pane
 * is closed again before the next frame, the box is back at the size last told
 * and the drawing is not. So a size taken elsewhere is observed afresh, which is
 * always told. The result stops following.
 */
export function followBox(sigma: Renderer, element: HTMLElement): () => void {
  if (typeof ResizeObserver === 'undefined') return () => {};
  let isTold = false;
  const watch = new ResizeObserver(() => {
    const [drawn, width, height] = [sigma.getDimensions(), element.offsetWidth, element.offsetHeight];
    const isShown = width > 0 && height > 0;
    if (!isShown || (drawn.width === width && drawn.height === height)) return;
    isTold = true;
    sigma.refresh();
    isTold = false;
  });
  const observeAfresh = () => {
    if (isTold) return;
    watch.unobserve(element);
    watch.observe(element);
  };
  watch.observe(element);
  sigma.on('resize', observeAfresh);
  return () => {
    sigma.off('resize', observeAfresh);
    watch.disconnect();
  };
}

/** How long the canvas is still before a gesture is over: a wheel zoom is many small ones, and a double click two. */
export const GESTURE_REST_MS = 500;

/**
 * Tell `onMoving` when the reader starts to drag, pan or zoom and when that has
 * come to rest. The result stops watching, and ends a gesture that is going on.
 */
export function watchGestures(sigma: Renderer, element: HTMLElement, onMoving: (moving: boolean) => void): () => void {
  let held = false;
  let moving = false;
  let rest: ReturnType<typeof setTimeout> | undefined;
  const tell = (now: boolean) => {
    if (now !== moving) onMoving((moving = now));
  };
  const moved = () => {
    clearTimeout(rest);
    tell(true);
    if (!held) rest = setTimeout(() => tell(false), GESTURE_REST_MS);
  };
  const press = () => {
    held = true;
    moved();
  };
  const release = () => {
    if (!held) return;
    held = false;
    moved();
  };
  element.addEventListener('pointerdown', press);
  // The pointer may be let go outside the canvas.
  const releases = ['pointerup', 'pointercancel', 'blur'] as const;
  for (const name of releases) window.addEventListener(name, release);
  sigma.getCamera().on('updated', moved);
  return () => {
    element.removeEventListener('pointerdown', press);
    for (const name of releases) window.removeEventListener(name, release);
    clearTimeout(rest);
    tell(false);
  };
}
