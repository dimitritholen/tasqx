import { act, waitFor, within } from '@testing-library/react';

import { nativeWindow, noNativeWindow, listed, question as closeQuestion } from '../test/closing';
import { baselineScript, live } from '../test/harness';
import type { Harness } from '../test/harness';
import { button, calls, check, daemon, DETAIL, held, note, open, pane } from '../test/pane';
import { button as projectButton, onProjects, question, row, three } from '../test/projects';
import { EDIT_CAPABILITIES, graphEdge, graphNode, graphResult, PROJECT_CAPABILITIES, ScriptedStep, taskDetail, taskList } from '../test/scripted';
import type { Script } from '../test/scripted';

/** What becomes of a yes, and of a close of the window, while an undo is out or waits (D395). */

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: vi.fn() }));

type Capabilities = typeof EDIT_CAPABILITIES;
const undoing = (base: Capabilities): Capabilities => ({
  ...base,
  methods: [...base.methods, 'event.revert', 'event.redo', 'event.steps', 'graph.query'],
  params: { ...base.params, 'event.revert': ['step'], 'event.redo': [], 'event.steps': ['limit'], 'graph.query': ['root', 'depth', 'relation_types'] },
});
const UNDONE = { step: 4, changes: [{ short_id: 9, title: 'Other', reverted: { op: 'done' }, restored: {} }] };

const ROOT = 'task:uuid-2';
const NODES = [graphNode(ROOT, { short_id: 2 }), graphNode('task:uuid-5', { short_id: 5, label: 'Set the prices' }), graphNode('memory:d1', { label: 'The decision' })];
const LINK = graphEdge(ROOT, 'memory:d1', { id: 'link:l1', relation: 'references', source: 'links' });
const FULL = {
  ...DETAIL,
  tags: ['web'],
  annotations: [note('n1', 'first finding')],
  annotations_total: 1,
  checks: [check('c1', 'docs updated')],
  depends_on: [5],
  unmet_blockers: [{ short_id: 5, title: 'Set the prices' }],
} as typeof DETAIL;

/** #2 with one of everything on it, over `script`. */
async function opened(overrides: Script): Promise<Harness> {
  const { script, server } = daemon({ 'core.capabilities': undoing(EDIT_CAPABILITIES), 'graph.query': graphResult(ROOT, NODES, [LINK]), ...overrides });
  server.task = FULL;
  const read = script['task.get'] as (params: Record<string, unknown>) => unknown;
  script['task.get'] = (params: Record<string, unknown>) => (params['ref'] === 'uuid-5' ? taskDetail({ short_id: 5, title: 'Set the prices' }) : read(params));
  return open(script);
}

/** Press Ctrl+Z on a daemon that takes its time. */
const pressUndo = (it: Harness) => act(async () => void it.store.task.steps.undo());

it.each([
  ['annotation.remove', /^Remove annotation: /, 'Remove annotation', 'Keep'],
  ['check.remove', /^Remove check: /, 'Remove check', 'Keep'],
  ['dependency.remove', /^Remove dependency/, 'Remove dependency', 'Keep'],
  ['link.remove', /^Remove link/, 'Remove link', 'Keep'],
  ['tag.remove', /^Remove tag /, 'Remove tag', 'Keep'],
])('a yes to %s that waits for an undo is taken back with Keep', async (method, asks, yes, keep) => {
  const undo = held();
  const it = await opened({ 'event.revert': undo.answer, [method]: { short_id: 2 } });
  const opener = await within(pane()).findByRole('button', { name: asks });
  await pressUndo(it);
  await it.user.click(opener);
  await it.user.click(button(yes));
  await it.user.click(button(keep));
  await undo.release(UNDONE);
  expect(calls(it, method)).toEqual([]);
});

it('a yes to the archive of a project that waits for an undo is taken back with Keep', async () => {
  const undo = held();
  const it = await onProjects(three(), { 'core.capabilities': undoing(PROJECT_CAPABILITIES as Capabilities), 'event.revert': undo.answer });
  await waitFor(() => expect(row('alpha')).toHaveTextContent('3 open'));
  await pressUndo(it);
  await it.user.click(projectButton('Archive alpha'));
  await it.user.click(within(question('alpha')).getByRole('button', { name: 'Archive' }));
  await act(async () => void (await new Promise((done) => setTimeout(done, 20))));
  await it.user.click(within(question('alpha')).getByRole('button', { name: 'Keep' }));
  await undo.release(UNDONE);
  expect(it.transport.countOf('project.archive')).toBe(0);
});

describe('closing the window', () => {
  let native: ReturnType<typeof nativeWindow>;
  beforeEach(() => void (native = nativeWindow()));
  afterEach(noNativeWindow);
  const SENDING = 'Still being sent, so it may or may not be saved';

  it('asks about an undo that waits, and once about one that is sent', async () => {
    const [read, undo] = [held(), held()];
    const it = await opened({ 'task.done': new ScriptedStep(4, { short_id: 2, title: 'x' }), 'event.revert': undo.answer });
    it.transport.script['task.get'] = read.answer;
    await it.user.click(button('Done'));
    await waitFor(() => expect(read.waiting()).toBe(1));
    await pressUndo(it);
    expect(it.transport.countOf('event.revert')).toBe(0);
    expect(await native.close()).toBe(false);
    expect(listed(SENDING)).toEqual(['an undo or redo']);
    await read.release(FULL);
    await waitFor(() => expect(undo.waiting()).toBe(1));
    expect(listed(SENDING)).toEqual(['a change']);
    await undo.release(UNDONE);
    await waitFor(() => expect(within(closeQuestion()!).getByRole('status')).toHaveTextContent('Nothing is unsaved'));
  });

  it('does not ask about one that was dropped', async () => {
    const undo = held();
    const it = await live(baselineScript(taskList([]), { 'core.capabilities': undoing(EDIT_CAPABILITIES), 'event.revert': undo.answer }), '#/tasks');
    await pressUndo(it);
    await pressUndo(it);
    expect(it.store.task.steps.waiting()).toBe(1);
    act(() => it.store.task.steps.forget());
    expect(it.store.task.steps.waiting()).toBe(0);
    await undo.release(UNDONE);
    expect(it.store.task.steps.waiting()).toBe(0);
    expect(await native.close()).toBe(true);
  });
});
