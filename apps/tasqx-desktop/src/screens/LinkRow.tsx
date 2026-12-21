import { toApiError } from '../api/envelope';
import type { GraphQueryResult, TaskDetail } from '../api/types';
import type { Neighbour } from '../state/neighbours';
import { useStore } from '../state/store';
import { Icon } from '../ui/icons';
import { openGraphNode } from './GraphInspector';
import { nodeIcon } from './linkKinds';
import { PaneAsk } from './PaneAsk';
import type { Ask } from './PaneAsk';
import { ItemButton } from './paneParts';
import { useWrites } from './paneWrites';
import { removeRow } from './removeLink';
import { setSelection } from './route';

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
      const shortId = await store.taskShortId(row.id);
      if (store.getState().route.sel === task.short_id) setSelection(shortId);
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
          send={() => removeRow(store.task, task, row)}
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
