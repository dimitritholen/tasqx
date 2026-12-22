import { DashboardStore } from '../state/store';
import { project } from '../test/scripted';
import { refreshProjects } from './baseline';
import type { ApiClient } from './client';

it('an older project list never lands on a newer one', async () => {
  const answers: ((names: string[]) => void)[] = [];
  const client = {
    request: () => new Promise((resolve) => answers.push((names) => resolve({ count: names.length, projects: names.map((name) => project(name)) }))),
  } as unknown as ApiClient;
  const store = new DashboardStore();
  const reads = [refreshProjects(client, store), refreshProjects(client, store)];
  answers[1]!(['alpha']);
  answers[0]!(['alpha', 'archived since']);
  await Promise.all(reads);
  expect(store.getState().projects.data.map(({ name }) => name)).toEqual(['alpha']);
});
