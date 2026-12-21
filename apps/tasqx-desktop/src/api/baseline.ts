import type { ApiClient } from './client';
import { ApiError } from './envelope';
import type { ProjectListResult, Summary, TaskListResult } from './types';
import type { DashboardStore, RouteState, SliceKey } from '../state/store';

/**
 * The baseline the connection loads before it goes live (DESIGN.md D160): six
 * reads over the one connection, in a fixed order, driven by whatever route
 * state the store's setter holds. Every one of them has to be answered — a page
 * assembled from half a baseline would show counts that disagree with its rows
 * — so a failure is recorded on its slice and rethrown, and the controller
 * retries on its ladder. The page's query is the user's own, though: a daemon
 * that refuses it has answered, and asking again cannot change that, so the
 * refusal stays on the slice and the baseline goes on (D307).
 *
 * The selection is loaded after those six and is deliberately NOT one of them:
 * a task that was deleted while the app was away must not keep the whole view
 * out of `live`.
 */

/** Server pagination: 50 rows a page, everywhere. */
export const PAGE_SIZE = 50;

/** The card totals `report.summary` cannot give, as their own bounded reads. */
export const BLOCKED_FILTER = '@blocked';
/** The card counts this window and opens it: the count is the read's `total`. */
export const COMPLETED_FILTER = 'completed.after:-7d';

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

/** A background refresh: it records its failure on the slice and gives up. */
async function quiet(store: DashboardStore, key: SliceKey, task: () => Promise<void>): Promise<void> {
  try {
    await step(store, key, task);
  } catch {
    // Already on the slice as its error; nothing above this cares.
  }
}

export async function loadBaseline(client: ApiClient, store: DashboardStore): Promise<void> {
  store.attach(client);
  await client.loadCapabilities();
  await step(store, 'projects', () => readProjects(client, store));
  const route = store.getRoute();
  await step(store, 'tasks', () => readPage(client, store, route)).catch((err: unknown) => {
    if (!isRefusedQuery(err)) throw err;
  });
  await step(store, 'summary', async () => {
    const seq = store.beginRead('summary');
    const report = await readReport(client);
    const blocked = await client.request<TaskListResult>('task.list', {
      filter: BLOCKED_FILTER,
      limit: 1,
      fields: ['short_id'],
    });
    const completed = await client.request<TaskListResult>('task.list', {
      filter: COMPLETED_FILTER,
      limit: 1,
      fields: ['short_id'],
    });
    const totals = { blocked: blocked.total, completed: completed.total };
    // An event's refresh may have asked for the counts after this report was
    // read; the newer read keeps them, and only the totals land here (D307).
    if (store.isLatestRead('summary', seq)) store.setSummary({ report, ...totals });
    else store.setTotals(totals);
  });
  // The selection as it is now: it may have moved while the six were read.
  const { sel } = store.getRoute();
  if (sel !== null) await store.selectTask(sel);
}

/** A filter the daemon cannot parse, or one naming something it does not hold. */
export function isRefusedQuery(err: unknown): err is ApiError {
  return err instanceof ApiError && (err.code === 'bad_request' || err.code === 'not_found');
}

/** Re-read the page on screen — the same request the baseline made. */
export function refreshPage(client: ApiClient, store: DashboardStore): Promise<void> {
  return quiet(store, 'tasks', () => readPage(client, store, store.getRoute()));
}

/**
 * Re-read the status counts. The two card totals keep their baseline value.
 * A superseded read's answer is dropped, as `readPage` drops one (D307).
 */
export function refreshReport(client: ApiClient, store: DashboardStore): Promise<void> {
  return quiet(store, 'summary', async () => {
    const seq = store.beginRead('summary');
    try {
      const report = await readReport(client);
      if (store.isLatestRead('summary', seq)) store.setReport(report);
    } catch (err) {
      if (store.isLatestRead('summary', seq)) throw err;
    }
  });
}

export function refreshProjects(client: ApiClient, store: DashboardStore): Promise<void> {
  return quiet(store, 'projects', () => readProjects(client, store));
}

async function readProjects(client: ApiClient, store: DashboardStore): Promise<void> {
  const result = await client.request<ProjectListResult>('project.list', {});
  store.setProjects(result.projects);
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

function readReport(client: ApiClient): Promise<Summary> {
  return client.request<Summary>('report.summary', {
    group_by: 'status',
    metrics: ['count', 'overdue'],
  });
}
