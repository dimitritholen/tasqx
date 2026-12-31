import type { ApiClient } from '../api/client';
import type { TaskListResult, TaskRow } from '../api/types';

/** task.list's own ceiling (MAX_TASK_LIST_LIMIT); more rows are more pages. */
export const TASK_PAGE = 10_000;

/** Whether the page after this one is this one again, or one before it. */
export const endless = ({ next_offset: next }: TaskListResult, offset: number): boolean => next !== null && next <= offset;

/** Every row that `ask` gives, page after page. `check` hears of each page before the next one is read, and can throw.
 * A page that names itself as the next one is the last. */
export async function readAllTasks(client: ApiClient, ask: { fields: string[]; filter?: string; sort?: string[] }, check?: (page: TaskListResult, offset: number) => void): Promise<TaskRow[]> {
  const rows: TaskRow[] = [];
  for (let offset = 0; ; ) {
    const page = await client.request<TaskListResult>('task.list', { ...ask, limit: TASK_PAGE, offset });
    check?.(page, offset);
    rows.push(...page.tasks);
    if (page.next_offset === null || endless(page, offset)) return rows;
    offset = page.next_offset;
  }
}
