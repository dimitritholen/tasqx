import { act } from '@testing-library/react';

import type { Capabilities } from '../api/envelope';
import { connected } from '../test/connected';
import { GRAPH_CAPABILITIES, graphEdge, graphNode, graphResult, memoryDoc, NOTE_CAPABILITIES, noteRow, PROJECT_CAPABILITIES, MEMORY_FILES_CAPABILITIES } from '../test/scripted';
import { DEFAULT_GRAPH_REQUEST } from './graph';
import { writeProject } from './projects';
import type { DashboardStore } from './store';

/** Every change that makes a step waits for the undo pressed before it, or that undo would stop at it (D395). */

const all = [GRAPH_CAPABILITIES, NOTE_CAPABILITIES, PROJECT_CAPABILITIES, MEMORY_FILES_CAPABILITIES];
const CAPABILITIES: Capabilities = {
  ...GRAPH_CAPABILITIES,
  methods: [...all.flatMap(({ methods }) => methods), 'event.revert', 'event.redo'],
  params: Object.assign({ 'event.revert': ['step'] }, ...all.map(({ params }) => params)),
};
const NOTE = noteRow({ short_id: 1 });
const EDGE = graphEdge('project:p', 'project:q', { id: 'e1', kind: 'inferred' });

type Send = (store: DashboardStore, client: Awaited<ReturnType<typeof connected>>['client']) => Promise<unknown>;
it.each<[string, Send]>([
  ['annotation.remove', (store) => store.openMemory.removeAnnotation('t1', 'a1')],
  ['memory.add', (store) => store.openMemory.add({ title: 'x', body: 'y', source: '', project: '', standing: false } as never)],
  ['memory.update', (store) => store.openMemory.change('d1', 1, { title: 'x' })],
  ['memory.remove', (store) => store.openMemory.remove('d1')],
  ['note.add', (store) => store.addNote('x')],
  ['note.update', (store) => store.setNoteStatus(NOTE, 'archived')],
  ['note.promote', (store) => store.promoteNote(NOTE, 'task')],
  ['note.remove', (store) => store.removeNote(NOTE)],
  ['project.create', (store, client) => writeProject({ client, store }, 'project.create', { name: 'p' })],
  ['link.add', async (store) => {
    await store.graph.load({ ...DEFAULT_GRAPH_REQUEST, root: 'project:p' });
    await store.graph.promote('e1', 'references');
  }],
])('%s waits for the undo that is out', async (method, send) => {
  let answer: (value: unknown) => void = () => undefined;
  const undone = { step: 4, changes: [{ short_id: 9, title: 'Other', reverted: { op: 'done' }, restored: {} }] };
  const { transport, store, client } = await connected({
    'core.capabilities': CAPABILITIES,
    'event.revert': () => new Promise((resolve) => (answer = resolve)),
    'graph.query': graphResult('project:p', [graphNode('project:p'), graphNode('project:q')], [EDGE]),
    'note.list': { count: 0, total: 0, next_offset: null, notes: [] },
    'memory.get': memoryDoc({ id: 'd1' }),
    [method]: { id: 'l1', note: NOTE },
  });
  void store.task.steps.undo();
  const sent = send(store, client).catch(() => undefined);
  await act(async () => void (await new Promise((done) => setTimeout(done, 20))));
  expect(transport.countOf(method)).toBe(0);
  answer(undone);
  await sent;
  expect(transport.countOf(method)).toBe(1);
});
