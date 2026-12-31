import type { ApiClient } from '../api/client';
import type { TaskListResult, TaskRow } from '../api/types';

/** task.list's own ceiling (MAX_TASK_LIST_LIMIT); more rows are more pages. */
export const TASK_PAGE = 10_000;

/** Every row that `ask` gives, page after page. `check` hears the total before the next page is read, and can throw. */
export async function readAllTasks(client: ApiClient, ask: { fields: string[]; filter?: string; sort?: string[] }, check?: (total: number) => void): Promise<TaskRow[]> {
  const rows: TaskRow[] = [];
  for (let offset = 0; ; ) {
    const page = await client.request<TaskListResult>('task.list', { ...ask, limit: TASK_PAGE, offset });
    check?.(page.total);
    rows.push(...page.tasks);
    if (page.next_offset === null || page.next_offset <= offset) return rows;
    offset = page.next_offset;
  }
}
