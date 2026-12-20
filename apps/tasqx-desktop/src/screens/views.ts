import { BLOCKED_FILTER, COMPLETED_FILTER } from '../api/baseline';
import type { Cards } from '../state/store';

/**
 * The saved views (D307): named filters that sit in the sidebar under Tasks
 * and in the filter field's picker. A count shows only where a read already
 * supplies one (the summary's cards); Today has none, so it shows none.
 */
export type SavedViewDef = { id: string; label: string; filter: string; count?: keyof Cards };

export const SAVED_VIEWS: SavedViewDef[] = [
  { id: 'working', label: 'Working', filter: '@working' },
  { id: 'today', label: 'Today', filter: 'due.before:tomorrow @working' },
  { id: 'blocked', label: 'Blocked', filter: BLOCKED_FILTER, count: 'blocked' },
  { id: 'triage', label: 'Triage', filter: 'status:triage', count: 'triage' },
  { id: 'done-week', label: 'Done this week', filter: COMPLETED_FILTER, count: 'completed' },
];

/** The saved view a filter is exactly, if any. */
export function viewOf(filter: string): SavedViewDef | undefined {
  const spelled = filter.trim();
  return SAVED_VIEWS.find((view) => view.filter === spelled);
}
