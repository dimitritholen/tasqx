import { cleanup, screen, waitFor, within } from '@testing-library/react';

import { everything, LOADED } from '../test/everything';
import { live } from '../test/harness';
import type { Harness } from '../test/harness';
import { bringBack, cutOff, tick, visit } from '../test/offline';
import { taskList } from '../test/scripted';

/** Offline, a filter, sort, page or search that was changed says that it applies later (#298). */

const WAITS = 'Applies once tasqx is back. What is shown still answers the choice before it.';
const line = () => screen.queryByText(WAITS);
const main = () => within(screen.getByRole('main'));

async function offline(name: keyof typeof LOADED, script = everything(), hash = `#/${name}`): Promise<Harness> {
  const it = await live(script, hash);
  await LOADED[name]();
  // The list under a debounced filter bar is asked for once more.
  await new Promise((done) => setTimeout(done, 300));
  await tick();
  await cutOff(it);
  expect(line()).toBeNull();
  return it;
}

const pick = (label: string, option: string) => (it: Harness) => it.user.selectOptions(main().getByLabelText(label), option);

const CHANGES: { name: keyof typeof LOADED; what: string; change: (it: Harness) => Promise<unknown>; back: (it: Harness) => Promise<unknown> }[] = [
  { name: 'tasks', what: 'filter', change: () => visit('#/tasks?filter=%2Bweb'), back: () => visit('#/tasks') },
  { name: 'tasks', what: 'sort', change: pick('Sort', 'due'), back: pick('Sort', '-urgency') },
  { name: 'tasks', what: 'page', change: () => visit('#/tasks?page=1'), back: () => visit('#/tasks') },
  { name: 'dashboard', what: 'sort', change: () => visit('#/dashboard?sort=due'), back: () => visit('#/dashboard') },
  { name: 'memory', what: 'search', change: (it) => it.user.type(main().getByLabelText('Search'), 'x'), back: (it) => it.user.clear(main().getByLabelText('Search')) },
  { name: 'memory', what: 'type', change: pick('Type', 'doc'), back: pick('Type', 'all') },
  { name: 'notes', what: 'search', change: (it) => it.user.type(main().getByLabelText('Search'), 'x'), back: (it) => it.user.clear(main().getByLabelText('Search')) },
  { name: 'notes', what: 'status', change: pick('Show', 'archived'), back: pick('Show', 'open') },
  { name: 'reports', what: 'group', change: pick('Group by', 'status'), back: pick('Group by', 'project') },
  { name: 'reports', what: 'period', change: pick('Period', '1'), back: pick('Period', '0') },
];

describe('a choice that only the daemon can answer', () => {
  it.each(CHANGES)('$name, $what: says it applies later, until it is taken back or the daemon answers', async ({ name, change, back }) => {
    const it = await offline(name);
    await change(it);
    await waitFor(() => expect(line()).toBeInTheDocument());
    await back(it);
    await waitFor(() => expect(line()).toBeNull());
    await change(it);
    await bringBack(it);
    await waitFor(() => expect(line()).toBeNull());
    await it.controller.stop();
  });
});

it('a choice that is answered from what is held says nothing', async () => {
  const it = await offline('charts');
  await visit('#/charts?chart=treemap');
  await visit('#/charts?chart=treemap&done=1');
  expect(line()).toBeNull();
  await it.controller.stop();
});

it('another period of Charts says that its days are read later', async () => {
  const it = await offline('charts');
  await visit('#/charts?chart=flow&weeks=4');
  expect(main().getByText('The event log of these 4 weeks was not read yet. This applies once tasqx is back.')).toBeInTheDocument();
  expect(main().queryByText(/^Reading the event log/)).toBeNull();
  await it.controller.stop();
});

it('neither the bar over the list nor the queue gives the rows the name of a choice they do not answer', async () => {
  const it = await offline('tasks');
  expect(screen.getByText('1 task')).toBeInTheDocument();
  await visit('#/tasks?filter=%2Bweb');
  expect(screen.queryByText('1 task')).toBeNull();
  await it.controller.stop();
  cleanup();
  const other = await offline('dashboard');
  await visit('#/dashboard?sort=due');
  expect(screen.getByText('by urgency')).toBeInTheDocument();
  await other.controller.stop();
});

it('nothing is said to match no task before the daemon was asked', async () => {
  const it = await live(everything({ 'task.list': taskList([]) }), '#/tasks?filter=%2Bnone');
  await screen.findByText('No task matches this filter');
  await cutOff(it);
  expect(screen.getByText('No task matches this filter')).toBeInTheDocument();
  await visit('#/tasks?filter=%2Bother');
  await waitFor(() => expect(line()).toBeInTheDocument());
  expect(screen.queryByText('No task matches this filter')).toBeNull();
  await it.controller.stop();
});
