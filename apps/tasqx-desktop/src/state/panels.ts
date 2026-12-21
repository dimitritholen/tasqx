import type { ApiClient } from '../api/client';
import { OPEN_FILTER } from '../api/baseline';
import { ApiError } from '../api/envelope';
import type { EventListResult, EventRow, TaskListResult, TaskRow } from '../api/types';
import { unnamedTasks } from './activity';
import type { TaskName } from './activity';
import { isOverdue } from './due';
import { addDays, completedSince, lastDays, weekStart } from './history';
import type { Cards } from './store';

/**
 * What the dashboard draws (D328), as one set: the tasks its tiles and panels
 * count, and the events of the same days. It lands whole or not at all, so no
 * figure is from an older read than the one beside it. The tasks are one
 * `task.list`, bounded by that call's own ceiling; a set that reached it says
 * so, and then nothing is counted from its rows.
 */

/** The days the dashboard looks back over: the last seven and the seven before them. */
export const PANEL_DAYS = 14;
/** `task.list`'s ceiling, and what one `event.list` is asked for. */
export const READ_LIMIT = 10_000;
/** The last events the activity panel shows; `event.list` is bounded, never streamed. */
export const ACTIVITY_LIMIT = 20;

const DASH_FIELDS = [
  'id', 'short_id', 'title', 'status', 'project', 'due', 'blocked', 'urgency', 'active_since', 'created', 'completed',
];

/** The events of a window; `cut` when the read came back full, so there may be more than is held. */
export interface Events {
  rows: EventRow[];
  cut: boolean;
}

export async function loadEvents(client: ApiClient, from: number): Promise<Events> {
  const { events } = await client.request<EventListResult>('event.list', {
    entity: 'task',
    from: new Date(from).toISOString(),
    limit: READ_LIMIT,
  });
  return { rows: events, cut: events.length >= READ_LIMIT };
}

/**
 * The events half of a set. Without them the first set still has its tasks to
 * show; a later one is refused whole, and the set before it stays (D328).
 */
export async function eventsOrError(client: ApiClient, from: number, replacesWhole: boolean): Promise<Events | ApiError> {
  try {
    return await loadEvents(client, from);
  } catch (err) {
    if (replacesWhole || !(err instanceof ApiError)) throw err;
    return err;
  }
}

export interface DashSet {
  /** When the daemon had answered: what is late and which day is today go by this, not by a clock that has moved on. */
  at: number;
  /** Open, proposed, cancelled, and finished in the last PANEL_DAYS days. */
  tasks: TaskRow[];
  cut: boolean;
  events: Events | ApiError;
}

export async function loadDash(client: ApiClient, replacesWhole: boolean): Promise<DashSet> {
  const first = lastDays(Date.now(), PANEL_DAYS)[0]!;
  const [list, events] = await Promise.all([
    client.request<TaskListResult>('task.list', {
      filter: `${OPEN_FILTER} or status:triage or status:cancelled or ${completedSince(first)}`,
      fields: DASH_FIELDS,
      limit: READ_LIMIT,
    }),
    // From the day before, where a replay of the first day starts.
    eventsOrError(client, addDays(first, -1), replacesWhole),
  ]);
  return { at: Date.now(), tasks: list.tasks, cut: list.next_offset !== null, events };
}

/** The counts of a whole set, by the daemon's own rules, so a tile and what is drawn under it are one reading. */
export function countCards({ tasks, at }: DashSet): Omit<Cards, 'working'> {
  const count = (test: (task: TaskRow) => boolean) => tasks.filter(test).length;
  return {
    open: count((task) => ['pending', 'active', 'backlog'].includes(task.status)),
    active: count((task) => task.status === 'active'),
    overdue: count((task) => isOverdue(task, at)),
    blocked: count((task) => task.blocked),
    triage: count((task) => task.status === 'triage'),
    completed: count((task) => task.completed !== null && Date.parse(task.completed) >= weekStart(at)),
  };
}

export interface ActivityData {
  events: EventRow[];
  /** What each task in the tail is called, for the events that do not say. */
  tasks: Map<string, TaskName>;
}

/** The tail of the log, and the short id of every task in it (task 104). `known` spares a read. */
export async function loadActivity(client: ApiClient, known: ReadonlyMap<string, TaskName>): Promise<ActivityData> {
  const { events } = await client.request<EventListResult>('event.list', { limit: ACTIVITY_LIMIT });
  // Only the tail's own names are kept: a window open for weeks holds twenty of them, not every task it saw.
  const tasks = new Map(
    events.flatMap(({ entity_id }): [string, TaskName][] => {
      const name = known.get(entity_id);
      return name === undefined || name === 'unread' ? [] : [[entity_id, name]];
    }),
  );
  await Promise.all(
    unnamedTasks(events, tasks).map(async (id) => {
      try {
        tasks.set(id, (await client.request<{ short_id: number }>('task.get', { ref: id, annotations_limit: 0 })).short_id);
      } catch (err) {
        // Gone is an answer; any other failure is said, and asked again next time.
        tasks.set(id, (err as { code?: string }).code === 'not_found' ? null : 'unread');
      }
    }),
  );
  return { events, tasks };
}
