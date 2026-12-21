import type { ApiClient } from '../api/client';
import type { EventListResult, EventRow, TaskListResult, TaskRow } from '../api/types';
import { unnamedTasks } from './activity';
import { addDays, startOfDay } from './history';

/**
 * What the dashboard's tiles and panels read (D328): the open tasks, what was
 * finished lately and the events of the same days. Bounded by the task list's
 * own ceiling; a read that reached its limit says so, and no trend is drawn
 * from half a history. Each is a read of its own, so one that fails takes only
 * what is drawn from it.
 */

/** The days the dashboard looks back over: this week and the one before it. */
export const PANEL_DAYS = 14;
/** `task.list`'s ceiling, and what one `event.list` is asked for. */
export const READ_LIMIT = 10_000;
/** The last events the activity panel shows; `event.list` is bounded, never streamed. */
export const ACTIVITY_LIMIT = 20;

/** What was completed in the last PANEL_DAYS days and today. */
export const FINISHED_FILTER = `completed.after:-${PANEL_DAYS + 1}d`;

const OPEN_FIELDS = ['id', 'short_id', 'title', 'status', 'project', 'due', 'blocked', 'active_since', 'created', 'completed', 'estimate', 'tracked'];

/** The rows a read answered, and whether it reached its limit: then there is more than is held here. */
export interface Rows<T> {
  rows: T[];
  cut: boolean;
}

/** One `task.list` with the fields the tiles and panels need. */
export async function loadTasks(client: ApiClient, filter: string): Promise<Rows<TaskRow>> {
  const { tasks, next_offset } = await client.request<TaskListResult>('task.list', { filter, fields: OPEN_FIELDS, limit: READ_LIMIT });
  return { rows: tasks, cut: next_offset !== null };
}

/** The task events of the days looked back over, for the open trend. */
export async function loadEvents(client: ApiClient, now: number = Date.now()): Promise<Rows<EventRow>> {
  const from = new Date(addDays(startOfDay(now), -PANEL_DAYS)).toISOString();
  const { events } = await client.request<EventListResult>('event.list', { entity: 'task', from, limit: READ_LIMIT });
  return { rows: events, cut: events.length >= READ_LIMIT };
}

export interface ActivityData {
  events: EventRow[];
  /** Task uuid to short id for the tasks the events do not name; null for one that is gone. */
  tasks: Map<string, number | null>;
}

/** The tail of the log, and the short id of every task in it (task 104). `known` spares a read. */
export async function loadActivity(client: ApiClient, known: ReadonlyMap<string, number | null>): Promise<ActivityData> {
  const { events } = await client.request<EventListResult>('event.list', { limit: ACTIVITY_LIMIT });
  const tasks = new Map(known);
  await Promise.all(
    unnamedTasks(events, tasks).map(async (id) => {
      try {
        tasks.set(id, (await client.request<{ short_id: number }>('task.get', { ref: id, annotations_limit: 0 })).short_id);
      } catch (err) {
        // Gone is an answer; any other failure leaves it a task without a name.
        if ((err as { code?: string }).code === 'not_found') tasks.set(id, null);
      }
    }),
  );
  return { events, tasks };
}
