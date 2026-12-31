import { countOf, OVERDUE_FILTER, pageKey } from '../api/baseline';
import type { ApiClient } from '../api/client';
import { narrowed } from '../api/filter';
import { usePane } from '../shell/pane';
import { TasksSummary } from '../shell/ShellParts';
import { useStore } from '../state/store';
import { useLiveRead } from '../state/useLiveRead';
import { Button } from '../ui/primitives';
import { useSeveral } from './selecting';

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

/** How many are selected, with what a mouse needs to go on or to stop. The status is there before its text, or a screen reader misses it. */
function SelectionLine({ total }: { total: number }) {
  const { several } = useStore().store.task;
  const { at, rows } = useSeveral();
  const count = rows.length;
  const pane = usePane();
  return (
    <div className="selection-line">
      <div role="status" data-testid="selection-count">
        {at === 'reading' ? 'Selecting all…' : count > 0 && (count === total ? `All ${count} selected` : `${count} selected`)}
      </div>
      {count > 0 && (
        <>
          <Button size="sm" aria-label={`Change the ${count} selected tasks`} aria-expanded={pane.shown} onClick={(event) => (pane.shown ? pane.close() : pane.open(event.currentTarget))}>
            Change
          </Button>
          <Button size="sm" variant="ghost" aria-label="Clear the selection" onClick={() => several.clear()}>
            Clear
          </Button>
        </>
      )}
    </div>
  );
}

/** The line in the bar over Tasks: every number in it is of the list below, all its pages (D388). */
export function ListSummary() {
  const { route, taskPage, tasks } = useStore().state;
  const { filter } = route;
  const isOne = useSeveral().at === 'none';
  const { data, fresh } = useLiveRead('list-counts', filter, 'page', (client) => loadCounts(client, filter));
  return (
    <>
      <SelectionLine total={taskPage.total} />
      {isOne && (
        <TasksSummary
          filter={filter}
          total={taskPage.total}
          loading={tasks.loading}
          failed={tasks.error !== null || (!tasks.loading && taskPage.query !== pageKey(route))}
          counts={fresh && data?.filter === filter ? data : null}
        />
      )}
    </>
  );
}
