import { act, screen, within } from '@testing-library/react';

import type { TaskRow } from '../api/types';
import type { BulkChange } from '../state/bulkChange';
import { baselineScript, live } from './harness';
import type { Harness } from './harness';
import { EDIT_CAPABILITIES, fails, ScriptedStep, taskDetail, taskList, taskRow } from './scripted';
import type { Script } from './scripted';

/** What the tests of a selection of several tasks share: a daemon with a list of them that takes `task.bulk`. */

export const BULK_CAPABILITIES = {
  ...EDIT_CAPABILITIES,
  methods: [...EDIT_CAPABILITIES.methods, 'task.bulk', 'event.revert', 'event.redo', 'event.steps'],
  params: { ...EDIT_CAPABILITIES.params, 'task.bulk': ['tasks', 'changes', 'dry_run'], 'event.revert': ['step'], 'event.redo': [], 'event.steps': ['limit'] },
};

export interface Server {
  rows: TaskRow[];
  /** What the daemon has against a change of a task, by its number. */
  against: Map<number, { code?: string; message: string; data?: unknown }>;
}

interface Entry {
  ref: string | number;
  expected_rev: number;
}

export const many = (count: number): TaskRow[] => Array.from({ length: count }, (_, at) => taskRow({ short_id: at + 1 }));

/** A list request, of the page on screen or of everything a filter gives. `+web` gives the tasks with that tag. */
function listOf(server: Server, params: Record<string, unknown>) {
  const all = params['filter'] === '+web' ? server.rows.filter((row) => row.tags.includes('web')) : server.rows;
  const offset = Number(params['offset'] ?? 0);
  const rows = all.slice(offset, offset + Number(params['limit'] ?? 50));
  const next = offset + rows.length;
  return taskList(rows, { total: all.length, next_offset: next < all.length ? next : null });
}

/** What the daemon makes of any date. */
const FRIDAY = '2027-01-01T00:00:00Z';

function bulk(server: Server, params: Record<string, unknown>) {
  const changes = params['changes'] as BulkChange[];
  const tasks = (params['tasks'] as Entry[]).map((entry) => ({ entry, row: server.rows.find((row) => row.short_id === entry.ref || row.id === entry.ref)! }));
  const refused = tasks.flatMap(({ entry, row }) => {
    const why = row._rev === entry.expected_rev ? server.against.get(row.short_id) : { message: 'expected_rev 1 but task is at rev 2', data: { current: row._rev } };
    return why === undefined ? [] : [{ short_id: row.short_id, code: 'conflict', data: null, ...why }];
  });
  if (refused.length > 0) return fails('conflict', 'nothing was changed: …', { refused });
  const result = { count: tasks.length, dry_run: params['dry_run'] === true, tasks: tasks.map(({ row }) => ({ short_id: row.short_id, title: row.title, _rev: row._rev + 1, results: changes.map(({ params: { set } }) => (set === undefined ? {} : { set: set['due'] == null ? set : { ...set, due: FRIDAY } })) })) };
  if (params['dry_run'] === true) return result;
  const isLast = changes.some(({ method }) => method === 'task.done' || method === 'task.cancel');
  server.rows = server.rows.flatMap((row) => (!tasks.some((task) => task.row === row) ? [row] : isLast ? [] : [{ ...row, _rev: row._rev + 1 }]));
  return new ScriptedStep(4, result);
}

export async function selecting(rows: TaskRow[], hash = '#/tasks?sel=1', overrides: Script = {}): Promise<{ it: Harness; server: Server }> {
  const server: Server = { rows, against: new Map() };
  const base = baselineScript(taskList(rows));
  const counts = base['task.list'] as (params: Record<string, unknown>) => unknown;
  const it = await live(
    {
      ...base,
      'core.capabilities': BULK_CAPABILITIES,
      'task.list': (params: Record<string, unknown>) => {
        const isOfList = params['limit'] !== 1 && ['@working', '+web', 'all'].includes(String(params['filter']));
        return isOfList ? listOf(server, params) : counts(params);
      },
      'task.get': (params: Record<string, unknown>) => taskDetail({ short_id: Number(String(params['ref']).replace(/^\D+/, '')) }),
      'task.bulk': (params: Record<string, unknown>) => bulk(server, params),
      ...overrides,
    },
    hash,
  );
  await pause();
  return { it, server };
}

/** Long enough for the debounce of an event and the reads after it. */
export const pause = (ms = 20) => act(async () => void (await new Promise((done) => setTimeout(done, ms))));

export const row = (id: number) => document.querySelector<HTMLElement>(`[data-short-id="${id}"]`)!;
/** The rows on this page that are selected, by their numbers. */
export const selected = () => [...document.querySelectorAll('[role="row"][aria-selected="true"]')].map((each) => Number(each.getAttribute('data-short-id')));
export const count = () => screen.getByTestId('selection-count').textContent;
export const pane = () => screen.getByRole('complementary', { name: 'Inspector' });
export const question = () => within(pane()).getByRole('group', { name: /tasks/ });
export const inPane = (name: string | RegExp) => within(pane()).getByRole('button', { name });

export async function click(it: Harness, id: number, keys = ''): Promise<void> {
  if (keys !== '') await it.user.keyboard(`{${keys}>}`);
  await it.user.click(within(row(id)).getAllByRole('gridcell')[2]!);
  if (keys !== '') await it.user.keyboard(`{/${keys}}`);
  await pause();
}

export async function keys(it: Harness, pressed: string): Promise<void> {
  await it.user.keyboard(pressed);
  await pause();
}

/** The tasks of a bulk: by their number, as `uuid-1` is no id that names a task for certain. */
export const refs = (...ids: number[]) => ids.map((id) => ({ ref: id, expected_rev: 1 }));

/** The requests for everything the filter gives, to hold a selection against. */
export const readsOfAll = (it: Harness) => it.transport.calls.filter(({ method, params }) => method === 'task.list' && (params['fields'] as string[] | undefined)?.includes('_rev') === true);
export const bulks = (it: Harness, dry: boolean) => it.transport.calls.filter(({ method, params }) => method === 'task.bulk' && (params['dry_run'] === true) === dry).map(({ params }) => params);
