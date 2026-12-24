import { fireEvent, render, waitFor } from '@testing-library/react';
import { createRef } from 'react';

import { createGraphModel } from '../state/graph';
import { syncGraphModel } from '../state/graphSync';
import type { GraphCamera } from '../state/graphViews';
import { graphEdge, graphNode, graphResult } from '../test/scripted';
import { graphDataOf } from '../state/graph';
import { GraphCanvas, hasWebGL } from './GraphCanvas';
import { GESTURE_REST_MS } from './graphRenderer';

/**
 * jsdom has no WebGL, so Sigma is replaced by a recorder: what is asserted is
 * the lifecycle GraphCanvas owns — one renderer on the screen's model, the
 * D160 edge programs, and `kill()` plus listener removal on unmount.
 */
const AS_DRAWN = vi.hoisted(() => ({ x: [0, 1], y: [0, 1] }));
const sigmas = vi.hoisted(() => [] as FakeSigma[]);

interface FakeSigma {
  graph: unknown;
  settings: Record<string, unknown>;
  handlers: Map<string, (payload: unknown) => void>;
  kill: ReturnType<typeof vi.fn>;
  removeAllListeners: ReturnType<typeof vi.fn>;
  cameraListeners: ReturnType<typeof vi.fn>;
  cameraUpdated: (() => void)[];
  frame: unknown;
  size: { width: number; height: number };
  refresh: ReturnType<typeof vi.fn>;
}

vi.mock('sigma', () => ({
  default: class {
    handlers = new Map<string, (payload: unknown) => void>();
    kill = vi.fn();
    removeAllListeners = vi.fn();
    cameraListeners = vi.fn();
    cameraUpdated: (() => void)[] = [];
    frame: unknown = null;
    private readonly camera = {
      on: (_event: string, handler: () => void) => void this.cameraUpdated.push(handler),
      removeAllListeners: this.cameraListeners,
      animate: vi.fn(),
      setState: vi.fn(),
    };

    constructor(
      readonly graph: unknown,
      _container: HTMLElement,
      readonly settings: Record<string, unknown>,
    ) {
      sigmas.push(this as unknown as FakeSigma);
    }

    on(event: string, handler: (payload: unknown) => void) {
      this.handlers.set(event, handler);
      return this;
    }

    off = vi.fn();

    getCamera() {
      return this.camera;
    }

    getNodeDisplayData() {
      return { x: 0.5, y: 0.5 };
    }

    getBBox() {
      return AS_DRAWN;
    }

    getCustomBBox() {
      return this.frame;
    }

    setCustomBBox(frame: unknown) {
      this.frame = frame;
    }

    size = { width: 800, height: 520 };
    getDimensions() {
      return this.size;
    }

    refresh = vi.fn();

    setSettings(settings: Record<string, unknown>) {
      Object.assign(this.settings, settings);
    }
  },
}));

vi.mock('./graphEdgeProgram', () => ({
  EdgeLineProgram: class EdgeLineProgram {},
  EdgeDashedProgram: class EdgeDashedProgram {},
}));

function props() {
  const graph = createGraphModel();
  syncGraphModel(
    graph,
    graphDataOf(graphResult('task:a', [graphNode('task:a'), graphNode('memory:b')], [graphEdge('task:a', 'memory:b')])),
    {},
  );
  return {
    graph,
    drawn: { inPlace: false },
    selectedNode: null,
    selectedEdge: null,
    focus: null,
    camera: null,
    cameraRef: createRef<GraphCamera | null>() as { current: GraphCamera | null },
    theme: 'dark',
    onNode: vi.fn(),
    onEdge: vi.fn(),
    onStage: vi.fn(),
    onExpand: vi.fn(),
    onHoverEdge: vi.fn(),
    onMoving: vi.fn(),
    onFailed: vi.fn(),
  };
}

beforeEach(() => {
  sigmas.length = 0;
});

test('WebGL is reported missing where the webview has none', () => {
  expect(hasWebGL()).toBe(false);
});

test('draws the screen’s model with a dashed program for inferred edges, and kills the renderer on unmount', async () => {
  const p = props();
  const view = render(<GraphCanvas {...p} />);
  await waitFor(() => expect(sigmas).toHaveLength(1));
  const sigma = sigmas[0]!;

  expect(sigma.graph).toBe(p.graph);
  expect(Object.keys(sigma.settings['edgeProgramClasses'] as object)).toEqual(['line', 'dashed']);
  expect(sigma.settings['enableEdgeEvents']).toBe(true);

  sigma.handlers.get('clickNode')?.({ node: 'task:a' });
  expect(p.onNode).toHaveBeenCalledWith('task:a');
  sigma.handlers.get('doubleClickNode')?.({ node: 'memory:b', preventSigmaDefault: vi.fn() });
  expect(p.onExpand).toHaveBeenCalledWith('memory:b');

  view.unmount();
  expect(sigma.removeAllListeners).toHaveBeenCalled();
  expect(sigma.cameraListeners).toHaveBeenCalled();
  expect(sigma.kill).toHaveBeenCalledTimes(1);
});

test.each<[string, string, { x: number; y: number }, boolean]>([
  ['a click', 'downStage', { x: 12, y: 11 }, true],
  ['a short drag that Sigma still calls a click', 'downStage', { x: 60, y: 10 }, false],
  ['a drag from a node', 'downNode', { x: 10, y: 60 }, false],
])('%s on the empty canvas: only a click is told', async (_what, down, up, told) => {
  const p = props();
  render(<GraphCanvas {...p} />);
  await waitFor(() => expect(sigmas).toHaveLength(1));
  const { handlers } = sigmas[0]!;
  handlers.get(down)?.({ event: { x: 10, y: 10 } });
  handlers.get('clickStage')?.({ event: up });
  expect(p.onStage).toHaveBeenCalledTimes(told ? 1 : 0);
});

test('a renderer that finishes loading after unmount is never created', async () => {
  const view = render(<GraphCanvas {...props()} />);
  view.unmount();
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(sigmas).toHaveLength(0);
});

test('keeps its frame for what is drawn in place, and fits it again to another neighbourhood', async () => {
  const p = props();
  const view = render(<GraphCanvas {...p} />);
  await waitFor(() => expect(sigmas).toHaveLength(1));
  view.rerender(<GraphCanvas {...p} drawn={{ inPlace: true }} />);
  expect(sigmas[0]!.frame).toEqual(AS_DRAWN);
  view.rerender(<GraphCanvas {...p} drawn={{ inPlace: false }} />);
  expect(sigmas[0]!.frame).toBeNull();
});

test('tells when the reader starts to move it and when it has come to rest', async () => {
  const p = props();
  const view = render(<GraphCanvas {...p} />);
  await waitFor(() => expect(sigmas).toHaveLength(1));
  await waitFor(() => expect(sigmas[0]!.cameraUpdated.length).toBeGreaterThan(1));
  vi.useFakeTimers();
  try {
    const zoom = () => sigmas[0]!.cameraUpdated.forEach((handler) => handler());
    zoom();
    vi.advanceTimersByTime(GESTURE_REST_MS - 1);
    zoom();
    vi.advanceTimersByTime(GESTURE_REST_MS - 1);
    expect(p.onMoving.mock.calls).toEqual([[true]]);
    vi.advanceTimersByTime(1);
    expect(p.onMoving.mock.calls).toEqual([[true], [false]]);

    // A button held still is a gesture for as long as it is held.
    fireEvent.pointerDown(view.getByTestId('graph-canvas'));
    vi.advanceTimersByTime(GESTURE_REST_MS * 10);
    expect(p.onMoving).toHaveBeenLastCalledWith(true);
    fireEvent.pointerUp(window);
    vi.advanceTimersByTime(GESTURE_REST_MS);
    expect(p.onMoving).toHaveBeenLastCalledWith(false);

    zoom();
    view.unmount();
    expect(p.onMoving).toHaveBeenLastCalledWith(false);
  } finally {
    vi.useRealTimers();
  }
});

test('another theme recolours the labels of the nodes and of the edges', async () => {
  const style = document.documentElement.style;
  const paint = (text: string, muted: string) => {
    style.setProperty('--color-text', text);
    style.setProperty('--color-muted', muted);
  };
  paint('#eeeeee', '#aaaaaa');
  try {
    const p = props();
    const view = render(<GraphCanvas {...p} />);
    await waitFor(() => expect(sigmas).toHaveLength(1));
    expect(sigmas[0]!.settings).toMatchObject({ labelColor: { color: '#eeeeee' }, edgeLabelColor: { color: '#aaaaaa' } });
    paint('#111111', '#444444');
    view.rerender(<GraphCanvas {...p} theme="light" />);
    expect(sigmas[0]!.settings).toMatchObject({ labelColor: { color: '#111111' }, edgeLabelColor: { color: '#444444' } });
  } finally {
    style.removeProperty('--color-text');
    style.removeProperty('--color-muted');
  }
});

describe('the size of its box', () => {
  /** Told of a size as a browser tells it: at a frame, and only of another than the last it told, which is none after `observe`. */
  const boxes: { element: Element; told: string; frame: () => void; disconnect: ReturnType<typeof vi.fn> }[] = [];
  const sizeOf = (element: HTMLElement) => `${element.offsetWidth}x${element.offsetHeight}`;

  beforeEach(() => {
    boxes.length = 0;
    vi.stubGlobal(
      'ResizeObserver',
      class {
        disconnect = vi.fn();
        constructor(private readonly tell: () => void) {}
        observe(element: HTMLElement) {
          const box = {
            element,
            told: '0x0',
            disconnect: this.disconnect,
            frame: () => {
              if (box.told === sizeOf(element)) return;
              box.told = sizeOf(element);
              this.tell();
            },
          };
          boxes.splice(0, boxes.length, box);
        }
        unobserve() {
          boxes.length = 0;
        }
      },
    );
  });
  afterEach(() => vi.unstubAllGlobals());

  /** The canvas in a box that the test sizes, with a Sigma that takes its size at a redraw. */
  async function boxed() {
    const view = render(<GraphCanvas {...props()} />);
    await waitFor(() => expect(boxes).toHaveLength(1));
    const sigma = sigmas[0]!;
    const element = view.getByTestId('graph-canvas');
    const box = { ...sigma.size };
    Object.defineProperties(element, { offsetWidth: { get: () => box.width }, offsetHeight: { get: () => box.height } });
    const redraw = () => {
      if (sigma.size.width === box.width && sigma.size.height === box.height) return;
      sigma.size = { ...box };
      sigma.handlers.get('resize')?.(undefined);
    };
    sigma.refresh.mockImplementation(redraw);
    const frame = () => boxes[0]!.frame();
    return { view, sigma, element, box, frame, redraw };
  }

  test('is followed at once, one redraw for each change, until the drawing goes', async () => {
    const { view, sigma, element, box, frame } = await boxed();
    expect(boxes[0]!.element).toBe(element);

    // An observer tells the size it starts with: that is drawn already.
    frame();
    expect(sigma.refresh).not.toHaveBeenCalled();
    box.width = 460;
    frame();
    frame();
    expect(sigma.refresh).toHaveBeenCalledTimes(1);
    // A box that is not on screen has nothing to draw in.
    box.width = 0;
    frame();
    expect(sigma.refresh).toHaveBeenCalledTimes(1);

    const { disconnect } = boxes[0]!;
    view.unmount();
    expect(disconnect).toHaveBeenCalledTimes(1);
  });

  test('is followed back when a redraw took a size that was gone again before the next frame', async () => {
    const { sigma, box, frame, redraw } = await boxed();
    const wide = box.width;
    frame();
    // The pane opens and the click that opened it redraws; then the pane closes.
    box.width = 460;
    redraw();
    expect(sigma.size.width).toBe(460);
    box.width = wide;
    frame();
    expect(sigma.size.width).toBe(wide);
  });
});

describe('the wheel over the canvas', () => {
  /** Turn the wheel over what Sigma draws on: whether the web view still acts on it, and whether Sigma hears it. */
  async function turn(init: WheelEventInit): Promise<{ page: boolean; sigma: boolean }> {
    const view = render(<GraphCanvas {...props()} />);
    const canvas = view.getByTestId('graph-canvas').appendChild(document.createElement('canvas'));
    const heard = vi.fn();
    canvas.addEventListener('wheel', heard);
    // Before Sigma is loaded, so the page does not zoom in that time either.
    const page = fireEvent.wheel(canvas, { deltaY: 100, ...init });
    await waitFor(() => expect(sigmas).toHaveLength(1));
    return { page, sigma: heard.mock.calls.length > 0 };
  }

  afterEach(() => vi.unstubAllGlobals());

  test('scrolls the page without a modifier', async () => {
    expect(await turn({})).toEqual({ page: true, sigma: false });
  });

  test('zooms the drawing with Ctrl, and not the page', async () => {
    expect(await turn({ ctrlKey: true })).toEqual({ page: false, sigma: true });
  });

  test.each([
    ['MacIntel', { page: false, sigma: true }],
    ['Win32', { page: true, sigma: false }],
  ])('with the Meta key zooms on a Mac only: %s', async (platform, expected) => {
    vi.stubGlobal('navigator', { platform, userAgent: '' });
    expect(await turn({ metaKey: true })).toEqual(expected);
  });
});
