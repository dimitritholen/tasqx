import type { ApiClient } from './client';
import { ApiError } from './envelope';
import type { Project, ProjectListResult, Summary, TaskListResult } from './types';
import { doneFilter } from '../state/days';
import { dueDate } from '../state/due';
import { OPEN_STATUSES } from '../state/open';
import type { DashboardStore, RouteState, SliceKey } from '../state/store';
import { groupCount } from '../state/summaryCards';

/**
 * The baseline the connection loads before it goes live (DESIGN.md D160): eight
 * reads over the one connection, in a fixed order, driven by whatever route
 * state the store's setter holds. Every one of them has to be answered — a page
 * assembled from half a baseline would show counts that disagree with its rows
 * — so a failure is recorded on its slice and rethrown, and the controller
 * retries on its ladder. The page's query is the user's own, though: a daemon
 * that refuses it has answered, and asking again cannot change that, so the
 * refusal stays on the slice and the baseline goes on (D307).
 *
 * The selection is loaded after those eight and is deliberately NOT one of them:
 * a task that was deleted while the app was away must not keep the whole view
 * out of `live`.
 */

/** Server pagination: 50 rows a page, everywhere. */
export const PAGE_SIZE = 50;

/** The card totals `report.summary` cannot give, as their own bounded reads. */
export const BLOCKED_FILTER = '@blocked';
/** What the Tasks link opens, and the number beside it. */
export const WORKING_FILTER = '@working';

/** Every open task, running and blocked ones too: what the Open tile counts and opens (D328). */
export const OPEN_FILTER = OPEN_STATUSES.map((status) => `status:${status}`).join(' or ');

/**
 * What `report.summary` counts as overdue, as a list: a time that has passed,
 * or a date whose day has ended on the daemon's machine (D377). `0d` is today as
 * a date is stored, so the two bounds leave out exactly a date due today.
 */
export const OVERDUE_FILTER = `due.before:now (due.before:0d or due.after:0d) (${OPEN_FILTER})`;

/** The one page request shape, so the baseline and a refresh cannot diverge. */
export function pageParams(route: RouteState): Record<string, unknown> {
  return {
    filter: route.filter,
    sort: route.sort,
    limit: PAGE_SIZE,
    offset: route.page * PAGE_SIZE,
  };
}

async function step(store: DashboardStore, key: SliceKey, task: () => Promise<void>): Promise<void> {
  store.startLoading(key);
  try {
    await task();
  } catch (err) {
    store.fail(key, err);
    throw err;
  }
}

/**
 * A refresh behind the screen: what is shown, a refusal or an empty state
 * included, stays until the answer replaces it. A failure goes on the slice.
 */
async function quiet<T>(store: DashboardStore, key: SliceKey, task: () => Promise<T>): Promise<T | null> {
  try {
    return await task();
  } catch (err) {
    store.fail(key, err);
    return null;
  }
}

export async function loadBaseline(client: ApiClient, store: DashboardStore): Promise<void> {
  store.attach(client);
  store.fields.onStore(client, await client.loadCapabilities());
  await step(store, 'projects', async () => void (await readProjects(client, store)));
  const route = store.getRoute();
  await step(store, 'tasks', () => readPage(client, store, route)).catch((err: unknown) => {
    if (!isRefusedQuery(err)) throw err;
  });
  await step(store, 'summary', () => readCounts(client, store));
  // The selection as it is now: it may have moved while the eight were read.
  const { sel } = store.getRoute();
  if (sel !== null) await store.selectTask(sel);
}

/** A filter the daemon cannot parse, or one naming something it does not hold. */
export function isRefusedQuery(err: unknown): err is ApiError {
  return err instanceof ApiError && (err.code === 'bad_request' || err.code === 'not_found');
}

/**
 * Re-read the page the address asks for, with the baseline's own request. A
 * query not asked for before shows as loading; the same one again does not.
 */
export async function refreshPage(client: ApiClient, store: DashboardStore): Promise<void> {
  const route = store.getRoute();
  if (store.asked.page !== pageKey(route)) store.startLoading('tasks');
  await quiet(store, 'tasks', () => readPage(client, store, route));
}

/** Re-read the status counts, the card totals and the next deadline. */
export async function refreshCounts(client: ApiClient, store: DashboardStore): Promise<void> {
  await quiet(store, 'summary', () => readCounts(client, store));
}

/** The list that is on screen after it, as `readShownProjects` has it; null when it failed. */
export function refreshProjects(client: ApiClient, store: DashboardStore): Promise<Project[] | null> {
  return quiet(store, 'projects', () => readShownProjects(client, store));
}

/** The newest read of the projects of each store: the one that lands. */
const newestProjects = new WeakMap<DashboardStore, Promise<Project[] | null>>();

/** Read the projects, and answer what the newest read by then says: an older reply is shown nowhere and says nothing. */
export async function readShownProjects(client: ApiClient, store: DashboardStore): Promise<Project[] | null> {
  let read = readProjects(client, store);
  let projects = await read;
  for (let newest = newestProjects.get(store); newest !== undefined && newest !== read; newest = newestProjects.get(store)) {
    read = newest;
    projects = await read;
  }
  return projects;
}

function readProjects(client: ApiClient, store: DashboardStore): Promise<Project[] | null> {
  const read = loadProjects(client, store);
  newestProjects.set(store, read);
  return read;
}

/** With the archived ones: Projects says how many there are, and Activity names them (#106). */
async function loadProjects(client: ApiClient, store: DashboardStore): Promise<Project[] | null> {
  const seq = store.beginRead('projects');
  try {
    const result = await client.request<ProjectListResult>('project.list', { include_archived: true });
    if (!store.isLatestRead('projects', seq)) return null;
    store.setProjects(result.projects);
    return result.projects;
  } catch (err) {
    if (store.isLatestRead('projects', seq)) throw err;
    return null;
  }
}

/** Which query a page of rows answers: its filter, sort and page. */
export function pageKey(route: Pick<RouteState, 'filter' | 'sort' | 'page'>): string {
  return `${route.filter}|${route.sort.join(',')}|${route.page}`;
}

/**
 * A superseded read's answer, rows or failure, is dropped: the newer read
 * that superseded it owns the slice, and its loading flag stays up until its
 * own answer lands (D307).
 */
async function readPage(client: ApiClient, store: DashboardStore, route: RouteState): Promise<void> {
  const seq = store.beginRead('tasks');
  store.asked.page = pageKey(route);
  try {
    const result = await client.request<TaskListResult>('task.list', pageParams(route));
    if (store.isLatestRead('tasks', seq)) store.setTasks(result, route.page * PAGE_SIZE, pageKey(route));
  } catch (err) {
    if (store.isLatestRead('tasks', seq)) throw err;
  }
}

/**
 * The earliest completion dated ahead, from a clock that runs ahead, so nearly
 * always none. The daemon does not sort by it and answers a page: what is not
 * on the page is asked for again, before the earliest one on it.
 */
async function nextCompletion(client: ApiClient): Promise<string | undefined> {
  let earliest: string | undefined;
  for (;;) {
    const filter = `completed.after:now${earliest === undefined ? '' : ` completed.before:${earliest}`}`;
    const { tasks, next_offset } = await client.request<TaskListResult>('task.list', { filter, fields: ['completed'] });
    const found = first(tasks.map((row) => row.completed));
    if (found === undefined || next_offset === null) return found ?? earliest;
    earliest = found;
  }
}

/**
 * The next open deadline with a time. A date is late when the day ends, which is
 * a turn of its own, so the read takes more than one row to look past the dates;
 * a time behind 200 of them is found on a later day, or at the next change.
 */
async function nextDeadline(client: ApiClient): Promise<string | null | undefined> {
  const params = { filter: `due.after:now (${OPEN_FILTER})`, sort: ['due'], limit: 200, fields: ['due'] };
  const { tasks } = await client.request<TaskListResult>('task.list', params);
  return tasks.find((row) => typeof row.due === 'string' && dueDate(row.due) === null)?.due;
}

const first = (moments: (string | null | undefined)[]): string | undefined =>
  moments.filter((at) => typeof at === 'string').sort((a, b) => Date.parse(a) - Date.parse(b))[0];

/** How many tasks a filter matches, on all its pages. */
export async function countOf(client: ApiClient, filter: string): Promise<number> {
  return (await client.request<TaskListResult>('task.list', { filter, limit: 1, fields: ['short_id'] })).total;
}

/** The counts as one read of six requests; a superseded one is dropped, as `readPage` drops one (D307). */
async function readCounts(client: ApiClient, store: DashboardStore): Promise<void> {
  const seq = store.beginRead('summary');
  try {
    // What is still ahead first: a moment that passes while the rest are read is counted already.
    const [due, dated] = await Promise.all([
      nextDeadline(client),
      nextCompletion(client),
    ]);
    const triage = store.triageReads.begin();
    // The report last: it may take minutes, and the daemon answers a connection in order.
    const [blocked, completed, working, report] = await Promise.all([
      countOf(client, BLOCKED_FILTER),
      countOf(client, doneFilter()),
      countOf(client, WORKING_FILTER),
      client.request<Summary>('report.summary', { group_by: 'status', metrics: ['count', 'overdue'] }),
    ]);
    const nextMoment = first([due, dated]) ?? null;
    if (!store.isLatestRead('summary', seq)) return;
    store.setSummary({ report, blocked, completed, working, nextMoment });
    store.countTriage(triage, groupCount(report, 'triage'));
  } catch (err) {
    if (store.isLatestRead('summary', seq)) throw err;
  }
}
