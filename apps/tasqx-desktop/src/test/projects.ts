import { act, screen, waitFor, within } from '@testing-library/react';

import type { Project } from '../api/types';
import { REFRESH_DEBOUNCE_MS } from '../state/debounce';
import { baselineScript, live, SUMMARY } from './harness';
import type { Harness } from './harness';
import { PROJECT_CAPABILITIES, project, taskList } from './scripted';
import type { Script } from './scripted';

/** A daemon with projects that its writes change, for the tests of the Projects screen (#106). */
export interface ProjectDaemon {
  projects: Project[];
  open: Record<string, { count: number; overdue: number }>;
}

export const daemonOf = (...projects: Project[]): ProjectDaemon => ({ projects, open: {} });

export const three = (): ProjectDaemon => ({
  projects: [project('alpha', { default: true, description: 'The first' }), project('beta'), project('old', { archived: true })],
  open: { alpha: { count: 3, overdue: 1 }, old: { count: 2, overdue: 0 } },
});

type Params = Record<string, unknown>;

function change(daemon: ProjectDaemon, name: unknown, patch: Partial<Project>): void {
  daemon.projects = daemon.projects.map((each) => (each.name === name ? { ...each, ...patch } : each));
}

function writes(daemon: ProjectDaemon): Script {
  const openOf = (name: unknown) => daemon.open[String(name)] ?? { count: 0, overdue: 0 };
  const current = () => daemon.projects.find((each) => each.default)?.name ?? null;
  return {
    'project.create': ({ name, description = null }: Params) => {
      const claimed = current() === null;
      daemon.projects = [...daemon.projects, project(String(name), { description: description as string | null, default: claimed })];
      return { id: `project-${String(name)}`, name, default: claimed, current_default: current() };
    },
    'project.use': ({ name }: Params) => {
      const previous = current();
      change(daemon, previous, { default: false });
      change(daemon, name, { default: true });
      return { name, default: true, previous };
    },
    'project.archive': ({ name }: Params) => {
      const cleared = current() === name;
      change(daemon, name, { archived: true, default: false });
      return { name, archived: true, default_cleared: cleared, open_tasks: openOf(name).count, open_overdue: openOf(name).overdue };
    },
    'project.unarchive': ({ name }: Params) => {
      change(daemon, name, { archived: false });
      return { name, archived: false, open_tasks: openOf(name).count };
    },
  };
}

/** The app on Projects, over `daemon`; `script` overrides any answer. */
export function onProjects(daemon: ProjectDaemon, script: Script = {}): Promise<Harness> {
  const all: Script = {
    'core.capabilities': PROJECT_CAPABILITIES,
    'project.list': (params: Params) => {
      const projects = daemon.projects.filter((each) => params['include_archived'] === true || !each.archived);
      return { count: projects.length, store_empty: false, projects };
    },
    'report.summary': (params: Params) => {
      if (params['group_by'] !== 'project') return SUMMARY;
      const groups = Object.entries(daemon.open).map(([name, { count, overdue }]) => ({ project: name, count, overdue }));
      return { ...SUMMARY, groups: params['filter'] === 'status:done' ? [] : groups };
    },
    ...writes(daemon),
    ...script,
  };
  return live(baselineScript(taskList([]), all), '#/projects');
}

export const row = (name: string) => screen.queryByRole('button', { name: new RegExp(`^${name}`) });
export const button = (name: string | RegExp) => screen.getByRole('button', { name });
export const showArchived = () => screen.getByRole('checkbox', { name: /^Show archived/ });
export const sentTo = (it: Harness, method: string) => it.transport.calls.filter((call) => call.method === method).map((call) => call.params);

/** An event of a project, and the time its read needs. */
export async function elsewhere(it: Harness, op: string): Promise<void> {
  await act(async () => {
    it.transport.pushEvent({ entity: 'project', op, entity_id: 'project-x', short_id: null, _rev: null });
    await new Promise((resolve) => setTimeout(resolve, REFRESH_DEBOUNCE_MS + 100));
  });
}

/** An answer that waits until it is let go. */
export function held<T>(answer: T): { reply: () => Promise<T>; release: () => Promise<void> } {
  let let_go = (): void => {};
  const wait = new Promise<void>((done) => (let_go = done));
  return { reply: () => wait.then(() => answer), release: () => act(async () => let_go()) };
}

export const question = (name: string) => screen.getByRole('group', { name: `Archive ${name}` });

/** The answer that the question about `name` waits with until it knows what it says. */
export async function confirm(it: Harness, name: string): Promise<void> {
  const archive = within(question(name)).getByRole('button', { name: 'Archive' });
  await waitFor(() => expect(archive).toBeEnabled());
  await it.user.click(archive);
}
