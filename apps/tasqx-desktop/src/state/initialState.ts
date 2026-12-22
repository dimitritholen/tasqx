import type { Project, TaskDetail, TaskRow } from '../api/types';
import type { GraphData } from './graph';
import { DEFAULT_MEMORY_FILTERS } from './memory';
import { NO_FILES } from './memoryFiles';
import { NO_FIELDS } from './paneFields';
import { DEFAULT_ROUTE } from './store';
import type { DashboardState, MemoryDetail, MemoryResults, NoteResults, Slice, SummaryData } from './store';

/** What the store holds before anything is read, and after another store is open (D336). */

export function idle<T>(data: T): Slice<T> {
  return { data, loading: false, error: null };
}

export function idleMemoryDetail(): MemoryDetail {
  return { doc: null, task: null, links: [] };
}

export function initialState(): DashboardState {
  return {
    route: DEFAULT_ROUTE,
    projects: idle<Project[]>([]),
    tasks: idle<TaskRow[]>([]),
    taskPage: { total: 0, offset: 0, next_offset: null, store_empty: false, query: null, at: null },
    summary: idle<SummaryData>({ report: null, blocked: 0, completed: 0, working: 0, nextMoment: null }),
    selected: idle<TaskDetail | null>(null),
    memoryResults: idle<MemoryResults>({ rows: [], matched: null, storeEmpty: false, filters: DEFAULT_MEMORY_FILTERS }),
    memorySelection: null,
    memoryDetail: idle<MemoryDetail>(idleMemoryDetail()),
    memoryFiles: NO_FILES,
    notes: idle<NoteResults>({ notes: [], total: 0, nextOffset: null, filters: null }),
    selectedNote: null,
    noteNotice: null,
    graph: idle<GraphData | null>(null),
    graphRequest: null,
    graphNews: null,
    graphSelection: null,
    graphPins: {},
    graphFocus: null,
    triageSaid: null,
    triageCount: null,
    drafts: {},
    ...NO_FIELDS,
  };
}

/**
 * The store once another store is open: all it read goes, a slice added later
 * included, and only where the window is and what was typed and sent stays,
 * which draftOwner keeps per store.
 */
export function afterSwitch(state: DashboardState): DashboardState {
  const kept = ['route', 'drafts', ...Object.keys(NO_FIELDS)] as (keyof DashboardState)[];
  return { ...initialState(), ...Object.fromEntries(kept.map((key) => [key, state[key]])) };
}
