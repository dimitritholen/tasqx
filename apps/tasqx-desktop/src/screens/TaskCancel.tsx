import type { TaskDetail } from '../api/types';
import { guardOn } from '../state/guard';
import { otherHolder } from '../state/stalled';
import { useStore } from '../state/store';
import { useWrites } from './paneWrites';
import { PaneAsk, useAsk } from './PaneAsk';
import type { Ask } from './PaneAsk';
import { Quote } from './Quote';

/** Cancelling a task from the pane (#109), and what a closed one is. */

export function isClosed(task: TaskDetail): boolean {
  return task.status === 'done' || task.status === 'cancelled';
}

const NAMES_SHOWN = 3;

/** `#4, #9 and 2 more` */
function shortIds(ids: number[]): string {
  const shown = ids.slice(0, NAMES_SHOWN).map((id) => `#${id}`);
  const rest = ids.length - shown.length;
  if (rest > 0) return `${shown.join(', ')} and ${rest} more`;
  return shown.length < 2 ? shown.join('') : `${shown.slice(0, -1).join(', ')} and ${shown.at(-1)!}`;
}

/** What the question shows, whether it runs included (D368): if any of it changes, it is asked again. */
const seen = (task: TaskDetail) =>
  JSON.stringify([task.title, task.status, task.active_since, task.blocks, task.recurrence, task.claimed_by ?? null]);

export function useCancelAsk(task: TaskDetail): Ask {
  return useAsk(
    task.id,
    'cancel',
    () => isClosed(task),
    (label, unanswered) => (unanswered ? `${label} is gone.` : `${label} is ${task.status} already; it was not cancelled from here.`),
  );
}

/** What cancelling does to this task, so the yes is to that and nothing more (#109). */
export function CancelAsk({ task, ask }: { task: TaskDetail; ask: Ask }) {
  const { store } = useStore();
  const { can } = useWrites();
  const id = task.short_id;
  const holder = otherHolder(task);
  // The question names the holder, so its yes goes past that claim and past no other (D376).
  const over = holder !== null && can('task.cancel', 'force_claim') && can('task.cancel', 'expected_rev') ? { force_claim: true } : {};
  return (
    <PaneAsk
      ask={ask}
      label={`Cancel #${id}`}
      subject={seen(task)}
      method="task.cancel"
      verb="Cancel task"
      keepLabel="Keep it open"
      done={`Cancelled #${id}.`}
      send={async (still) => {
        const { unblocked = [] } = await store.task.write<{ unblocked?: number[] }>(
          task.id,
          'task.cancel',
          { ref: task.id, ...over },
          guardOn(task, seen, still),
        );
        return unblocked.length === 0 ? `Cancelled #${id}.` : `Cancelled #${id}. No longer blocked: ${shortIds(unblocked)}.`;
      }}
    >
      <p>
        {holder !== null && `${holder} is working on this task. `}
        Cancel <strong>#{id}</strong>
        {holder === null ? '?' : ' anyway?'} It leaves the working list and keeps everything on it; Reopen brings it back.
      </p>
      {/* A title can be a paragraph: it scrolls, so that the answers stay in reach. */}
      <Quote text={task.title} />
      {task.active_since !== null && <p>It is running: the clock stops and its time is kept.</p>}
      {task.blocks.length > 0 && <p>It stops blocking {shortIds(task.blocks)}.</p>}
      {task.recurrence !== null && <p>It repeats, and no next one is made.</p>}
    </PaneAsk>
  );
}
