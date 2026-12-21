import { OPEN_FILTER, OVERDUE_FILTER } from '../api/baseline';
import { navigate } from '../shell/router';
import { doneFilter } from '../state/days';
import { DONE_LABEL, filterQuery } from './views';

export type CardId = 'open' | 'active' | 'overdue' | 'blocked' | 'triage' | 'completed';

/** Each tile is a filter you can walk into, and the filter lists what the tile counts. */
export const CARDS: { id: CardId; label: string; filter: string }[] = [
  { id: 'open', label: 'Open', filter: OPEN_FILTER },
  { id: 'active', label: 'Running', filter: 'status:active' },
  { id: 'overdue', label: 'Overdue', filter: OVERDUE_FILTER },
  { id: 'blocked', label: 'Blocked', filter: '@blocked' },
  // D238: proposals waiting to be accepted, outside the working set.
  { id: 'triage', label: 'Triage', filter: 'status:triage' },
  {
    id: 'completed',
    label: DONE_LABEL,
    get filter() {
      return doneFilter();
    },
  },
];

export function openFilter(filter: string): void {
  navigate({ screen: 'tasks', query: filterQuery(filter) });
}
