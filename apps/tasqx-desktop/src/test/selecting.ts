import { act, screen, within } from '@testing-library/react';

import type { TaskRow } from '../api/types';
import { baselineScript, live } from './harness';
import type { Harness } from './harness';
import { taskDetail, taskList, taskRow } from './scripted';
import type { Script } from './scripted';

/** What the tests of a selection of several tasks share: a daemon with a list of them. */

export interface Server {
  rows: TaskRow[];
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

export async function selecting(rows: TaskRow[], hash = '#/tasks?sel=1', overrides: Script = {}): Promise<{ it: Harness; server: Server }> {
  const server: Server = { rows };
  const base = baselineScript(taskList(rows));
  const counts = base['task.list'] as (params: Record<string, unknown>) => unknown;
  const it = await live(
    {
      ...base,
      'task.list': (params: Record<string, unknown>) => {
        const isOfList = params['limit'] !== 1 && ['@working', '+web', 'all'].includes(String(params['filter']));
        return isOfList ? listOf(server, params) : counts(params);
      },
      'task.get': (params: Record<string, unknown>) => taskDetail({ short_id: Number(String(params['ref']).replace(/^\D+/, '')) }),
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

/** The requests for everything the filter gives, to hold a selection against. */
export const readsOfAll = (it: Harness) => it.transport.calls.filter(({ method, params }) => method === 'task.list' && (params['fields'] as string[] | undefined)?.includes('_rev') === true);
