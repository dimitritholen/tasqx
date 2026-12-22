import type { ApiClient } from '../api/client';
import { OPEN_FILTER } from '../api/baseline';
import { ApiError } from '../api/envelope';
import type { EventListResult, EventRow, ProjectListResult, TaskListResult, TaskRow } from '../api/types';
import { tasksToAsk } from './activity';
import type { TaskName } from './activity';
import { isOverdue } from './due';
import { addDays, completedSince, firstDay, lastDays, WEEK_DAYS } from './days';
import { donePerDay, sum } from './history';
import { isBlocked, isOpen } from './open';
import type { Cards } from './store';

/**
 * What the dashboard draws (D328), as one set: the queue, the tiles and the
 * panels come from one `task.list`, with the events of the same days read just
 * before it. It lands whole or not at all, so no figure is from an older read
 * than the one beside it.
 */

/** The days the dashboard looks back over: the last seven and the seven before them. */
export const PANEL_DAYS = 14;
/** `task.list`'s ceiling, and what one `event.list` is asked for. */
export const READ_LIMIT = 10_000;
/** The last events the activity panel shows; `event.list` is bounded, never streamed. */
export const ACTIVITY_LIMIT = 20;

const DASH_FIELDS = [
  'id', 'short_id', 'title', 'status', 'project', 'due', 'blocked', 'urgency', 'active_since', 'created', 'completed',
  // The queue's rows show these as well.
  'priority', 'tags', 'estimate', 'wait',
  // What a Stop on the running card was decided on (D368).
  '_rev',
];
/** The mark of a task without progress and who holds it (D359, D236). */
const MARK_FIELDS = ['stalled_since', 'claimed_by'];
/** The connection on which a client was refused those. */
const markless = new WeakMap<ApiClient, string>();

/** The set's tasks. A daemon older than D359 refuses a field it does not know, so it is asked once more without the marks. */
async function listMarked(client: ApiClient, params: Record<string, unknown>): Promise<TaskListResult> {
  const ask = (fields: string[]) => client.request<TaskListResult>('task.list', { ...params, fields });
  if (markless.get(client) === client.connection) return ask(DASH_FIELDS);
  try {
    return await ask([...DASH_FIELDS, ...MARK_FIELDS]);
  } catch (err) {
    if ((err as { code?: string }).code !== 'bad_request') throw err;
    markless.set(client, client.connection);
    return ask(DASH_FIELDS);
  }
}

/** The events of a window; `cut` when the read came back full, so there may be more than is held. */
export interface Events {
  rows: EventRow[];
  cut: boolean;
}

/** What an event left its task as is the daemon's to say (D369): without that no earlier day is drawn. */
const OLD_LOG = 'This daemon does not say what a change left a task as. Update tasqx to see earlier days.';

export async function loadEvents(client: ApiClient, from: number): Promise<Events> {
  const { events } = await client.request<EventListResult>('event.list', {
    entity: 'task',
    from: new Date(from).toISOString(),
    limit: READ_LIMIT,
    statuses: true,
  });
  return { rows: events, cut: events.length >= READ_LIMIT };
}

/**
 * The events half of a set. `tasksAlone`: a set without them may land, for its
 * tasks. That is so until there is a set with events to keep (D328).
 */
export async function eventsOrError(client: ApiClient, from: number, tasksAlone: boolean): Promise<Events | ApiError> {
  // No later read gets it from this daemon either, so the tasks do not wait for it.
  if (!client.supportsParam('event.list', 'statuses')) return new ApiError('unavailable', OLD_LOG);
  try {
    return await loadEvents(client, from);
  } catch (err) {
    if (!tasksAlone || !(err instanceof ApiError)) throw err;
    return err;
  }
}

export interface DashSet {
  /** When the daemon had answered: what is late and which day is today go by this, not by a clock that has moved on. */
  at: number;
  /** Open, proposed, cancelled, and finished in the last PANEL_DAYS days, in the queue's order. */
  tasks: TaskRow[];
  /** That order, as `task.list` was asked for it. */
  sort: string[];
  /** The working set, in the same order. */
  queue: TaskRow[];
  /** Null when the tasks came back full: nothing is counted from a part of them. */
  cards: Cards | null;
  storeEmpty: boolean;
  events: Events | ApiError;
}

/**
 * Events first and tasks last: two answers cannot be one revision, but every
 * change the events tell of is then in the tasks, and one that lands between
 * them is pushed, which reads both again.
 */
export async function loadDash(client: ApiClient, sort: string[], tasksAlone: boolean): Promise<DashSet> {
  // From the day before, where a replay of the first day starts.
  const from = addDays(firstDay(Date.now(), PANEL_DAYS), -1);
  const [events, { projects }] = await Promise.all([
    eventsOrError(client, from, tasksAlone),
    client.request<ProjectListResult>('project.list', { include_archived: true }),
  ]);
  const { tasks, next_offset, store_empty } = await listMarked(client, {
    filter: `${OPEN_FILTER} or status:triage or status:cancelled or ${completedSince(from)}`,
    sort,
    limit: READ_LIMIT,
  });
  const at = Date.now();
  const queue = workingOf(tasks, new Set(projects.filter((project) => project.archived).map((project) => project.name)));
  return { at, tasks, sort, queue, cards: next_offset === null ? countCards(tasks, queue.length, at) : null, storeEmpty: store_empty, events };
}

/** `@working` as the daemon reads it (`Filter::shelve` in core): ready to work on, and not in an archived project. */
function workingOf(tasks: TaskRow[], archived: ReadonlySet<string>): TaskRow[] {
  return tasks.filter(
    (task) => (task.status === 'pending' || task.status === 'active') && !task.blocked && !(task.project !== null && archived.has(task.project)),
  );
}

/** The counts of a whole set, by the daemon's own rules, so a tile and what is drawn under it are one reading. */
function countCards(tasks: TaskRow[], working: number, at: number): Cards {
  const count = (test: (task: TaskRow) => boolean) => tasks.filter(test).length;
  return {
    open: count(isOpen),
    active: count((task) => task.status === 'active'),
    overdue: count((task) => isOverdue(task, at)),
    blocked: count(isBlocked),
    triage: count((task) => task.status === 'triage'),
    completed: sum(donePerDay(tasks, lastDays(at, WEEK_DAYS), at)),
    working,
  };
}

export interface ActivityData {
  at: number;
  events: EventRow[];
  /** What each task in the tail is called, for the events that do not say. */
  tasks: Map<string, TaskName>;
}

/** The tail of the log, and the short id of every task in it (task 104). `known` spares a read, except for the `doubted`: not there when someone opened them. */
export async function loadActivity(client: ApiClient, known: ReadonlyMap<string, TaskName>, doubted?: ReadonlySet<string>): Promise<ActivityData> {
  const { events } = await client.request<EventListResult>('event.list', { limit: ACTIVITY_LIMIT });
  // Only the tail's own names are kept: a window open for weeks holds twenty of them, not every task it saw.
  const tasks = new Map(
    events.flatMap(({ entity_id }): [string, TaskName][] => {
      const name = known.get(entity_id);
      return name === undefined || name === 'unread' ? [] : [[entity_id, name]];
    }),
  );
  await Promise.all(
    tasksToAsk(events, tasks, doubted).map(async (id) => {
      try {
        tasks.set(id, (await client.request<{ short_id: number }>('task.get', { ref: id, annotations_limit: 0 })).short_id);
      } catch (err) {
        // Gone is an answer; any other failure is said, and asked again next time.
        if ((err as { code?: string }).code === 'not_found') tasks.set(id, null);
        else if (!tasks.has(id)) tasks.set(id, 'unread');
      }
    }),
  );
  return { at: Date.now(), events, tasks };
}
