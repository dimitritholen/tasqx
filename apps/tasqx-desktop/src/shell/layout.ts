import { useSyncExternalStore } from 'react';

/**
 * v2 (D307): the detail pane opens closed, as the design says, so the key
 * moved on; a v1 layout gives up its sidebar and width once and its open flag
 * on purpose.
 */
export const LAYOUT_KEY = 'tasqx.desktop.layout.v2';
export const LEGACY_LAYOUT_KEY = 'tasqx.desktop.layout.v1';

export type Layout = {
  version: 2;
  sidebarCollapsed: boolean;
  inspectorOpen: boolean;
  inspectorWidth: number;
};

export const DEFAULT_LAYOUT: Layout = {
  version: 2,
  sidebarCollapsed: false,
  inspectorOpen: false,
  inspectorWidth: 384,
};

const SIDEBAR_WIDTH = 220;
const CENTER_MIN = 480;
const INSPECTOR_MIN = 280;

/** Widest the inspector may be before the centre drops under its 480px minimum. */
export function inspectorMax(viewportWidth: number = window.innerWidth): number {
  return viewportWidth - SIDEBAR_WIDTH - CENTER_MIN;
}

export function clampInspector(width: number, viewportWidth: number = window.innerWidth): number {
  return Math.max(INSPECTOR_MIN, Math.min(Math.round(width), inspectorMax(viewportWidth)));
}

function parse(raw: string | null, version: 1 | 2): Omit<Layout, 'version'> | null {
  if (!raw) return null;
  const stored: unknown = JSON.parse(raw);
  if (typeof stored !== 'object' || stored === null) return null;
  const record = stored as { version?: unknown; sidebarCollapsed?: unknown; inspectorOpen?: unknown; inspectorWidth?: unknown };
  const { sidebarCollapsed, inspectorOpen, inspectorWidth } = record;
  if (record.version !== version) return null;
  if (typeof sidebarCollapsed !== 'boolean' || typeof inspectorOpen !== 'boolean') return null;
  if (typeof inspectorWidth !== 'number' || !Number.isFinite(inspectorWidth)) return null;
  // The upper bound depends on the live window, so only the floor is applied here.
  return { sidebarCollapsed, inspectorOpen, inspectorWidth: Math.max(INSPECTOR_MIN, Math.round(inspectorWidth)) };
}

/** Stored state, or the defaults for anything missing, corrupt or out of date. */
export function readLayout(): Layout {
  try {
    const current = parse(localStorage.getItem(LAYOUT_KEY), 2);
    if (current !== null) return { version: 2, ...current };
    const legacy = parse(localStorage.getItem(LEGACY_LAYOUT_KEY), 1);
    if (legacy !== null) return { ...DEFAULT_LAYOUT, sidebarCollapsed: legacy.sidebarCollapsed, inspectorWidth: legacy.inspectorWidth };
    return DEFAULT_LAYOUT;
  } catch {
    return DEFAULT_LAYOUT;
  }
}

let layout = readLayout();
const listeners = new Set<() => void>();

export function currentLayout(): Layout {
  return layout;
}

export function setLayout(patch: Partial<Omit<Layout, 'version'>>): void {
  layout = { ...layout, ...patch };
  try {
    localStorage.setItem(LAYOUT_KEY, JSON.stringify(layout));
  } catch {
    // A refused write (private mode, quota) must not break the shell.
  }
  for (const listener of listeners) listener();
}

/** Re-read the store: after an external write, and between tests. */
export function reloadLayout(): void {
  layout = readLayout();
  for (const listener of listeners) listener();
}

function subscribe(onChange: () => void): () => void {
  listeners.add(onChange);
  return () => {
    listeners.delete(onChange);
  };
}

export function useLayout(): Layout {
  return useSyncExternalStore(
    subscribe,
    () => layout,
    () => DEFAULT_LAYOUT,
  );
}

/**
 * The design's three widths (D307): `wide` from 1180px, `narrow` from 760px,
 * where the pane is 340px and the sidebar folds to a rail while it is open,
 * and `floor` below, where the sidebar is always a rail and the pane overlays
 * the list. The window's own floor is 640x480.
 */
export type Viewport = 'wide' | 'narrow' | 'floor';

const WIDE_FROM = 1180;
const NARROW_FROM = 760;
const QUERIES = [`(min-width: ${WIDE_FROM}px)`, `(min-width: ${NARROW_FROM}px)`];

export function viewportOf(width: number): Viewport {
  if (width >= WIDE_FROM) return 'wide';
  if (width >= NARROW_FROM) return 'narrow';
  return 'floor';
}

// jsdom has no matchMedia; tests then see the widest layout, where every region
// is present.
function viewportSnapshot(): Viewport {
  if (typeof window.matchMedia !== 'function') return 'wide';
  const [wide, narrow] = QUERIES.map((query) => window.matchMedia(query).matches);
  return wide ? 'wide' : narrow ? 'narrow' : 'floor';
}

function subscribeViewport(onChange: () => void): () => void {
  if (typeof window.matchMedia !== 'function') return () => {};
  const lists = QUERIES.map((query) => window.matchMedia(query));
  for (const list of lists) list.addEventListener('change', onChange);
  return () => {
    for (const list of lists) list.removeEventListener('change', onChange);
  };
}

export function useViewport(): Viewport {
  return useSyncExternalStore(subscribeViewport, viewportSnapshot, () => 'wide');
}
