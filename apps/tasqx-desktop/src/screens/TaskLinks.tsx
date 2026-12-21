import { useEffect, useState } from 'react';

import { useConnection } from '../api';
import type { ApiClient } from '../api/client';
import type { ApiError } from '../api/envelope';
import type { GraphQueryResult, TaskDetail } from '../api/types';
import { neighbourQuery, neighbours } from '../state/neighbours';
import type { Neighbour } from '../state/neighbours';
import { useStore } from '../state/store';
import { Icon } from '../ui/icons';
import type { IconName } from '../ui/icons';
import { Button } from '../ui/primitives';
import { openGraphNode } from './GraphInspector';
import { AddField, ItemButton, PaneSection, Refusal, toError, useDisclosure, usePaneText, useWrites } from './paneWrites';
import { setSelection } from './route';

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
      (err: unknown) => current && setAnswer((was) => ({ ...was, error: toError(err) })),
    );
    return () => {
      current = false;
    };
  }, [asked, client, live, task]);
  return { ...answer, retry: () => setAsked((times) => times + 1) };
}

function LinkRow({ row, graph }: { row: Neighbour; graph: GraphQueryResult | null }) {
  const { store } = useStore();
  function open(): void {
    if (row.node !== null && graph !== null && row.node.type !== 'task') void openGraphNode(store, graph, row.node);
    else if (row.shortId !== null) setSelection(row.shortId);
  }
  return (
    <li className="pane-link" data-item>
      <button type="button" className="pane-link-open" title={row.title ?? undefined} onClick={open}>
        <Icon name={NODE_ICONS[row.node?.type ?? 'task'] ?? 'tasks'} size={14} />
        <span className="pane-link-title">
          {row.shortId !== null && <span className="mono muted">#{row.shortId}</span>} {row.title}
        </span>{' '}
        <span className="pane-kind">{row.says}</span>
      </button>
    </li>
  );
}

/** `#12` or `12` is a short id; anything else goes to the daemon as written. */
export function taskRef(text: string): number | string {
  const bare = text.replace(/^#/, '');
  return /^\d+$/.test(bare) ? Number(bare) : bare;
}

export function TaskLinks({ task }: { task: TaskDetail }) {
  const id = task.short_id;
  const { store } = useStore();
  const { offers, writable } = useWrites();
  const { graph, error, retry } = useTaskGraph(task);
  const [typed] = usePaneText(`${id}:blocker`);
  const adding = useDisclosure(typed !== '');
  const rows = neighbours(task, graph);
  const canAdd = offers('dependency.add');
  if (rows.length === 0 && error === null && !canAdd) return null;
  return (
    <PaneSection
      name="linked"
      label="Linked"
      count={rows.length === 0 ? undefined : rows.length}
      action={
        canAdd && (
          <ItemButton
            icon="plus"
            label="Add a blocker"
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
          {rows.map((row) => (
            <LinkRow key={row.key} row={row} graph={graph} />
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
      {adding.open && (
        <AddField
          task={id}
          kind="blocker"
          label="New blocker"
          placeholder="#12"
          autoFocus={adding.byHand}
          onEscape={adding.close}
          send={async (text) => void (await store.taskAction(id, 'dependency.add', { depends_on: taskRef(text) }))}
        />
      )}
    </PaneSection>
  );
}
