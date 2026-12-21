import { useConnection } from '../api';
import { ApiError } from '../api/envelope';
import { StaleNote } from '../charts/PanelError';
import { count as counted } from '../charts/scale';
import { formatRoute, useRoute } from '../shell/router';
import { clock } from '../state/due';
import { countCards, loadDash } from '../state/panels';
import type { DashSet } from '../state/panels';
import { useStore } from '../state/store';
import { DASH, useCards, useDashSet } from '../state/useCards';
import { useLiveRead } from '../state/useLiveRead';
import { useNow } from '../state/useNow';
import { Activity } from './ActivityPanel';
import { DonePerDay, Projects } from './DashFigures';
import { DashPanel } from './DashPanel';
import { Tiles } from './DashTiles';
import { FirstRun } from './FirstRun';
import { screenRouteState, sortKeyOf, useRouteSync } from './route';
import { TaskTable } from './TaskTable';

/**
 * What is open, what is running, what is late (D328): six tiles, the head
 * of the working set, and beside it the load per project, what was finished per day and the
 * tail of the event log. The table is the Tasks table on a fixed `@working`
 * filter — the dashboard never pages, so the route's filter and page are the
 * screen's, not the query's.
 */

/** The queue is a preview at every width; the whole of it is one link away. */
const QUEUE_SHOWN = 8;

/** `by urgency`: the order the table is in, which its headers can change. */
const orderOf = (sort: string[]): string => {
  const key = sortKeyOf(sort[0] ?? '') ?? 'urgency';
  return `by ${key === 'short_id' ? 'ID' : key}`;
};

export function DashboardScreen() {
  const route = useRoute();
  useRouteSync(screenRouteState(route)!);
  const { state, store } = useStore();
  const now = useNow(30_000);
  const read = useLiveRead<DashSet>(DASH, 'charts', (client) => {
    const held = store.reads.get<DashSet>(DASH).data;
    return loadDash(client, held !== undefined && !(held.events instanceof ApiError));
  });
  const set = read.data;
  const cards = useCards();
  const current = useDashSet();
  const { status } = useConnection().state;
  const { tasks, taskPage } = state;

  if (taskPage.store_empty && !tasks.loading && tasks.error === null) return <FirstRun />;

  const { total } = taskPage;
  return (
    <div className="screen screen-wide dash">
      {set !== undefined && <StaleNote error={read.error} from={clock(set.at)} onRetry={read.retry} />}
      <Tiles cards={cards} set={current} now={now} />
      {/* Live, the newer set is a moment away; without the daemon the difference stays. */}
      {set !== current && status !== 'live' && <p className="panel-none">Projects and done per day are as they were at {clock(set!.at)}.</p>}
      <div className="dash-body">
        <section className="dash-queue" aria-labelledby="dash-queue">
          <header className="dash-head">
            <h2 className="dash-title" id="dash-queue">
              Queue
            </h2>
            <span className="panel-side">{orderOf(state.route.sort)}</span>
          </header>
          <TaskTable label="Working set" limit={QUEUE_SHOWN} />
          <a className="panel-link" href={formatRoute({ screen: 'tasks', query: {} })}>
            {total > 0 ? `All ${counted(total, 'task')} →` : 'Tasks →'}
          </a>
        </section>
        <div className="dash-side">
          <DashPanel title="Projects" side="open tasks" read={read} asked="task.list" failed="Could not load the projects" skeleton={5}>
            {(data) => <Projects set={data} />}
          </DashPanel>
          <DashPanel title="Done per day" side={`${set === undefined || set.cut ? cards.completed : countCards(set).completed} in the last 7 days`} read={read} asked="task.list" failed="Could not load what was done" skeleton={5}>
            {(data) => <DonePerDay set={data} />}
          </DashPanel>
          <Activity now={now} />
        </div>
      </div>
    </div>
  );
}
