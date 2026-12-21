import { ApiError, toApiError } from '../api/envelope';
import type { TaskDetail } from '../api/types';
import type { Neighbour } from '../state/neighbours';
import type { OpenTask } from '../state/openTask';

/** Whether both ends, as they are now, still say what the question said. */
function stillSays(row: Neighbour, open: TaskDetail, other: TaskDetail): boolean {
  if (other.short_id !== row.shortId || other.title !== row.title) return false;
  if (row.kind === 'blocks') return other.depends_on.includes(open.short_id);
  const waiting = open.unmet_blockers.some(({ short_id }) => short_id === other.short_id);
  return open.depends_on.includes(other.short_id) && row.says === (waiting ? 'blocked by' : 'was blocked by');
}

/**
 * The write that undoes a row. A link goes by its own id, and no other can
 * have it. A dependency has no id: both its ends are read again first, and
 * have to say what the question said. The daemon compares the revision of the
 * task it is stored on; that a blocker was renamed or finished does not move
 * that one, so what lands between this read and the write is not seen (D329).
 */
export async function removeRow(desk: OpenTask, task: TaskDetail, row: Neighbour): Promise<void> {
  if (row.kind === 'link') {
    await desk.write(task.id, 'link.remove', { id: row.linkId });
    return;
  }
  for (let refused = -1; ; ) {
    const [open, other] = await Promise.all([desk.refreshById(task.id), desk.refreshById(row.id!)]);
    if (!stillSays(row, open, other)) throw new ApiError('conflict', `#${row.shortId} changed since it was read`);
    const [owner, blocker] = row.kind === 'blocks' ? [other, open] : [open, other];
    const guard = { id: owner.id, rev: owner._rev, same: () => false };
    try {
      await desk.write(task.id, 'dependency.remove', { ref: owner.id, depends_on: blocker.id }, guard);
      return;
    } catch (err) {
      // Something moved it: worth another look, unless it is the same revision that is refused again.
      if (toApiError(err).code !== 'conflict' || owner._rev === refused) throw err;
      refused = owner._rev;
    }
  }
}
