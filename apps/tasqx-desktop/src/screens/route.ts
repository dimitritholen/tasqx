import { useEffect } from 'react';

import { useConnection } from '../api';
import { pageKey, refreshPage } from '../api/baseline';
import type { TaskDetail } from '../api/types';
import { currentRoute, navigate, updateQuery, useRoute } from '../shell/router';
import type { Query, Route } from '../shell/router';
import { DEFAULT_ROUTE, useStore } from '../state/store';
import type { DashboardStore, RouteState } from '../state/store';
import { useNow } from '../state/useNow';
import { filterOf, filterQuery } from './views';

/**
 * The hash query is the only place filter, sort, page and selection live: the
 * store's RouteState is derived from it, never the other way round, so a screen
 * that is navigated away from and back to comes back to the same rows. This
 * module is the one translation between the two, and the effect that re-reads
 * whatever the change invalidated.
 */

/** The keys of D386. No capability names them, so whether a daemon has them is only known by asking (`SortField`). */
export const NEWER_SORT_KEYS: readonly string[] = ['project', 'status'];

/** The keys `task.list` sorts by (list_sort.rs); `-` descends. */
export const SORT_KEYS = [
  'urgency',
  'short_id',
  'priority',
  'due',
  'created',
  'modified',
  'title',
  'tokens',
  'project',
  'status',
] as const;

export type SortKey = (typeof SORT_KEYS)[number];

/** Keys whose first click is most useful descending: newest, most urgent first. */
const DESC_FIRST = new Set<string>(['urgency', 'created', 'modified', 'tokens']);

export function isSortKey(key: string): key is SortKey {
  return (SORT_KEYS as readonly string[]).includes(key);
}

/** `-due` → `due`; anything else is itself. */
export function sortKeyOf(term: string): string {
  return term.startsWith('-') ? term.slice(1) : term;
}

/** A header click: same key flips the direction, a new key starts on its own. */
export function toggleSort(current: string[], key: SortKey): string {
  const term = current[0] ?? '';
  if (term === key) return `-${key}`;
  if (term === `-${key}`) return key;
  return DESC_FIRST.has(key) ? `-${key}` : key;
}

function parseSort(value: string | undefined): string[] {
  if (value === undefined || !isSortKey(sortKeyOf(value))) return DEFAULT_ROUTE.sort;
  return [value];
}

function parseIndex(value: string | undefined): number | null {
  const parsed = Number(value);
  return value !== undefined && Number.isInteger(parsed) && parsed >= 0 ? parsed : null;
}

/**
 * Route state out of the query. `fixed` is what a screen does not let the query
 * decide — the dashboard's working set is always `@working`, page 0.
 */
export function routeStateOf(query: Query, fixed: Partial<RouteState> = {}): RouteState {
  return {
    filter: filterOf(query) ?? DEFAULT_ROUTE.filter,
    sort: parseSort(query['sort']),
    page: parseIndex(query['page']) ?? 0,
    sel: parseIndex(query['sel']),
    ...fixed,
  };
}

/**
 * The rows a screen's address asks for, or null for a screen that reads none.
 * The screens sync from it, and the window seeds the store from it before it
 * connects, so the baseline's first read is already the page on the address
 * (D307).
 */
export function screenRouteState(route: Route): RouteState | null {
  if (route.screen === 'tasks') return routeStateOf(route.query);
  if (route.screen !== 'dashboard') return null;
  const working = routeStateOf(route.query, { filter: '@working', page: 0 });
  // Only Tasks asks whether the daemon takes these; here a refusal would leave the screen without rows.
  const isNewer = NEWER_SORT_KEYS.includes(sortKeyOf(working.sort[0]!));
  return isNewer ? { ...working, sort: DEFAULT_ROUTE.sort } : working;
}

/** What a new task may take from the filter in view (D307). */
export type Prefill = { project: string | undefined; tags: string[] };

export const NO_PREFILL: Prefill = { project: undefined, tags: [] };

/**
 * The filter's explicit project and plus-tags, the only things a new task
 * made from it is given: never dates, status or priority, which a filter
 * narrows by but a new task does not inherit (D307).
 *
 * Only a filter whose every term applies is read: one conjunction of plain
 * words, joined by spaces or `and`. A quote, a group or an `or` (any case, as
 * the core parser reads them) means a term may apply only on some branch, or
 * a space may sit inside one term, so nothing is prefilled. Of the terms, one
 * plain `project:<name>`, or `proj:` for short, names the project (two name none), and each plain
 * `+<tag>` is a tag.
 */
export function prefillOf(filter: string): Prefill {
  if (!isPlainConjunction(filter)) return NO_PREFILL;
  const tokens = filter.split(/\s+/).filter((token) => token !== '');
  const projects = tokens.flatMap((token) => /^proj(?:ect)?:([^\s\\]+)$/.exec(token)?.[1] ?? []);
  const tags = tokens.flatMap((token) => /^\+([^+\s\\]+)$/.exec(token)?.[1] ?? []);
  return { project: projects.length === 1 ? projects[0] : undefined, tags };
}

/** No quote, group or `or`: every term of the filter applies to every row it matches. */
export function isPlainConjunction(filter: string): boolean {
  if (/["()]/.test(filter)) return false;
  return !filter.split(/\s+/).some((token) => token.toLowerCase() === 'or');
}

/** Writing the query is how anything changes; changing the filter starts over at page 0. */
export function setFilter(filter: string): void {
  updateQuery({ filter: null, view: null, page: null, ...filterQuery(filter) });
}

export function setSort(sort: string): void {
  updateQuery({ sort, page: null });
}

export function setPage(page: number): void {
  updateQuery({ page: page === 0 ? null : String(page) });
}

export function setSelection(shortId: number | null): void {
  updateQuery({ sel: shortId === null ? null : String(shortId) });
}

/** Select a task that was just found by its uuid: the pane shows that very answer, whoever has its number next (D329). */
export function selectFound(store: DashboardStore, task: TaskDetail): void {
  store.showTask(task);
  setSelection(task.short_id);
}

/** Show a task that was just found by its uuid on Tasks, from whichever screen. On Tasks the list stays as it is filtered. */
export function showFound(store: DashboardStore, task: TaskDetail): void {
  if (currentRoute().screen === 'tasks') return selectFound(store, task);
  store.showTask(task);
  navigate({ screen: 'tasks', query: { sel: String(task.short_id) } });
}

/**
 * Push the route into the store and read what it asks for that was not asked
 * yet: the page when filter, sort or page moved, the detail when the selection
 * did. Nothing is read while the connection is not live, because a read on a
 * dead socket would only put a transport error where the "Not connected" state
 * belongs. The baseline reads the route it finds; what moved after that is
 * read here on return to live, once, whether or not the daemon accepts it.
 */
function useRouteSync(route: RouteState): void {
  const { store } = useStore();
  const { state, client } = useConnection();
  const live = state.status === 'live';
  const { filter, page, sel } = route;
  const sort = route.sort.join(',');

  useEffect(() => {
    const next = { filter, sort: sort.split(','), page, sel };
    const current = store.getRoute();
    if (pageKey(current) !== pageKey(next) || current.sel !== sel) store.setRoute(next);
    if (!live) return;
    // Against what was asked, not against the route: a route that moved during
    // a sync has nothing left to move on return to live, only to read (D307).
    if (store.asked.page !== pageKey(next)) void refreshPage(client, store);
    if (store.asked.sel !== sel) void store.selectTask(sel);
  }, [client, filter, live, page, sel, sort, store]);
}

/** What a screen with rows asks for, kept in step with the store. The clock, because a view may be named by its days. */
export function useScreenRoute(): RouteState {
  useNow(60_000);
  const target = screenRouteState(useRoute())!;
  useRouteSync(target);
  return target;
}
