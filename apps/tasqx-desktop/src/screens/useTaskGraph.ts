import { useEffect, useState } from 'react';

import { useConnection } from '../api';
import type { ApiClient } from '../api/client';
import { toApiError } from '../api/envelope';
import type { ApiError } from '../api/envelope';
import { LINK_RELATIONS } from '../api/types';
import type { GraphQueryResult, TaskDetail } from '../api/types';

/** The one graph read the pane makes: this task, one step out, along what the pane lists. */
function neighbourQuery(task: TaskDetail): Record<string, unknown> {
  return { root: `task:${task.id}`, depth: 1, relation_types: ['depends_on', ...LINK_RELATIONS] };
}

type Answer = { graph: GraphQueryResult | null; error: ApiError | null };

/** The last answer per client, so a pane rebuilt while offline (an edit closed) still has its titles. */
const answered = new WeakMap<ApiClient, GraphQueryResult>();

/**
 * The graph's answer for this task, asked again each time the task itself is
 * read. The last answer stays while the next is out, while offline and after a
 * failure, which is said beside it.
 */
export function useTaskGraph(task: TaskDetail): Answer & { retry: () => void } {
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
