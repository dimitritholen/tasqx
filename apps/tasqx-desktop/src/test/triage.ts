import { act, screen, waitFor, within } from '@testing-library/react';

import type { TaskDetail } from '../api/types';
import { baselineScript, live } from './harness';
import type { Harness } from './harness';
import { EDIT_CAPABILITIES, fails, graphResult, taskDetail, taskList, taskRow } from './scripted';
import type { Script } from './scripted';

/** What the inbox's tests share: a daemon that keeps proposals and settles them, and the screen open on it. */

export const CAPABILITIES = {
  ...EDIT_CAPABILITIES,
  methods: [...EDIT_CAPABILITIES.methods, 'task.triage', 'task.triage_list', 'graph.query'],
  params: {
    ...EDIT_CAPABILITIES.params,
    'event.list': ['limit', 'ref', 'entity', 'from', 'ops', 'statuses'],
    'task.triage': ['ref', 'action', 'reason', 'of', 'expected_rev', 'actor', 'force_claim'],
    'task.triage_list': ['limit', 'offset'],
    'graph.query': ['root', 'depth', 'relation_types'],
  },
};

type Params = Record<string, unknown>;

export class Desk {
  readonly tasks = new Map<number, TaskDetail>();
  readonly events: { op: string; id: string; payload: Record<string, unknown> }[] = [];

  constructor(titles: string[]) {
    titles.forEach((title, at) => this.file(at + 10, title));
    this.tasks.set(4, taskDetail({ short_id: 4, title: 'Add a dark theme' }));
  }

  file(shortId: number, title: string): void {
    this.tasks.set(shortId, taskDetail({ short_id: shortId, title, status: 'triage', _rev: 3 }));
  }

  get(ref: unknown): TaskDetail | undefined {
    return [...this.tasks.values()].find((task) => task.id === ref || task.short_id === Number(ref));
  }

  change(shortId: number, patch: Partial<TaskDetail>): void {
    const task = this.tasks.get(shortId)!;
    this.tasks.set(shortId, { ...task, ...patch, _rev: task._rev + 1 });
  }

  /** Settle a proposal the way `task.triage` does, here or in another window. */
  settle(shortId: number, action: string): void {
    this.change(shortId, { status: action === 'accept' ? 'pending' : 'cancelled' });
    const op = action === 'decline' ? 'cancel' : action;
    this.events.unshift({ op, id: this.tasks.get(shortId)!.id, payload: { from: 'triage' } });
  }

  list = (): unknown => {
    const tasks = [...this.tasks.values()]
      .filter(({ status }) => status === 'triage')
      .map(({ short_id, title, created }) => ({
        short_id,
        title,
        created,
        client: short_id === 10 ? 'claude-code' : null,
        discovered_from: short_id === 10 ? { short_id: 4, title: 'Add a dark theme' } : null,
      }));
    return { tasks, total: tasks.length, next_offset: null };
  };

  triage = (params: Params): unknown => {
    const task = this.get(params['ref'])!;
    if (params['expected_rev'] !== task._rev) return fails('conflict', `#${task.short_id} is at rev ${task._rev}`);
    if (task.status !== 'triage') return fails('conflict', `#${task.short_id} is ${task.status}, not in triage`);
    this.settle(task.short_id, String(params['action']));
    return { short_id: task.short_id, unblocked: [] };
  };

  script(overrides: Script = {}): Script {
    return baselineScript(taskList([taskRow({ short_id: 4 })]), {
      'core.capabilities': CAPABILITIES,
      'graph.query': graphResult('task:uuid-10', [], []),
      'task.get': (params: Params) => this.get(params['ref']) ?? fails('not_found', `no task ${String(params['ref'])}`),
      'task.triage_list': this.list,
      'task.triage': this.triage,
      'event.list': (params: Params) => {
        const events = this.events.filter(({ id }) => id === params['ref']).map(({ op, payload }) => ({ op, payload }));
        return { count: events.length, events };
      },
      ...overrides,
    });
  }
}

export const openInbox = (desk: Desk, overrides: Script = {}, hash = '#/triage'): Promise<Harness> => live(desk.script(overrides), hash);

export const grid = () => screen.getByRole('grid', { name: 'Proposals' });
export const row = (title: string) => within(grid()).getByText(title).closest<HTMLElement>('[role="row"]')!;
export const pane = () => screen.getByRole('complementary', { name: 'Inspector' });
export const heading = (name: string) => within(pane()).findByRole('heading', { level: 2, name });

/** Select a proposal by its row, and wait until the pane has it. */
export async function select(it: Harness, title: string): Promise<void> {
  await screen.findByText(title);
  await it.user.click(row(title));
  await heading(title);
  act(() => row(title).focus());
}

export const decisions = (it: Harness) => it.transport.calls.filter(({ method }) => method === 'task.triage').map(({ params }) => params);

/** Another window did `op` to a proposal. */
export async function elsewhere(it: Harness, shortId: number, op: string): Promise<void> {
  act(() => it.transport.pushEvent({ op, entity: 'task', entity_id: `uuid-${shortId}`, short_id: shortId, _rev: 9 }));
  await waitFor(() => expect(it.transport.calls.length).toBeGreaterThan(0));
}
