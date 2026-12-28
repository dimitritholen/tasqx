import { act, screen, waitFor, within } from '@testing-library/react';

import type { Annotation, Check, TaskDetail } from '../api/types';
import { baselineScript, live as openLive } from './harness';
import type { Harness } from './harness';
import { EDIT_CAPABILITIES, fails, graphResult, taskDetail, taskList, taskRow } from './scripted';
import type { Script } from './scripted';

/** What the task pane's tests share: a daemon with one task it can move, and the pane open on it. */

const PAGE = taskList([taskRow({ short_id: 1 }), taskRow({ short_id: 2 })], { total: 2 });
export const EPOCH = '2026-09-01T09:00:00.000Z';

const CAPABILITIES = {
  ...EDIT_CAPABILITIES,
  methods: [...EDIT_CAPABILITIES.methods, 'graph.query', 'memory.search'],
  params: { ...EDIT_CAPABILITIES.params, 'graph.query': ['root', 'depth', 'relation_types'], 'memory.search': ['query', 'scope', 'limit', 'raw', 'mode'] },
};

export function check(id: string, body: string, state: Check['state'] = 'open'): Check {
  return { id, body, state, evidence: null, position: 1, created: EPOCH, modified: EPOCH };
}

export function note(id: string, body: string): Annotation {
  return { id, body, created: EPOCH };
}

export const DETAIL = taskDetail({ short_id: 2, title: 'Ship the pricing page', project: 'website', _rev: 7 });

/** A daemon whose copy of #2 the test can move. */
export function daemon(overrides: Script = {}): { script: Script; server: { task: TaskDetail } } {
  const server = { task: DETAIL };
  const script = baselineScript(PAGE, {
    'core.capabilities': CAPABILITIES,
    'graph.query': graphResult('task:uuid-2', [], []),
    // By number or by uuid, as the daemon answers either.
    'task.get': (params: Record<string, unknown>) => {
      const id = Number(String(params['ref']).replace(/^\D+/, ''));
      return id === 2 ? server.task : taskDetail({ short_id: id, title: `Task ${id}` });
    },
    ...overrides,
  });
  return { script, server };
}

export function open(script: Script, hash = '#/tasks?sel=2'): Promise<Harness> {
  return openLive(script, hash, { pane: 'open' });
}

export function pane(): HTMLElement {
  return screen.getByRole('complementary', { name: 'Inspector' });
}

export const button = (name: string | RegExp) => within(pane()).getByRole('button', { name });
export const title = () => within(pane()).getByRole('heading', { level: 2 });
export const composer = (id = 2) => within(pane()).getByLabelText(`Add an annotation to #${id}`);
export const changed = (it: Harness, op = 'modify') =>
  it.transport.pushEvent({ op, entity: 'task', entity_id: 'uuid-2', short_id: 2, _rev: 8 });

export const calls = (it: Harness, method: string) =>
  it.transport.calls.filter((call) => call.method === method).map((call) => call.params);

const tick = () => act(async () => void (await new Promise((resolve) => setTimeout(resolve, 0))));

/** An answer the test lets go of when it wants to. */
export function held() {
  const waiting: ((value: unknown) => void)[] = [];
  return {
    waiting: () => waiting.length,
    answer: () => new Promise((resolve) => waiting.push(resolve)),
    release: async (value: unknown) => {
      await act(async () => waiting.shift()!(value));
      await tick();
    },
  };
}

/** The daemon comes back publishing only what `keep` lets through. */
export async function comeBackWith(it: Harness, keep: (method: string) => boolean): Promise<void> {
  const params = Object.fromEntries(Object.entries(EDIT_CAPABILITIES.params).filter(([method]) => keep(method)));
  it.transport.script['core.capabilities'] = {
    ...EDIT_CAPABILITIES,
    methods: [...EDIT_CAPABILITIES.methods, 'graph.query'].filter(keep),
    params: { ...params, 'graph.query': ['root', 'depth', 'relation_types'] },
  };
  await act(async () => void (await it.controller.start()));
  await waitFor(() => expect(it.controller.getState().status).toBe('live'));
  await tick();
}

/** Close the socket and keep the daemon away. */
export async function goOffline(it: Harness): Promise<void> {
  it.transport.script['core.capabilities'] = fails('internal', 'no daemon');
  await act(async () => {
    it.transport.pushClose('daemon stopped');
  });
  await waitFor(() => expect(it.controller.getState().status).not.toBe('live'));
}
