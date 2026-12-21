import { useEffect, useState } from 'react';

import { useConnection } from '../api';
import type { ApiClient } from '../api/client';
import { ApiError, toApiError } from '../api/envelope';
import type { GraphQueryResult, TaskDetail } from '../api/types';
import { neighbourQuery, neighbours } from '../state/neighbours';
import type { Neighbour } from '../state/neighbours';
import { guardOn } from '../state/openTask';
import type { OpenTask } from '../state/openTask';
import { useStore } from '../state/store';
import { Icon } from '../ui/icons';
import type { IconName } from '../ui/icons';
import { Button } from '../ui/primitives';
import { openGraphNode } from './GraphInspector';
import { PaneAsk, useAsk } from './PaneAsk';
import type { Ask } from './PaneAsk';
import { usePaneText } from './PaneField';
import { ItemButton, PaneSection, Refusal, tellApart, useDisclosure, useWrites } from './paneWrites';
import { setSelection } from './route';
import { TaskLinkForm } from './TaskLinkForm';

/** What the task is tied to: blockers both ways, and its stored links (D329). */

const NODE_ICONS: Record<string, IconName> = { task: 'tasks', memory: 'memory', annotation: 'notes', project: 'projects' };

type Answer = { graph: GraphQueryResult | null; error: ApiError | null };

/** The last answer per client, so a pane rebuilt while offline (an edit closed) still has its titles. */
const answered = new WeakMap<ApiClient, GraphQueryResult>();

/**
 * The graph's answer for this task, asked again each time the task itself is
 * read. The last answer stays while the next is out, while offline and after a
 * failure, which is said beside it.
 */
function useTaskGraph(task: TaskDetail): Answer & { retry: () => void } {
  const { client, state } = useConnection();
  const [answer, setAnswer] = useState<Answer>(() => {
    const last = answered.get(client) ?? null;
    return { graph: last?.root === `task:${task.id}` ? last : null, error: null };
  });
  const [asked, setAsked] = useState(0);
  const live = state.status === 'live';
  useEffect(() => {
    if (!live || !client.supports('graph.query')) return;
    let current = true;
    client.request<GraphQueryResult>('graph.query', neighbourQuery(task)).then(
      (graph) => {
        if (!current) return;
        answered.set(client, graph);
        setAnswer({ graph, error: null });
      },
      (err: unknown) => current && setAnswer((was) => ({ ...was, error: toApiError(err) })),
    );
    return () => {
      current = false;
    };
  }, [asked, client, live, task]);
  return { ...answer, retry: () => setAsked((times) => times + 1) };
}

/**
 * The write that undoes a row. A link goes by its own id, and no other can
 * have it. A dependency is stored on the task it blocks and guarded by that
 * one's revision: when that is the other end, it is read first, and has to be
 * the task the question named.
 */
async function removeRow(desk: OpenTask, task: TaskDetail, row: Neighbour): Promise<void> {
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

function LinkRow({ task, row, extra, graph, ask }: { task: TaskDetail; row: Neighbour; extra: string; graph: GraphQueryResult | null; ask: Ask }) {
  const { store } = useStore();
  const { offers, writable } = useWrites();
  const method = row.kind === 'link' ? 'link.remove' : 'dependency.remove';
  const what = row.kind === 'link' ? 'link' : 'dependency';
  const name = [row.shortId === null ? null : `#${row.shortId}`, row.title].filter((part) => part !== null).join(' ');
  function open(): void {
    if (row.node !== null && graph !== null && row.node.type !== 'task') void openGraphNode(store, graph, row.node);
    else if (row.shortId !== null) setSelection(row.shortId);
  }
  return (
    <li className="pane-link" data-item>
      <button type="button" className="pane-link-open" aria-label={extra === '' ? undefined : `${name} ${row.says}${extra}`} onClick={open}>
        <Icon name={NODE_ICONS[row.node?.type ?? 'task'] ?? 'tasks'} size={14} />
        <span className="pane-link-title">
          {row.shortId !== null && <span className="mono muted">#{row.shortId}</span>} {row.title}
        </span>{' '}
        <span className="pane-kind">{row.says}</span>
      </button>
      {/* Known by its number alone, it could be another task by the time the write lands. */}
      {offers(method) && (row.kind === 'link' || row.id !== null) && (
        <ItemButton
          icon="trash"
          label={`Remove ${what}: ${row.says} ${name}${extra}`}
          danger
          disabled={!writable}
          onClick={() => ask.ask(row.key, `That ${what}`)}
        />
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

export function TaskLinks({ task }: { task: TaskDetail }) {
  const { offers, writable } = useWrites();
  const { graph, error, retry } = useTaskGraph(task);
  const [typed] = usePaneText(task, 'link');
  const adding = useDisclosure(typed !== '');
  const rows = neighbours(task, graph);
  // A graph that was cut short does not say that a link it leaves out is gone.
  const ask = useAsk(task.id, 'link', (key) => !rows.some((row) => row.key === key) && !(graph?.truncated === true && key.startsWith('link:')));
  const extras = tellApart(rows.map(({ says, title, shortId, key }) => ({ body: `${says} ${shortId ?? ''} ${title ?? ''}`, detail: key.slice(-8) })));
  const canAdd = offers('dependency.add') || offers('link.add');
  if (rows.length === 0 && error === null && !canAdd && ask.said === null && !adding.open) return null;
  return (
    <PaneSection
      name="linked"
      label="Linked"
      count={rows.length === 0 ? undefined : rows.length}
      said={ask.said}
      action={
        canAdd && (
          <ItemButton
            icon="plus"
            label="Add a blocker or link"
            opens="link"
            buttonRef={adding.opener}
            expanded={adding.open}
            disabled={!writable}
            onClick={adding.toggle}
          />
        )
      }
    >
      {rows.length > 0 && (
        <ul className="pane-list">
          {rows.map((row, at) => (
            <LinkRow key={row.key} task={task} row={row} extra={extras[at]!} graph={graph} ask={ask} />
          ))}
        </ul>
      )}
      {graph?.truncated === true && <p className="pane-hint">There are more than the {rows.length} shown here; the Graph screen has the rest.</p>}
      {error !== null && (
        <Refusal error={error}>
          <p>Titles and links could not be read.</p>
          <div className="edit-buttons">
            <Button size="sm" disabled={!writable} onClick={retry}>
              Retry
            </Button>
          </div>
        </Refusal>
      )}
      {adding.open && <TaskLinkForm task={task} autoFocus={adding.byHand} onEscape={adding.close} say={ask.say} />}
    </PaneSection>
  );
}
