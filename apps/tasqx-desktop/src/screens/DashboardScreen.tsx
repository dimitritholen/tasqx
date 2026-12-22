import { ApiError } from '../api/envelope';
import { SetAge } from '../charts/PanelError';
import { count as counted } from '../charts/scale';
import { formatRoute } from '../shell/router';
import { loadDash } from '../state/panels';
import type { DashSet } from '../state/panels';
import { selectCards, useStore } from '../state/store';
import { DASH } from '../state/useShell';
import { drawnAt, useLiveRead } from '../state/useLiveRead';
import { useNow } from '../state/useNow';
import { Activity } from './ActivityPanel';
import { AppliesLater } from './AppliesLater';
import { DonePerDay, Projects } from './DashFigures';
import { DashPanel } from './DashPanel';
import { Tiles } from './DashTiles';
import { FirstRun } from './FirstRun';
import { sortKeyOf, useScreenRoute } from './route';
import { TaskTable } from './TaskTable';
import type { OwnRows } from './TaskTable';

/**
 * What is open, what is running, what is late (D328): six tiles, the head of
 * the working set, and beside it the load per project, what was finished per
 * day and the tail of the event log. All but the last are one set.
 */

/** The queue is a preview at every width; the whole of it is one link away. */
const QUEUE_SHOWN = 8;

/** `by urgency`: the order the table is in, which its headers can change. */
const orderOf = (sort: string[]): string => {
  const key = sortKeyOf(sort[0] ?? '') ?? 'urgency';
  return `by ${key === 'short_id' ? 'ID' : key}`;
};

/** The dashboard's set, in the order its queue is sorted by. */
function useDashSet(sort: string[]) {
  const { store } = useStore();
  return useLiveRead<DashSet>(DASH, sort.join(), 'charts', (client) => {
    const { data: held } = store.reads.get<DashSet>(DASH);
    return loadDash(client, sort, held === undefined || held.events instanceof ApiError);
  });
}

export function DashboardScreen() {
  const { sort } = useScreenRoute();
  const { state } = useStore();
  const { tasks, taskPage } = state;
  const clock = useNow(30_000);
  const read = useDashSet(sort);
  const { data: set } = read;
  const cards = set?.cards ?? selectCards(state);
  const now = drawnAt(read, clock);

  // Until the first set is in, the page and the summary of the same sync stand in for it.
  if (set?.storeEmpty ?? (taskPage.store_empty && !tasks.loading && tasks.error === null)) return <FirstRun />;

  return (
    <div className="screen screen-wide dash">
      {set !== undefined && <SetAge read={read} at={set.at} />}
      <Tiles cards={cards} set={set} now={now} />
      <div className="dash-body">
        <Queue order={orderOf(set?.sort ?? sort)} behind={set !== undefined && set.sort.join() !== sort.join()} own={set?.cards ? { rows: set.queue, now } : undefined} total={cards.working} />
        <div className="dash-side">
          <DashPanel title="Projects" side="open tasks" read={read} failed="Could not load the projects" skeleton={5}>
            {(data) => <Projects set={data} />}
          </DashPanel>
          <DashPanel title="Done per day" side={`${cards.completed} in the last 7 days`} read={read} failed="Could not load what was done" skeleton={5}>
            {(data) => <DonePerDay set={data} />}
          </DashPanel>
          <Activity now={clock} />
        </div>
      </div>
    </div>
  );
}

function Queue({ order, behind, own, total }: { order: string; behind: boolean; own: OwnRows | undefined; total: number }) {
  return (
    <section className="dash-queue" aria-labelledby="dash-queue">
      <header className="dash-head">
        <h2 className="dash-title" id="dash-queue">
          Queue
        </h2>
        <span className="panel-side">{order}</span>
      </header>
      <AppliesLater behind={behind} />
      <TaskTable label="Working set" preview={{ limit: QUEUE_SHOWN, own }} />
      <a className="panel-link" href={formatRoute({ screen: 'tasks', query: {} })}>
        {total > 0 ? `All ${counted(total, 'task')} →` : 'Tasks →'}
      </a>
    </section>
  );
}
