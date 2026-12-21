import { act, screen, waitFor } from '@testing-library/react';

import type { Capabilities } from '../api/envelope';
import { SCREENS } from '../shell/router';
import { baselineScript, live } from '../test/harness';
import type { Harness } from '../test/harness';
import { GRAPH_CAPABILITIES, graphNode, graphResult, MEMORY_CAPABILITIES, taskDetail, taskList } from '../test/scripted';
import type { Script } from '../test/scripted';

/**
 * Every screen shows what it read from the store open now (D336). Another
 * store open, each is built again from nothing, so no cache of its own, read
 * from the one before, is left on screen; the same store again keeps it all.
 */

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: vi.fn() }));

type Which = Pick<Capabilities, 'store' | 'store_id'>;
const A: Which = { store: '/tmp/a/tasks.db', store_id: 'id-a' };
const B: Which = { store: '/tmp/b/tasks.db', store_id: 'id-b' };

async function on(store: Which, it: Harness): Promise<void> {
  it.transport.script['core.capabilities'] = { ...(it.transport.script['core.capabilities'] as Capabilities), ...store };
  await act(async () => void (await it.controller.start()));
  await waitFor(() => expect(it.controller.getState().status).toBe('live'));
}

/** What the screen is built of: the last thing in the main region. */
const built = () => document.getElementById('main-content')!.lastElementChild;

describe.each(SCREENS)('the %s screen', (name) => {
  async function shown(): Promise<{ it: Harness; first: Element | null }> {
    const script: Script = { 'core.capabilities': { ...GRAPH_CAPABILITIES, ...A } };
    const it = await live(baselineScript(taskList([]), script), `#/${name}`);
    return { it, first: built() };
  }

  it('is built again once another store is open', async () => {
    const { it, first } = await shown();
    await on(B, it);
    expect(built()).not.toBe(first);
  });

  it('stays as it is on a reconnect to the same store', async () => {
    const { it, first } = await shown();
    await on(A, it);
    expect(built()).toBe(first);
  });
});

it('Graph shows nothing of the graph it read from the store before', async () => {
  let of = 'Alpha';
  const T = 'task:u1';
  const script: Script = {
    'core.capabilities': { ...GRAPH_CAPABILITIES, ...A },
    'graph.query': () => graphResult(T, [graphNode(T, { label: `${of} root`, short_id: 1 })], []),
  };
  const it = await live(baselineScript(taskList([]), script), '#/graph?root=1');
  expect(await screen.findAllByText('Alpha root')).not.toHaveLength(0);
  of = 'Bravo';
  await on(B, it);
  expect(await screen.findAllByText('Bravo root')).not.toHaveLength(0);
  expect(screen.queryAllByText('Alpha root')).toHaveLength(0);
});

it('the focus in an inspector a switch closes goes where closing it would put it', async () => {
  const task = taskDetail({ short_id: 5, title: 'Ship it', annotations_total: 0, annotations: [] });
  const script: Script = {
    'core.capabilities': { ...MEMORY_CAPABILITIES, ...A },
    'memory.list': { count: 0, total: 0, next_offset: null, docs: [] },
    'link.list': { count: 0, total: 0, next_offset: null, links: [] },
    'task.get': task,
  };
  const it = await live(baselineScript(taskList([]), script), '#/memory');
  await act(() => it.store.selectMemoryAnnotation('a1', 5));
  await it.user.click(screen.getByLabelText('Add a note'));
  await on(B, it);
  expect(document.activeElement).toBe(document.getElementById('main-content'));
});
