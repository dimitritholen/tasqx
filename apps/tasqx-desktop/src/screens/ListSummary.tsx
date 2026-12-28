import { countOf, OVERDUE_FILTER, pageKey } from '../api/baseline';
import type { ApiClient } from '../api/client';
import { narrowed } from '../api/filter';
import { TasksSummary } from '../shell/ShellParts';
import { useStore } from '../state/store';
import { useLiveRead } from '../state/useLiveRead';

/** The overdue and the running tasks under a filter. */
interface ListCounts {
  filter: string;
  overdue: number;
  running: number;
}

async function loadCounts(client: ApiClient, filter: string): Promise<ListCounts> {
  const [overdue, running] = await Promise.all([
    countOf(client, narrowed(filter, OVERDUE_FILTER)),
    countOf(client, narrowed(filter, 'status:active')),
  ]);
  return { filter, overdue, running };
}

/** The line in the bar over Tasks: every number in it is of the list below, all its pages (D388). */
export function ListSummary() {
  const { route, taskPage, tasks } = useStore().state;
  const { filter } = route;
  const { data, error } = useLiveRead('list-counts', filter, 'page', (client) => loadCounts(client, filter));
  return (
    <TasksSummary
      filter={filter}
      total={taskPage.total}
      loading={tasks.loading}
      failed={tasks.error !== null || (!tasks.loading && taskPage.query !== pageKey(route))}
      counts={error === null && data?.filter === filter ? data : null}
    />
  );
}
