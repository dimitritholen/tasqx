import { useEffect, useMemo } from 'react';
import type { ComponentType, ReactNode } from 'react';

import { useChartKeys } from './charts/chartKeys';
import { ConnectionContext, createAppConnection, useConnection, useRefresh } from './api';
import type { ConnectionController } from './api';
import { AppShell } from './shell/AppShell';
import { shellCommands } from './shell/CommandPalette';
import { currentLayout, setLayout } from './shell/layout';
import { ConnectionNews } from './shell/ConnectionNews';
import { OfflineBanner, offlineKind } from './shell/OfflineBanner';
import { useFocusAfterSwitch } from './shell/pane';
import { formatRoute, navigate, useRoute } from './shell/router';
import type { Route, Screen } from './shell/router';
import type { KeyHint } from './shell/KeyStrip';
import { ConnectionLine, DashboardSummary, navCounts, RunningCard, savedViews, screenKeys, StripStatus } from './shell/ShellParts';
import { currentTheme, nextTheme, setTheme, useTheme } from './shell/theme';
import { useUpdateCheckOnStart } from './shell/updates';
import { attachEvents } from './state/events';
import { liveProjects } from './state/projects';
import { DashboardStore, StoreContext, useStore } from './state/store';
import type { Cards, DashboardState } from './state/store';
import { useShell } from './state/useShell';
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
  TriageScreen,
} from './screens';
import { CloseGuard } from './screens/CloseGuard';
import { ConnectionPanel } from './screens/ConnectionPanel';
import { ChartsSummary } from './screens/ChartsScreen';
import { Notices } from './screens/Notices';
import { useSeveral } from './screens/selecting';
import { StepBar } from './screens/StepBar';
import { ListSummary } from './screens/ListSummary';
import { SyncPanel } from './screens/SyncPanel';
import { CARDS, openFilter } from './screens/cards';
import { routeStateOf } from './screens/route';
import { useCopiedAt } from './screens/screenCopy';
import { filterOf } from './screens/views';
import { ScreenBoundary } from './ui/primitives';

/** Only Settings reads `connection` and `sync`; the rest ignore them. */
const SCREEN_VIEWS: Record<Screen, ComponentType<{ connection?: ReactNode; sync?: ReactNode }>> = {
  dashboard: DashboardScreen,
  tasks: TasksScreen,
  triage: TriageScreen,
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
}: {
  controller?: ConnectionController;
  store?: DashboardStore;
}) {
  const dashboard = useMemo(() => store ?? new DashboardStore(), [store]);
  const connection = useMemo(
    () => controller ?? createAppConnection(dashboard),
    [controller, dashboard],
  );
  return (
    <StoreContext.Provider value={dashboard}>
      <ConnectionContext.Provider value={connection}>
        <ConnectedApp />
        <CloseGuard />
      </ConnectionContext.Provider>
    </StoreContext.Provider>
  );
}

function ConnectedApp() {
  useTheme();
  useUpdateCheckOnStart();
  const route = useRoute();
  const { state, controller } = useConnection();
  const { state: dashboard, store } = useStore();
  const View = SCREEN_VIEWS[route.screen];
  useFocusAfterSwitch(dashboard.switches);

  // The daemon's pushes reach the store only while this is mounted; the
  // controller buffers them until the baseline is in, so none are lost.
  useEffect(() => attachEvents(controller, store), [controller, store]);

  // The Tauri window and a real dev/preview server (daemonBridge.ts) both
  // have somewhere to connect; only Vitest's `test` mode does not, and there
  // the harness drives `controller.start()` itself.
  useEffect(() => {
    if (import.meta.env.MODE !== 'test') void controller.start();
  }, [controller]);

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
      // The filter is read at the press: that of what was done names a day.
      ...CARDS.map((card) => ({ id: `filter-${card.id}`, title: `Tasks: ${card.label}`, run: () => openFilter(card.filter) })),
    ],
    [controller, refresh],
  );

  const { cards, running, now, stands } = useShell();
  const keys = useScreenKeys(route.screen);
  // The baseline has landed at least once in this window: there is a copy to show.
  const hasCopy = dashboard.summary.data.report !== null;
  // Whether the screen in view has one is its own matter (#127); Settings shows nothing it read.
  const copiedAt = useCopiedAt(route);
  const offline = offlineKind(state, route.screen === 'settings' ? hasCopy : copiedAt !== null);
  // Read-only while offline, copy or not; not in the first connect of a launch.
  const readOnly = state.status !== 'live' && (hasCopy || offline !== null);
  const cold = offline === 'cold' && route.screen !== 'settings';

  return (
    <div className="app-root" data-testid="app">
      <ConnectionNews state={state} />
      <AppShell
        screen={route.screen}
        commands={commands}
        onRefresh={refresh}
        counts={navCounts(cards, liveProjects(dashboard.projects.data).length)}
        savedViews={savedViews(cards, route.screen, filterOf(route.query), hasCopy)}
        running={
          <RunningCard
            running={running}
            active={cards.active}
            now={now}
            stands={stands}
            writable={state.status === 'live'}
            onStop={(row) => void store.task.press(row, 'task.stop')}
          />
        }
        connection={<ConnectionLine state={state} />}
        summary={cold ? undefined : screenSummary(route, dashboard, cards)}
        keys={keys}
        stripStatus={<StripStatus state={state} version={version} />}
        readOnly={readOnly}
        stepBar={<StepBar />}
        paneSubject={usePaneSubject(route, dashboard)}
        paneKey={paneKey(route, dashboard)}
        banner={
          <>
            {offline !== null && (
              <OfflineBanner
                {...state}
                kind={offline}
                snapshotAt={copiedAt}
                connectionHref={formatRoute({ screen: 'settings', query: {} })}
                onStop={() => void controller.stop()}
                onRetryNow={() => void controller.retryNow()}
              />
            )}
            <Notices />
          </>
        }
        inspector={<Inspector key={dashboard.switches} screen={route.screen} />}
      >
        {/* Keyed on the screen, so leaving a broken one leaves its error behind, and on the store,
            so another one is read from nothing (D336). Without a daemon and with nothing it
            read, a screen would only show zeros: the cold notice stands alone. */}
        {!cold && (
          <ScreenBoundary key={`${route.screen} ${dashboard.switches}`}>
            <View connection={<ConnectionPanel />} sync={<SyncPanel />} />
          </ScreenBoundary>
        )}
      </AppShell>
    </div>
  );
}

function useScreenKeys(screen: Screen): KeyHint[] {
  const chart = useChartKeys();
  const isSeveral = useSeveral().at !== 'none';
  return screenKeys(screen, chart, isSeveral);
}

/** The pane of a screen. Keyed on the store by its caller: what it read is that store's (D336). */
function Inspector({ screen }: { screen: Screen }) {
  const { state, store } = useStore();
  if (screen === 'memory') return <MemoryInspector onChanged={() => void store.reloadMemoryResults()} />;
  // Keyed on the note, so a pending remove or an error stays with the note it was for.
  if (screen === 'notes') return <NoteInspector key={state.selectedNote?.id ?? 'none'} />;
  return screen === 'graph' ? <GraphInspector /> : <TaskInspector />;
}

/** The figures of a screen that has them, for the bar over it. */
function screenSummary({ screen, query }: Route, state: DashboardState, cards: Cards): ReactNode {
  if (screen === 'tasks') return <ListSummary />;
  if (screen === 'dashboard' && state.summary.data.report !== null) return <DashboardSummary cards={cards} />;
  return screen === 'charts' ? <ChartsSummary query={query} /> : undefined;
}

/**
 * Whether the pane has anything to show (D307): it closes itself when nothing
 * is selected. Tasks and the dashboard open the selection in place instead.
 */
function usePaneSubject(route: Route, state: DashboardState): boolean {
  const isSeveral = useSeveral().rows.length > 0;
  const { screen } = route;
  const key = paneKey(route, state);
  if (isSeveral) return true;
  if (screen === 'tasks' || screen === 'dashboard') return state.route.sel !== null;
  return key !== null;
}

/**
 * On the screens a later wave restyles, the pane is the only place a
 * selection is read, so choosing something opens it; on Tasks and the
 * dashboard Enter or `i` does. Triage and Charts can have the same task
 * selected, so the key names the screen: going from one to the other opens it.
 */
function paneKey({ screen, query }: Route, state: DashboardState): string | null {
  switch (screen) {
    case 'memory':
      return state.memorySelection?.id ?? null;
    case 'notes':
      return state.selectedNote?.id ?? null;
    case 'graph':
      return state.graphSelection?.id ?? null;
    case 'triage': {
      // The address's, as the store may still have what a chart selected.
      const { sel } = routeStateOf(query);
      return sel === null ? null : `triage ${sel}`;
    }
    case 'charts':
      // A chart selects through the store, so its selection is the route's.
      return state.route.sel === null ? null : `charts ${state.route.sel}`;
    default:
      return null;
  }
}
