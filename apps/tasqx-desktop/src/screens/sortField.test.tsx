import { act, screen, waitFor, within } from '@testing-library/react';

import { baselineScript, live } from '../test/harness';
import { goOffline, held } from '../test/pane';
import { fails, SCRIPTED_CAPABILITIES, taskList, taskRow } from '../test/scripted';

/** The Sort menu offers what the daemon can sort by (task #743, D388). */

const PAGE = taskList([taskRow({ short_id: 1 })], { total: 1 });
const menu = () => screen.getByRole('combobox', { name: 'Sort' });
const labels = () => within(menu()).getAllByRole('option').map((option) => option.textContent);
const isNew = (sort: unknown) => Array.isArray(sort) && sort.some((key) => /^-?(project|status)$/.test(String(key)));

/** A daemon from before D386: it refuses the two keys. */
const old = () => {
  const list = baselineScript(PAGE)['task.list'] as (params: Record<string, unknown>) => unknown;
  return baselineScript(PAGE, {
    'task.list': (params: Record<string, unknown>) => (isNew(params['sort']) ? fails('bad_request', 'unknown sort key "project"') : list(params)),
  });
};

it('offers project and status, and sorts by them', async () => {
  const it = await live(baselineScript(PAGE), '#/tasks');
  await waitFor(() => expect(labels()).toEqual(expect.arrayContaining(['Project ↑', 'Project ↓', 'Status ↑', 'Status ↓'])));
  await it.user.selectOptions(menu(), 'Project ↑');
  expect(window.location.hash).toContain('sort=project');
  await waitFor(() => expect(it.transport.calls.at(-1)?.params).toMatchObject({ sort: ['project'], limit: 50 }));
});

it('leaves them out with a daemon that refuses them, and asks it only once', async () => {
  const it = await live(old(), '#/tasks');
  const probes = () => it.transport.calls.filter(({ params }) => isNew(params['sort'])).length;
  await waitFor(() => expect(probes()).toBe(1));
  expect(labels()).toHaveLength(16);
  await it.user.selectOptions(menu(), 'Title ↑');
  await waitFor(() => expect(it.transport.calls.at(-1)?.params).toMatchObject({ sort: ['title'] }));
  expect(probes()).toBe(1);
});

it('goes to the usual order from an address with a key that the daemon refuses', async () => {
  await live(old(), '#/tasks?sort=-project');
  await waitFor(() => expect(menu()).toHaveValue('-urgency'));
  await waitFor(() => expect(screen.getByRole('grid')).toBeInTheDocument());
  expect(screen.queryByRole('alert')).toBeNull();
});

it('replaces only the refused sort in the address: the page stays, and Back leaves', async () => {
  const before = window.history.length;
  const it = await live(old(), '#/tasks?filter=%2Bpaint&sort=-project&page=2&sel=1');
  const opened = window.history.length;
  await waitFor(() => expect(menu()).toHaveValue('-urgency'));
  expect(window.location.hash).toBe('#/tasks?filter=%2Bpaint&page=2&sel=1');
  expect(window.history.length).toBe(opened);
  expect(opened).toBeGreaterThan(before);
  await waitFor(() => expect(it.transport.calls.map(({ params }) => params)).toContainEqual(expect.objectContaining({ sort: ['-urgency'], offset: 100 })));
});

it('does not reset a sort on what the daemon of an earlier connection said', async () => {
  const slow = held();
  const it = await live(old(), '#/tasks');
  await waitFor(() => expect(it.transport.calls.some(({ params }) => isNew(params['sort']))).toBe(true));
  await goOffline(it);
  await act(async () => void (window.location.hash = '#/tasks?sort=project'));
  const list = baselineScript(PAGE)['task.list'] as (params: Record<string, unknown>) => unknown;
  it.transport.script['core.capabilities'] = SCRIPTED_CAPABILITIES;
  it.transport.script['task.list'] = (params: Record<string, unknown>) => (Array.isArray(params['sort']) && params['sort'].length === 2 ? slow.answer() : list(params));
  await act(async () => void (await it.controller.start()));
  await waitFor(() => expect(slow.waiting()).toBe(1));
  expect(window.location.hash).toBe('#/tasks?sort=project');
  await slow.release(PAGE);
  expect(menu()).toHaveValue('project');
  expect(window.location.hash).toBe('#/tasks?sort=project');
});
