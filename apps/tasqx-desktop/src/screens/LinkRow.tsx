import { ApiError, toApiError } from '../api/envelope';
import type { GraphQueryResult, TaskDetail } from '../api/types';
import type { Neighbour } from '../state/neighbours';
import type { OpenTask } from '../state/openTask';
import { useStore } from '../state/store';
import { Icon } from '../ui/icons';
import { openGraphNode } from './GraphInspector';
import { nodeIcon } from './linkKinds';
import { PaneAsk } from './PaneAsk';
import type { Ask, Still } from './PaneAsk';
import { ItemButton } from './paneParts';
import { useWrites } from './paneWrites';
import { selectFound, setSelection } from './route';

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
async function removeRow(desk: OpenTask, task: TaskDetail, row: Neighbour, still: Still): Promise<void> {
  if (row.kind === 'link') {
    await desk.write(task.id, 'link.remove', { id: row.linkId }, { still });
    return;
  }
  for (let refused = -1; ; ) {
    const [open, other] = await Promise.all([desk.refreshById(task.id), desk.refreshById(row.id!)]);
    if (!stillSays(row, open, other)) throw new ApiError('conflict', `#${row.shortId} changed since it was read`);
    const [owner, blocker] = row.kind === 'blocks' ? [other, open] : [open, other];
    const guard = { id: owner.id, rev: owner._rev, same: () => false, still };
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

/** One thing the task is tied to: opened, or taken off after a question (#114). */
export function LinkRow({ task, row, extra, graph, ask }: { task: TaskDetail; row: Neighbour; extra: string; graph: GraphQueryResult | null; ask: Ask }) {
  const { store } = useStore();
  const { offers, writable } = useWrites();
  const method = row.kind === 'link' ? 'link.remove' : 'dependency.remove';
  const what = row.kind === 'link' ? 'link' : 'dependency';
  const name = [row.shortId === null ? null : `#${row.shortId}`, row.title].filter((part) => part !== null).join(' ');
  /** By its uuid: the number on this row may be another task's by now. */
  async function open(): Promise<void> {
    if (row.node !== null && graph !== null && row.node.type !== 'task') return openGraphNode(store, graph, row.node);
    if (row.id === null) return void (row.shortId !== null && setSelection(row.shortId));
    try {
      const found = await store.task.find(row.id);
      if (store.getState().route.sel === task.short_id) selectFound(store, found);
    } catch (err) {
      ask.say(toApiError(err).code === 'not_found' ? `${name} is gone.` : `${name} could not be opened.`);
    }
  }
  return (
    <li className="pane-link" data-item>
      <button type="button" className="pane-link-open" aria-label={extra === '' ? undefined : `${name} ${row.says}${extra}`} onClick={() => void open()}>
        <Icon name={nodeIcon(row.node?.type ?? 'task')} size={14} />
        <span className="pane-link-title">
          {row.shortId !== null && <span className="mono muted">#{row.shortId}</span>} {row.title}
        </span>{' '}
        <span className="pane-kind">{row.says}</span>
      </button>
      {/* Known by its number alone, it could be another task by the time the write lands. */}
      {offers(method) && (row.kind === 'link' || row.id !== null) && (
        <span className="item-acts">
          <ItemButton
            icon="trash"
            label={`Remove ${what}: ${row.says} ${name}${extra}`}
            danger
            disabled={!writable}
            onClick={(event) => ask.ask(row.key, `That ${what}`, event)}
          />
        </span>
      )}
      {ask.key === row.key && (
        <PaneAsk
          ask={ask}
          label={`Remove ${what}: ${row.says} ${name}${extra}`}
          subject={JSON.stringify([row.says, name])}
          method={method}
          verb={`Remove ${what}`}
          done={`Removed the ${what}.`}
          send={(still) => removeRow(store.task, task, row, still)}
        >
          <p>
            Remove this {what}?{' '}
            <strong>
              #{task.short_id} {row.says} {name}.
            </strong>{' '}
            {row.kind === 'link' ? 'Both ends stay; undo does not bring the link back.' : 'Both tasks stay.'}
          </p>
        </PaneAsk>
      )}
    </li>
  );
}
