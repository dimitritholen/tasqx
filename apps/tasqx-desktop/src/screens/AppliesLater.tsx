import { useConnection } from '../api';
import { isRefusedQuery, pageKey } from '../api/baseline';
import type { DashboardStore, RouteState } from '../state/store';

/**
 * Under the controls that ask the daemon something (#298). Offline they still
 * move, and what is on screen answers the choice before: `behind` says that
 * it does. It is there for the whole outage, so a screen reader hears it change.
 */
export function AppliesLater({ behind }: { behind: boolean }) {
  const { offline } = useConnection().state;
  if (!offline) return null;
  return (
    <p className="applies-later" role="status">
      {behind && 'Applies once tasqx is back. What is shown still answers the choice before it.'}
    </p>
  );
}

/** Whether the rows, or the refusal, on the page answer another filter, sort or page than `target`. */
export function isPageBehind(store: DashboardStore, target: Omit<RouteState, 'sel'>): boolean {
  const { taskPage, tasks } = store.getState();
  const key = pageKey(target);
  return taskPage.query !== key && !(store.asked.page === key && isRefusedQuery(tasks.error));
}

/** The filters of a list are plain values, so two that say the same are the same question. */
export function isSameQuestion<T extends object>(asked: T, answered: T | null): boolean {
  return answered !== null && (Object.keys(asked) as (keyof T)[]).every((key) => asked[key] === answered[key]);
}
