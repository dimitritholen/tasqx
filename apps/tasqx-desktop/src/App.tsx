import { useEffect, useMemo } from 'react';
import type { ComponentType, ReactNode } from 'react';

import { ConnectionContext, createAppConnection, useConnection, useRefresh } from './api';
import type { ConnectionController } from './api';
import { AppShell } from './shell/AppShell';
import { shellCommands } from './shell/CommandPalette';
import { currentLayout, setLayout } from './shell/layout';
import { OfflineBanner, offlineKind } from './shell/OfflineBanner';
import { currentRoute, formatRoute, navigate, useRoute } from './shell/router';
import type { Screen } from './shell/router';
import { ConnectionLine, DashboardSummary, navCounts, RunningCard, savedViews, screenKeys, StripStatus, TasksSummary } from './shell/ShellParts';
import { currentTheme, nextTheme, setTheme, useTheme } from './shell/theme';
import { UpdateNotice } from './shell/UpdateNotice';
import { useUpdateCheckOnStart } from './shell/updates';
import { attachEvents } from './state/events';
import { DashboardStore, selectCards, StoreContext, useStore } from './state/store';
import type { DashboardState } from './state/store';
import { version } from '../package.json';
import {
  ChartsScreen,
  DashboardScreen,
  GraphInspector,
  GraphScreen,
  MemoryInspector,
  MemoryScreen,
  NoteInspector,
  NotesScreen,
  ProjectsScreen,
  ReportsScreen,
  SettingsScreen,
  TaskInspector,
  TasksScreen,
} from './screens';
import { ConnectionPanel } from './screens/ConnectionPanel';
import { CARDS, openFilter } from './screens/DashboardScreen';
import { screenRouteState } from './screens/route';
import { ScreenBoundary } from './ui/primitives';

/** Only Settings reads `connection`; the rest ignore the prop. */
const SCREEN_VIEWS: Record<Screen, ComponentType<{ connection?: ReactNode }>> = {
  dashboard: DashboardScreen,
  tasks: TasksScreen,
  projects: ProjectsScreen,
  memory: MemoryScreen,
  notes: NotesScreen,
  graph: GraphScreen,
  charts: ChartsScreen,
  reports: ReportsScreen,
  settings: SettingsScreen,
};

/**
 * @param controller - a test's connection; the app builds the real one.
 * @param store - a test's pre-filled store; the app builds an empty one.
 */
export function App({
  controller,
  store,
  started = false,
}: {
  controller?: ConnectionController;
  store?: DashboardStore;
  /** `bootApp` already attached the events and opened the connection. */
  started?: boolean;
}) {
  const dashboard = useMemo(() => store ?? new DashboardStore(), [store]);
  const connection = useMemo(
    () => controller ?? createAppConnection(dashboard),
    [controller, dashboard],
  );
  return (
    <StoreContext.Provider value={dashboard}>
      <ConnectionContext.Provider value={connection}>
        <ConnectedApp started={started} />
      </ConnectionContext.Provider>
    </StoreContext.Provider>
  );
}

/**
 * The window's store and connection, connected before React renders anything:
 * the first render of the shell takes tens of milliseconds, and the daemon's
 * baseline can be on its way during it rather than after it (D307).
 */
export function bootApp(): { controller: ConnectionController; store: DashboardStore } {
  const store = new DashboardStore();
  const seed = screenRouteState(currentRoute());
  if (seed !== null) store.setRoute(seed);
  const controller = createAppConnection(store);
  // The window lives as long as these; nothing ever detaches them.
  attachEvents(controller, store);
  void controller.start();
  return { controller, store };
}

/**
 * Resolves once the baseline's reads are on the wire, the connection has
 * failed, or `capMs` has passed, whichever comes first. The window's first
 * layout is one long task; started before the handshake has answered, it holds
 * every reply of the handshake behind it, one hop at a time (D307).
 */
export function whenReadsAreOut(
  controller: ConnectionController,
  store: DashboardStore,
  capMs: number,
): Promise<void> {
  return new Promise((resolve) => {
    const done = () => {
      clearTimeout(timer);
      offStore();
      offConnection();
      resolve();
    };
    const check = () => {
      if (store.getState().tasks.loading || controller.getState().status === 'disconnected') done();
    };
    const timer = setTimeout(done, capMs);
    const offStore = store.subscribe(check);
    const offConnection = controller.subscribe(check);
  });
}

function ConnectedApp({ started }: { started: boolean }) {
  useTheme();
  useUpdateCheckOnStart();
  const route = useRoute();
  const { state, controller } = useConnection();
  const { state: dashboard, store } = useStore();
  const View = SCREEN_VIEWS[route.screen];

  // A test's connection: the daemon's pushes reach the store only while this
  // is mounted, and the harness drives `controller.start()` itself. The app's
  // own connection was opened by `bootApp` before the first render.
  useEffect(() => (started ? undefined : attachEvents(controller, store)), [started, controller, store]);

  const refresh = useRefresh();

  const commands = useMemo(
    () => [
      ...shellCommands({
        navigate,
        toggleTheme: () => setTheme(nextTheme(currentTheme())),
        toggleSidebar: () => setLayout({ sidebarCollapsed: !currentLayout().sidebarCollapsed }),
        toggleInspector: () => setLayout({ inspectorOpen: !currentLayout().inspectorOpen }),
        reconnect: () => void controller.stop().then(() => controller.start()),
      }),
      { id: 'refresh', title: 'Refresh', hint: 'r', run: refresh },
      // The dashboard's cards, reachable without the dashboard.
      ...CARDS.map((card) => ({
        id: `filter-${card.id}`,
        title: `Tasks: ${card.label}`,
        run: () => openFilter(card.filter),
      })),
    ],
    [controller, refresh],
  );

  const cards = selectCards(dashboard);
  // The baseline has landed at least once in this window: there is a copy to show.
  const hasCopy = dashboard.summary.data.report !== null;
  const offline = offlineKind(state, hasCopy);
  // Read-only while offline, copy or not; not in the first connect of a launch.
  const readOnly = state.status !== 'live' && (hasCopy || offline !== null);
  const cold = offline === 'cold' && route.screen !== 'settings';

  return (
    <div className="app-root" data-testid="app">
      <AppShell
        screen={route.screen}
        commands={commands}
        onRefresh={refresh}
        counts={navCounts(cards, dashboard.projects.data.length)}
        savedViews={savedViews(cards, route.screen, route.query['filter'], hasCopy)}
        running={
          <RunningCard
            rows={dashboard.tasks.data}
            active={cards.active}
            writable={state.status === 'live'}
            offlineSince={state.status === 'live' ? null : state.offlineSince}
            onStop={(shortId) => void store.taskAction(shortId, 'task.stop').catch(() => undefined)}
          />
        }
        connection={<ConnectionLine state={state} />}
        summary={
          route.screen === 'tasks' && !cold ? (
            <TasksSummary
              filter={dashboard.route.filter}
              total={dashboard.taskPage.total}
              loading={dashboard.tasks.loading}
              cards={cards}
            />
          ) : route.screen === 'dashboard' && hasCopy ? (
            <DashboardSummary cards={cards} />
          ) : undefined
        }
        keys={screenKeys(route.screen)}
        stripStatus={<StripStatus state={state} version={version} />}
        readOnly={readOnly}
        paneSubject={paneSubject(route.screen, dashboard)}
        paneKey={paneKey(route.screen, dashboard)}
        banner={
          <>
            {offline !== null && (
              <OfflineBanner
                kind={offline}
                offlineSince={state.offlineSince}
                nextRetryAt={state.nextRetryAt}
                attempt={state.attempt}
                noDaemonAt={state.noDaemonAt}
                diagnostic={state.diagnostic}
                stopped={state.stopped}
                connectionHref={formatRoute({ screen: 'settings', query: {} })}
                onStop={() => void controller.stop()}
                onRetryNow={() => void controller.retryNow()}
              />
            )}
            <UpdateNotice />
          </>
        }
        inspector={
          route.screen === 'memory' ? (
            <MemoryInspector onChanged={() => void store.reloadMemoryResults()} />
          ) : route.screen === 'notes' ? (
            // Keyed on the note, so a pending remove or an error stays with the note it was for.
            <NoteInspector key={dashboard.selectedNote?.id ?? 'none'} />
          ) : route.screen === 'graph' ? (
            <GraphInspector />
          ) : (
            <TaskInspector />
          )
        }
      >
        {/* Keyed on the screen, so leaving a broken one leaves its error behind. With nothing
            loaded and no daemon, the screen would only show zeros: the cold notice stands alone. */}
        {!cold && (
          <ScreenBoundary key={route.screen}>
            <View connection={<ConnectionPanel />} />
          </ScreenBoundary>
        )}
      </AppShell>
    </div>
  );
}

/**
 * Whether the pane has anything to show (D307): it closes itself when nothing
 * is selected. Tasks and the dashboard open the selection in place instead.
 */
function paneSubject(screen: Screen, state: DashboardState): boolean {
  const key = paneKey(screen, state);
  if (screen === 'tasks' || screen === 'dashboard') return state.route.sel !== null;
  return key !== null;
}

/**
 * On the screens a later wave restyles, the pane is the only place a
 * selection is read, so choosing something opens it; on Tasks and the
 * dashboard Enter or `i` does.
 */
function paneKey(screen: Screen, state: DashboardState): string | null {
  switch (screen) {
    case 'memory':
      return state.memorySelection?.id ?? null;
    case 'notes':
      return state.selectedNote?.id ?? null;
    case 'graph':
      return state.graphSelection?.id ?? null;
    case 'charts':
      // A chart selects through the store, so its selection is the route's.
      return state.route.sel === null ? null : String(state.route.sel);
    default:
      return null;
  }
}
