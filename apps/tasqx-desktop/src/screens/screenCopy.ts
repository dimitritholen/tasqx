import { useCallback, useSyncExternalStore } from 'react';

import type { Route, Screen } from '../shell/router';
import type { LiveReads } from '../state/liveReads';
import { useStore } from '../state/store';
import type { DashboardState } from '../state/store';
import { INBOX } from '../state/triage';
import { DASH } from '../state/useShell';
import { COUNTS } from './projectCounts';
import { routeStateOf } from './route';

/** What each screen has of its own to show while the daemon is away (#127). */

type At = number | null;

interface Reads {
  /** What the screen is there to show: with none of it, there is no copy. */
  main: At[];
  /** What stands beside that. It makes the copy no younger, and is none by itself. */
  beside: At[];
}

type Held = (slot: string) => At;

/** The open task, where the address has it selected. */
const openTask = ({ selected }: DashboardState, sel: At): At => (selected.data !== null && selected.data.short_id === sel ? selected.goodAt : null);

const READS: Record<Screen, (state: DashboardState, held: Held, route: Route) => Reads> = {
  // Until its own set is in, the page and the summary stand in for it, as on the screen itself.
  dashboard: (state, held) => ({
    main: held(DASH) === null ? [state.tasks.goodAt, state.summary.goodAt] : [held(DASH)],
    beside: [held('activity'), openTask(state, state.route.sel)],
  }),
  tasks: (state) => ({ main: [state.tasks.goodAt], beside: [state.summary.goodAt, openTask(state, state.route.sel)] }),
  triage: (state, held, { query }) => ({ main: [held(INBOX)], beside: [openTask(state, routeStateOf(query).sel)] }),
  projects: (state, held) => ({ main: [state.projects.goodAt], beside: [held(COUNTS)] }),
  memory: (state) => ({ main: [state.memoryResults.goodAt], beside: [state.memorySelection === null ? null : state.memoryDetail.goodAt] }),
  notes: (state) => ({ main: [state.notes.goodAt], beside: [] }),
  graph: (state) => ({ main: [state.graph.goodAt], beside: [] }),
  charts: (state, held) => ({ main: [held('charts')], beside: [openTask(state, state.route.sel)] }),
  reports: (_, held) => ({ main: [held('report')], beside: [] }),
  // It shows this app and its connection, nothing it read.
  settings: () => ({ main: [], beside: [] }),
};

const known = (times: At[]): number[] => times.filter((at) => at !== null);

/** When the oldest read of what a screen shows succeeded, or null while it has nothing to show. */
export function copiedAt(route: Route, state: DashboardState, reads: LiveReads): At {
  const { main, beside } = READS[route.screen](state, (slot) => reads.get(slot).goodAt, route);
  return known(main).length === 0 ? null : Math.min(...known([...main, ...beside]));
}

export function useCopiedAt(route: Route): At {
  const { state, store } = useStore();
  const subscribe = useCallback((onChange: () => void) => store.reads.subscribe(onChange), [store]);
  const snapshot = () => copiedAt(route, state, store.reads);
  return useSyncExternalStore(subscribe, snapshot, snapshot);
}
