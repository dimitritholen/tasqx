import { screen } from '@testing-library/react';

import { baselineScript } from './harness';
import {
  EDIT_CAPABILITIES,
  GRAPH_CAPABILITIES,
  graphEdge,
  graphNode,
  graphResult,
  memoryDoc,
  memoryListRow,
  MEMORY_FILES_CAPABILITIES,
  NOTE_CAPABILITIES,
  noteList,
  noteRow,
  PROJECT_CAPABILITIES,
  project,
  taskDetail,
  taskList,
  taskRow,
} from './scripted';
import type { Script } from './scripted';

/** A daemon that offers all the app can ask for, with one thing to act on for every screen (#127). */

const SETS = [EDIT_CAPABILITIES, GRAPH_CAPABILITIES, MEMORY_FILES_CAPABILITIES, NOTE_CAPABILITIES, PROJECT_CAPABILITIES];

const CAPABILITIES = {
  ...EDIT_CAPABILITIES,
  methods: [...new Set([...SETS.flatMap(({ methods }) => methods), 'task.triage', 'task.triage_list'])],
  params: {
    ...Object.assign({}, ...SETS.map(({ params }) => params)),
    'event.list': ['limit', 'ref', 'entity', 'from', 'ops', 'statuses'],
    'task.triage': ['ref', 'action', 'reason', 'of', 'expected_rev'],
    'task.triage_list': ['limit', 'offset'],
  } as Record<string, string[]>,
};

const TASK = 'task:uuid-2';
const DOC = 'memory:d1';
const FILED = '2026-09-19T08:00:00.000Z';

export function everything(overrides: Script = {}): Script {
  const task = taskDetail({
    short_id: 2,
    title: 'Ship the pricing page',
    tags: ['web'],
    annotations: [{ id: 'a1', body: 'From the owner.', created: FILED }],
    annotations_total: 1,
    checks: [{ id: 'c1', body: 'Prices match', state: 'open', evidence: null, position: 1, created: FILED, modified: FILED }],
  });
  const proposal = taskDetail({ short_id: 5, title: 'Add a dark theme', status: 'triage' });
  return baselineScript(taskList([taskRow({ short_id: 2, title: task.title })]), {
    'core.capabilities': CAPABILITIES,
    'project.list': { count: 1, store_empty: false, projects: [project('website')] },
    'task.get': ({ ref }: Record<string, unknown>) => (String(ref).includes('5') ? proposal : task),
    'task.triage_list': { total: 1, count: 1, next_offset: null, tasks: [{ short_id: 5, title: proposal.title, client: null, discovered_from: null, created: FILED }] },
    'memory.list': { count: 1, total: 1, next_offset: null, docs: [memoryListRow({ id: 'd1', title: 'Runbook' })] },
    'memory.get': memoryDoc({ id: 'd1', title: 'Runbook', origin_path: 'C:/notes/runbook.md' }),
    'link.list': { count: 0, total: 0, next_offset: null, links: [] },
    'note.list': noteList([noteRow({ short_id: 1, body: 'Buy a keyboard' })]),
    'graph.query': graphResult(TASK, [graphNode(TASK, { label: 'Ship the pricing page' }), graphNode(DOC, { type: 'memory', label: 'Runbook' })], [
      graphEdge(TASK, DOC, { kind: 'inferred', relation: 'search_match', confidence: 0.75 }),
    ]),
    ...overrides,
  });
}

/** The screens that show something they read. */
export const SCREENS = ['dashboard', 'tasks', 'triage', 'projects', 'memory', 'notes', 'graph', 'charts', 'reports'] as const;
/** What says that a screen has read what it shows. */
export const LOADED: Record<(typeof SCREENS)[number], () => Promise<unknown>> = {
  dashboard: () => screen.findByText('newest first'),
  tasks: () => screen.findByRole('row', { name: /Ship the pricing page/ }),
  triage: () => screen.findByRole('row', { name: /Add a dark theme/ }),
  projects: () => screen.findByText(/open ·/),
  memory: () => screen.findByText('Runbook'),
  notes: () => screen.findByText('Buy a keyboard'),
  graph: () => screen.findByRole('grid', { name: 'Graph nodes' }),
  charts: () => screen.findAllByText(/^No open|^One day/),
  reports: () => screen.findByRole('table', { name: 'Report' }),
};
