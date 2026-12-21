import { ApiError } from '../api/envelope';
import type { TaskDetail } from '../api/types';
import type { Neighbour } from '../state/neighbours';
import { guardOn } from '../state/openTask';
import type { OpenTask } from '../state/openTask';

/**
 * The write that undoes a row. A link goes by its own id, and no other can
 * have it. A dependency is stored on the task it blocks and guarded by that
 * one's revision: when that is the other end, it is read first, and has to be
 * the task the question named.
 */
export async function removeRow(desk: OpenTask, task: TaskDetail, row: Neighbour): Promise<void> {
  if (row.kind === 'link') {
    await desk.write(task.id, 'link.remove', { id: row.linkId });
    return;
  }
  const incoming = row.kind === 'blocks';
  const blocked = incoming ? await desk.read(row.id!) : task;
  const [title, blocker] = incoming ? [row.title, task] : [task.title, { id: row.id, short_id: row.shortId! }];
  const seen = (now: TaskDetail) => (now.title === title && now.depends_on.includes(blocker.short_id) ? 'as asked' : undefined);
  if (seen(blocked) === undefined) throw new ApiError('conflict', `#${blocked.short_id} changed since it was read`);
  await desk.write(task.id, 'dependency.remove', { ref: blocked.id, depends_on: blocker.id }, guardOn(blocked, seen));
}
