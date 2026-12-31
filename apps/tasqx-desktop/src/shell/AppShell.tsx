import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { PointerEvent as ReactPointerEvent, KeyboardEvent as ReactKeyboardEvent, ReactNode } from 'react';

import lockupOnDark from '../../../../docs/brand/tasqx-lockup-on-dark.svg?raw';
import lockupOnLight from '../../../../docs/brand/tasqx-lockup-on-light.svg?raw';
import symbolOnDark from '../../../../docs/brand/tasqx-symbol.svg?raw';
import symbolOnLight from '../../../../docs/brand/tasqx-symbol-light.svg?raw';
import { Icon } from '../ui/icons';
import type { IconName } from '../ui/icons';
import { cx, IconButton, Kbd } from '../ui/primitives';
import { CommandPalette, SCREEN_TITLES } from './CommandPalette';
import type { Command } from './CommandPalette';
import { KeysDialog, KeyStrip } from './KeyStrip';
import type { KeyHint, StripMode } from './KeyStrip';
import { clampInspector, inspectorMax, setLayout, useLayout, useViewport } from './layout';
import { PaneContext, restoreFocus, runEscapeFallback, selectedRow } from './pane';
import type { PaneControl } from './pane';
import { formatRoute, navigate } from './router';
import type { Screen } from './router';
import { useShortcuts } from './shortcuts';
import type { Binding } from './shortcuts';

/** The brand files are the repository's own (docs/brand), so the app and the README never drift. */
const svg = (source: string) => `data:image/svg+xml,${encodeURIComponent(source)}`;
const BRAND = {
  lockupOnDark: svg(lockupOnDark),
  lockupOnLight: svg(lockupOnLight),
  symbolOnDark: svg(symbolOnDark),
  symbolOnLight: svg(symbolOnLight),
};

type NavItem = { screen: Screen; icon: IconName; chord: string };

/** The screens in the design's three groups; Settings sits at the foot, and Triage is a view under Tasks. */
const GROUPS: { label: string; items: NavItem[] }[] = [
  {
    label: 'Work',
    items: [
      { screen: 'dashboard', icon: 'dashboard', chord: 'g d' },
      { screen: 'tasks', icon: 'tasks', chord: 'g t' },
      { screen: 'projects', icon: 'projects', chord: 'g p' },
    ],
  },
  {
    label: 'Knowledge',
    items: [
      { screen: 'memory', icon: 'memory', chord: 'g m' },
      { screen: 'notes', icon: 'notes', chord: 'g n' },
      { screen: 'graph', icon: 'graph', chord: 'g g' },
    ],
  },
  {
    label: 'Insight',
    items: [
      { screen: 'charts', icon: 'charts', chord: 'g c' },
      { screen: 'reports', icon: 'reports', chord: 'g r' },
    ],
  },
];
const SETTINGS: NavItem = { screen: 'settings', icon: 'settings', chord: 'g ,' };
const CHORDS: NavItem[] = [...GROUPS.flatMap((group) => group.items), SETTINGS, { screen: 'triage', icon: 'tasks', chord: 'g i' }];

/** A sidebar count with what it counts, so a link says "Dashboard, 1 overdue". */
export type NavCount = { count: number; noun: string; warn?: boolean };

/** A saved filter under Tasks; `count` only where a read supplies one. */
export type SavedView = { id: string; label: string; href: string; count?: number; current: boolean };

const RESIZE_STEP = 16;

export type AppShellProps = {
  screen: Screen;
  commands: Command[];
  children: ReactNode;
  /** What the last change did, in a row over the key strip. */
  stepBar?: ReactNode;
  /** Above the screen, inside the content: the offline and update notices. */
  banner?: ReactNode;
  inspector?: ReactNode;
  onRefresh?: () => void;
  counts?: Partial<Record<Screen, NavCount>>;
  savedViews?: SavedView[];
  /** The running card at the sidebar's foot. */
  running?: ReactNode;
  /** The connection line under it. */
  connection?: ReactNode;
  /** One line of facts after the title; it drops whole facts as it narrows. */
  summary?: ReactNode;
  /** The focused screen's keys, for the strip and the ? sheet. */
  keys?: KeyHint[];
  /** The strip's right-hand side: connection and version. */
  stripStatus?: ReactNode;
  /** True while writes are paused (offline, reconnecting): write keys leave the strip. */
  readOnly?: boolean;
  /** False when the screen has nothing for the pane (no selection, an empty list): it closes itself. */
  paneSubject?: boolean;
  /**
   * The selection on a screen whose pane is its only reader: when it changes
   * to something, the pane opens. Tasks and the dashboard leave it null, so
   * there Enter or `i` opens the pane and a click opens the row in place.
   */
  paneKey?: string | null;
};

export function AppShell({
  screen,
  commands,
  children,
  stepBar,
  banner,
  inspector,
  onRefresh,
  counts = {},
  savedViews = [],
  running,
  connection,
  summary,
  keys = [],
  stripStatus,
  readOnly = false,
  paneSubject = true,
  paneKey = null,
}: AppShellProps) {
  const layout = useLayout();
  const viewport = useViewport();
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [keysOpen, setKeysOpen] = useState(false);
  const dragging = useRef(false);
  const opener = useRef<Element | null>(null);
  const mainRef = useRef<HTMLElement>(null);

  const takesEsc = keys.some((hint) => hint.esc);
  const paneShown = inspector !== undefined && layout.inspectorOpen && paneSubject;
  const rail = viewport === 'floor' || (viewport === 'narrow' && paneShown) || (viewport === 'wide' && layout.sidebarCollapsed);
  const width = viewport === 'wide' ? clampInspector(layout.inspectorWidth) : undefined;

  const openPane = useCallback((from?: HTMLElement | null) => {
    opener.current = from ?? document.activeElement;
    setLayout({ inspectorOpen: true });
  }, []);

  const closePane = useCallback(() => {
    setLayout({ inspectorOpen: false });
    restoreFocus(opener.current, () => selectedRow() ?? mainRef.current);
    opener.current = null;
  }, []);

  useEffect(() => {
    if (paneKey !== null) setLayout({ inspectorOpen: true });
  }, [paneKey]);

  const pane = useMemo<PaneControl>(() => ({ shown: paneShown, open: openPane, close: closePane }), [paneShown, openPane, closePane]);

  const togglePane = useCallback(
    (from?: HTMLElement | null) => (paneShown ? closePane() : openPane(from)),
    [paneShown, openPane, closePane],
  );

  const bindings = useMemo<Binding[]>(() => {
    const go = (target: Screen) => () => navigate({ screen: target, query: {} });
    return [
      { keys: 'mod+k', global: true, run: () => setPaletteOpen(true) },
      {
        keys: 'Escape',
        global: true,
        // Innermost first, one thing per press: the palette and the keys sheet stop their own Esc, then a text field
        // is left, then a screen that names Esc among its keys, then the pane closes, then the screen's own (a filter cleared).
        run: () => {
          if (paletteOpen) return setPaletteOpen(false);
          if (keysOpen) return setKeysOpen(false);
          const active = document.activeElement;
          if (active instanceof HTMLElement && active.matches('input, textarea, select, [contenteditable="true"]')) {
            active.blur();
            restoreFocus(selectedRow(), () => mainRef.current);
            return;
          }
          return paneShown && !takesEsc ? closePane() : void runEscapeFallback();
        },
      },
      { keys: '?', run: () => setKeysOpen(true) },
      ...(inspector === undefined ? [] : [{ keys: 'i', run: () => togglePane() }]),
      ...CHORDS.map((item) => ({ keys: item.chord, run: go(item.screen) })),
      { keys: 'r', run: () => onRefresh?.() },
    ];
  }, [closePane, inspector, keysOpen, onRefresh, paletteOpen, paneShown, takesEsc, togglePane]);
  useShortcuts(bindings);

  // The pane toggle is the shell's, because only the shell knows the pane.
  const paletteCommands = commands.map((command) =>
    command.id === 'toggle-inspector' ? { ...command, run: () => togglePane() } : command,
  );

  function resize(next: number): void {
    setLayout({ inspectorWidth: clampInspector(next) });
  }

  function onSeparatorKeyDown(event: ReactKeyboardEvent<HTMLDivElement>): void {
    const moves: Record<string, number> = {
      ArrowLeft: (width ?? 0) + RESIZE_STEP,
      ArrowRight: (width ?? 0) - RESIZE_STEP,
      Home: 0,
      End: Number.MAX_SAFE_INTEGER,
    };
    const next = moves[event.key];
    if (next === undefined) return;
    event.preventDefault();
    resize(next);
  }

  function onSeparatorPointerDown(event: ReactPointerEvent<HTMLDivElement>): void {
    event.preventDefault();
    dragging.current = true;
    event.currentTarget.setPointerCapture?.(event.pointerId);
  }

  function onSeparatorPointerMove(event: ReactPointerEvent<HTMLDivElement>): void {
    if (dragging.current) resize(window.innerWidth - event.clientX);
  }

  function onSeparatorPointerUp(event: ReactPointerEvent<HTMLDivElement>): void {
    dragging.current = false;
    event.currentTarget.releasePointerCapture?.(event.pointerId);
  }

  const navLink = (item: NavItem, extra?: ReactNode) => {
    const title = SCREEN_TITLES[item.screen];
    const count = counts[item.screen];
    const spoken = count === undefined ? title : `${title}, ${count.count} ${count.noun}`;
    return (
      <a
        className="nav-item"
        href={formatRoute({ screen: item.screen, query: {} })}
        aria-current={item.screen === screen ? 'page' : undefined}
        aria-label={spoken}
        title={rail ? spoken : undefined}
      >
        <Icon name={item.icon} />
        <span className="nav-label">{title}</span>
        {count !== undefined && <span className={cx('nav-count', count.warn && 'nav-count-warn')}>{count.count}</span>}
        <span className="nav-chord" aria-hidden="true">
          {item.chord}
        </span>
        {extra}
      </a>
    );
  };

  const mode: StripMode | null = paletteOpen
    ? { label: 'SEARCH' }
    : keysOpen
      ? { label: 'KEYS' }
      : readOnly
        ? { label: 'READ-ONLY', warn: true }
        : null;
  const stripKeys: KeyHint[] = paletteOpen || keysOpen
    ? [
        { keys: '↑↓', label: 'move' },
        { keys: '↵', label: 'open' },
        { keys: 'Esc', label: 'close' },
      ]
    : [
        ...keys.filter((hint) => hint.sheet !== true && !(readOnly && hint.write)),
        ...(inspector === undefined || (paneShown && takesEsc)
          ? []
          : // The pane hint leads the strip at the window floor, so it is never the one cut.
            [paneShown ? { keys: 'Esc', label: 'close pane', esc: true } : { keys: 'i', label: 'pane', esc: true }]),
      ];

  return (
    <PaneContext.Provider value={pane}>
      <div
        className="app-shell"
        data-viewport={viewport}
        data-rail={rail ? 'true' : undefined}
        data-pane={paneShown ? 'open' : 'closed'}
      >
        <a
          className="skip-link"
          href="#main-content"
          onClick={(event) => {
            event.preventDefault();
            mainRef.current?.focus();
          }}
        >
          Skip to content
        </a>

        <div className="sidebar">
          <div className="sidebar-brand">
            <img className="brand-lockup brand-on-dark" src={BRAND.lockupOnDark} alt="tasqx" />
            <img className="brand-lockup brand-on-light" src={BRAND.lockupOnLight} alt="tasqx" />
            <img className="brand-symbol brand-on-dark" src={BRAND.symbolOnDark} alt="tasqx" />
            <img className="brand-symbol brand-on-light" src={BRAND.symbolOnLight} alt="tasqx" />
            {viewport === 'wide' && (
              <IconButton
                className="sidebar-toggle"
                icon="sidebar"
                label={layout.sidebarCollapsed ? 'Expand sidebar' : 'Collapse sidebar'}
                aria-pressed={layout.sidebarCollapsed}
                onClick={() => setLayout({ sidebarCollapsed: !layout.sidebarCollapsed })}
              />
            )}
          </div>
          <nav className="sidebar-nav" aria-label="Screens">
            {GROUPS.map((group) => (
              <div className="nav-group" key={group.label}>
                <span className="nav-group-label">{group.label}</span>
                {group.items.map((item) => (
                  <div className="nav-entry" key={item.screen}>
                    {navLink(item)}
                    {item.screen === 'tasks' && savedViews.length > 0 && (
                      <div className="nav-views">
                        {savedViews.map((view) => (
                          <a
                            key={view.id}
                            className="nav-item nav-view"
                            href={view.href}
                            aria-current={view.current ? 'true' : undefined}
                            aria-label={`Saved view ${view.label}${view.count === undefined ? '' : `, ${view.count} tasks`}`}
                          >
                            <span className="nav-label">{view.label}</span>
                            {view.count !== undefined && <span className="nav-count">{view.count}</span>}
                          </a>
                        ))}
                      </div>
                    )}
                  </div>
                ))}
              </div>
            ))}
            <div className="sidebar-foot">
              {running}
              {navLink(SETTINGS)}
            </div>
          </nav>
          {connection && <div className="sidebar-connection">{connection}</div>}
        </div>

        <div className="app-main">
          <header className="topbar">
            <h1 className="topbar-title">{SCREEN_TITLES[screen]}</h1>
            {summary && <div className="topbar-summary">{summary}</div>}
            <span className="topbar-grow" />
            <button
              type="button"
              className="search-button"
              aria-label="Search"
              aria-keyshortcuts="Control+K Meta+K"
              onClick={() => setPaletteOpen(true)}
            >
              <Icon name="search" />
              <span className="search-button-text">Search…</span>
              <Kbd keys="mod+k" />
            </button>
            {onRefresh && (
              <IconButton icon="refresh" label="Refresh" aria-keyshortcuts="r" title="Refresh (r)" onClick={onRefresh} />
            )}
            {inspector !== undefined && (
              <IconButton
                icon="inspector"
                label={paneShown ? 'Hide inspector' : 'Show inspector'}
                title={paneShown ? 'Close the detail pane (Esc)' : 'Open the detail pane (i)'}
                aria-keyshortcuts="i"
                aria-pressed={paneShown}
                onClick={(event) => togglePane(event.currentTarget)}
              />
            )}
          </header>
          <main className="app-center" id="main-content" ref={mainRef} tabIndex={-1}>
            {banner}
            {children}
          </main>
        </div>

        {paneShown && viewport === 'wide' && (
          <div
            className="resizer"
            role="separator"
            aria-orientation="vertical"
            aria-label="Resize inspector"
            aria-valuemin={280}
            aria-valuemax={inspectorMax()}
            aria-valuenow={width}
            tabIndex={0}
            onKeyDown={onSeparatorKeyDown}
            onPointerDown={onSeparatorPointerDown}
            onPointerMove={onSeparatorPointerMove}
            onPointerUp={onSeparatorPointerUp}
          />
        )}
        {paneShown && (
          <aside
            className="inspector"
            aria-label="Inspector"
            data-row-actions
            data-overlay={viewport === 'floor' ? 'true' : undefined}
            style={width === undefined ? undefined : { width }}
          >
            <IconButton className="pane-close" icon="close" label="Close pane" title="Close pane (Esc)" onClick={closePane} />
            {inspector}
          </aside>
        )}

        {stepBar}
        <KeyStrip mode={mode} keys={stripKeys} status={stripStatus} />

        {paletteOpen && <CommandPalette commands={paletteCommands} onClose={() => setPaletteOpen(false)} />}
        {keysOpen && <KeysDialog screen={SCREEN_TITLES[screen]} keys={keys} readOnly={readOnly} onClose={() => setKeysOpen(false)} />}
      </div>
    </PaneContext.Provider>
  );
}
