import { BLOCKED_FILTER, WORKING_FILTER } from '../api/baseline';
import { doneFilter } from '../state/history';
import type { Cards } from '../state/store';

/**
 * The saved views (D307): named filters that sit in the sidebar under Tasks
 * and in the filter field's picker. A count shows only where a read already
 * supplies one (the summary's cards); Today has none, so it shows none.
 */
export type SavedViewDef = { id: string; label: string; filter: string; count?: keyof Cards };

/** The tile, the sidebar, the picker and the palette say it alike (D328). */
export const DONE_LABEL = 'Done, last 7 days';

export const SAVED_VIEWS: SavedViewDef[] = [
  { id: 'working', label: 'Working', filter: WORKING_FILTER },
  { id: 'today', label: 'Today', filter: 'due.before:tomorrow @working' },
  { id: 'blocked', label: 'Blocked', filter: BLOCKED_FILTER, count: 'blocked' },
  { id: 'triage', label: 'Triage', filter: 'status:triage', count: 'triage' },
  {
    id: 'done-week',
    label: DONE_LABEL,
    // The seven days move on at midnight, so the filter is asked for, not kept.
    get filter() {
      return doneFilter();
    },
    count: 'completed',
  },
];

/** The saved view a filter is exactly, if any. */
export function viewOf(filter: string): SavedViewDef | undefined {
  const spelled = filter.trim();
  return SAVED_VIEWS.find((view) => view.filter === spelled);
}
