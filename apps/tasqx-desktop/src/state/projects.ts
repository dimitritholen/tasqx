import { refreshProjects } from '../api/baseline';
import type { ApiClient } from '../api/client';
import type { Project } from '../api/types';
import type { DashboardStore } from './store';

/** The projects in rotation. The store holds the archived ones too (#106), and only Projects shows those. */
export const liveProjects = (projects: Project[]): Project[] => projects.filter((project) => !project.archived);

/**
 * One write to a project, by its name: the API has no other key for one, and
 * no two have the same. The list is read again behind it, also after a
 * refusal, as that says that the list on screen is behind.
 */
export async function writeProject<T>(client: ApiClient, store: DashboardStore, method: string, params: Record<string, unknown>): Promise<T> {
  try {
    return await client.request<T>(method, params);
  } finally {
    void refreshProjects(client, store);
  }
}
