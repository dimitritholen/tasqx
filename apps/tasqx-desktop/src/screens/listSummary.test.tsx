import { act, screen, waitFor } from '@testing-library/react';

import { OVERDUE_FILTER } from '../api/baseline';
import { REFRESH_DEBOUNCE_MS } from '../state/debounce';
import { baselineScript, live } from '../test/harness';
import { held } from '../test/pane';
import { fails, taskList, taskRow } from '../test/scripted';

/** The line over the task list counts that list, not the store (task #743, D388). The summary of the harness has 3 overdue and 1 running. */

const PAGE = taskList([taskRow({ short_id: 9, status: 'done' })], { total: 12 });
const DONE = '#/tasks?filter=status%3Adone';
const bar = () => document.querySelector('.topbar-summary');

/** A daemon that counts `overdue` and `running` tasks under a filter. */
function counting(counts: (filter: string) => { overdue: unknown; running: unknown }) {
  const page = baselineScript(PAGE)['task.list'] as (params: Record<string, unknown>) => unknown;
  return baselineScript(PAGE, {
    'task.list': (params: Record<string, unknown>) => {
      const [, filter, kind] = /^\((.*?)\) (.*)$/.exec(String(params['filter'])) ?? [];
      if (filter === undefined) return page(params);
      const found = counts(filter)[kind === 'status:active' ? 'running' : 'overdue'];
      if (typeof found === 'function') return found();
      return typeof found === 'number' ? taskList([], { total: found }) : found;
    },
  });
}

it('leaves out overdue and running when the list has none, whatever the store has', async () => {
  const it = await live(counting(() => ({ overdue: 0, running: 0 })), DONE);
  await waitFor(() => expect(it.transport.calls.map(({ params }) => params['filter'])).toContain(`(status:done) ${OVERDUE_FILTER}`));
  expect(bar()).toHaveTextContent(/^Custom view12 tasks$/);
});

it('counts the overdue and the running tasks of the list, on every page of it', async () => {
  await live(counting(() => ({ overdue: 5, running: 2 })), '#/tasks?filter=project%3Aa%20or%20project%3Ab');
  await waitFor(() => expect(bar()).toHaveTextContent('12 tasks5 overdue▶ 2 running'));
});

it('counts without a filter as well', async () => {
  const page = baselineScript(PAGE)['task.list'] as (params: Record<string, unknown>) => unknown;
  await live(
    baselineScript(PAGE, {
      'task.list': (params: Record<string, unknown>) => {
        if (params['filter'] === OVERDUE_FILTER) return taskList([], { total: 4 });
        return params['filter'] === 'status:active' ? taskList([], { total: 1 }) : page(params);
      },
    }),
    '#/tasks?filter=%20',
  );
  await waitFor(() => expect(bar()).toHaveTextContent('4 overdue▶ 1 running'));
});

it('never shows the counts of the filter before', async () => {
  const slow = held();
  await live(counting((filter) => (filter === 'project:b' ? { overdue: slow.answer, running: 0 } : { overdue: 5, running: 2 })), '#/tasks?filter=project%3Aa');
  await waitFor(() => expect(bar()).toHaveTextContent('5 overdue'));
  await act(async () => void (window.location.hash = '#/tasks?filter=project%3Ab'));
  await waitFor(() => expect(slow.waiting()).toBe(1));
  expect(bar()).not.toHaveTextContent('overdue');
  await slow.release(taskList([], { total: 1 }));
  await waitFor(() => expect(bar()).toHaveTextContent('1 overdue'));
});

it('counts again after a change', async () => {
  let overdue = 5;
  const it = await live(counting(() => ({ overdue, running: 0 })), DONE);
  await waitFor(() => expect(bar()).toHaveTextContent('5 overdue'));
  overdue = 4;
  await act(async () => {
    it.transport.pushEvent({ op: 'modify', entity: 'task', entity_id: 'uuid-9', short_id: 9, _rev: 2 });
    await new Promise((resolve) => setTimeout(resolve, REFRESH_DEBOUNCE_MS + 50));
  });
  await waitFor(() => expect(bar()).toHaveTextContent('4 overdue'));
});

it('never shows the counts from before a change beside the rows from after it, also not those still on their way', async () => {
  const slow = held();
  let running: unknown = 1;
  const it = await live(counting(() => ({ overdue: 0, running })), DONE);
  await waitFor(() => expect(bar()).toHaveTextContent('1 running'));
  const change = async (rev: number) => {
    const pages = it.transport.calls.filter(({ params }) => params['limit'] === 50).length;
    it.transport.pushEvent({ op: 'done', entity: 'task', entity_id: 'uuid-9', short_id: 9, _rev: rev });
    await waitFor(() => expect(it.transport.calls.filter(({ params }) => params['limit'] === 50).length).toBe(pages + 1));
  };
  running = slow.answer;
  await change(2);
  await waitFor(() => expect(slow.waiting()).toBe(1));
  expect(bar()).not.toHaveTextContent('running');
  running = 0;
  await change(3);
  await slow.release(taskList([], { total: 1 }));
  expect(bar()).not.toHaveTextContent('running');
});

it('has no counts when they could not be read', async () => {
  await live(counting(() => ({ overdue: fails('internal', 'busy'), running: 2 })), DONE);
  await waitFor(() => expect(screen.getByRole('grid')).toBeInTheDocument());
  expect(bar()).toHaveTextContent(/^Custom view12 tasks$/);
});
