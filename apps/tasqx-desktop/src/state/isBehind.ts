import { applyEvent } from '../api/connection';
import type { TaskChangedEvent } from '../api/envelope';
import type { DashboardState } from './store';

/**
 * Whether a change names the open task and its detail does not hold it yet.
 * The page has no revision to compare: a row this window re-read after its
 * own write is current on a page it should have left.
 */
export function isBehind({ route, selected }: DashboardState, event: TaskChangedEvent): boolean {
  const { short_id, entity_id } = event.data;
  if (route.sel === null) return false;
  const open = selected.data?.short_id === route.sel ? selected.data : null;
  if (short_id !== route.sel && entity_id !== open?.id) return false;
  // Nothing read under this number yet, or another task has it now.
  if (open === null || (entity_id ?? open.id) !== open.id) return true;
  return applyEvent({ rev: open._rev }, event) !== 'ignore';
}
