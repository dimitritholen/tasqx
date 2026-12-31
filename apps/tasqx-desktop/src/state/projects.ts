import { refreshProjects } from '../api/baseline';
import type { ApiClient } from '../api/client';
import type { Project } from '../api/types';
import type { DashboardStore } from './store';

/** The projects in rotation. The store holds the archived ones too (#106), and only Projects shows those. */
export const liveProjects = (projects: Project[]): Project[] => projects.filter((project) => !project.archived);

export const defaultOf = (projects: Project[]): string | null => projects.find((project) => project.default)?.name ?? null;

export interface Written<T> {
  answer: T;
  /**
   * Whether the project still is what the write made of it: an answer that
   * comes late may be about what somebody else has changed since. Only the
   * newest list says so: false when that could not be read.
   */
  holds: (is: (project: Project, all: Project[]) => boolean) => boolean;
}

/**
 * One write to a project, by its name: the API has no other key for one, and
 * no two have the same. The list is read again after it, also after a
 * refusal, as that says that the list on screen is behind.
 */
export async function writeProject<T>(
  { client, store }: { client: ApiClient; store: DashboardStore },
  method: string,
  params: { name: string; description?: string },
  still?: () => void,
): Promise<Written<T>> {
  let answer: T;
  try {
    answer = await store.task.steps.send<T>(method, params, undefined, still);
  } catch (err) {
    void refreshProjects(client, store);
    throw err;
  }
  const all = await refreshProjects(client, store);
  return { answer, holds: (is) => all !== null && all.some((project) => project.name === params.name && is(project, all)) };
}
