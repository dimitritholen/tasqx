import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';

import { baselineScript, live } from '../test/harness';
import type { Harness } from '../test/harness';
import { nativeWindow, noNativeWindow, question } from '../test/closing';
import { composer, daemon, held, open } from '../test/pane';
import {
  GRAPH_CAPABILITIES,
  graphNode,
  graphResult,
  MEMORY_CAPABILITIES,
  NOTE_CAPABILITIES,
  noteList,
  noteRow,
  taskDetail,
  taskList,
  taskRow,
} from '../test/scripted';
import { MemoryViewsStorage, setViewsStorage } from '../state/graphViews';
import type { ViewsChange } from '../state/graphViews';

/** The forms outside the task pane keep what is typed after they were sent, as the pane does (D329, D336). */

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: vi.fn() }));

let native: ReturnType<typeof nativeWindow>;
beforeEach(() => void (native = nativeWindow()));
afterEach(noNativeWindow);

const asked = () => within(question()!);
const listed = (name: string | RegExp) => within(asked().getByRole('list', { name })).getAllByRole('listitem').map((item) => item.textContent);

const NO_DOCS = { count: 0, total: 0, next_offset: null, docs: [] };
const TASK = taskDetail({ short_id: 5, title: 'Ship it' });

interface Case {
  open: (answer: () => unknown) => Promise<Harness>;
  /** The field that is typed in, and what its write is called with. */
  field: () => HTMLElement;
  /** What else the form needs before it can be sent. */
  fill?: (it: Harness) => Promise<void>;
  send: (it: Harness) => Promise<void>;
  name: string;
  /** How the question spells what is typed. */
  spelled: (text: string) => string;
  lands: unknown;
}

const press = (name: string) => (it: Harness) => it.user.click(screen.getByRole('button', { name }));

const CASES: Record<string, Case> = {
  'a new task': {
    open: async (answer) => {
      const it = await open(daemon({ 'task.add': answer }).script, '#/tasks');
      await it.user.click(screen.getByRole('button', { name: 'New task' }));
      return it;
    },
    field: () => within(screen.getByRole('form', { name: 'New task' })).getByLabelText('Title'),
    fill: async (it) => void (await it.user.type(within(screen.getByRole('form', { name: 'New task' })).getByLabelText('Due'), 'friday')),
    send: press('Create'),
    name: 'a new task',
    spelled: (text) => `Title: ${text}`,
    lands: { id: 'uuid-61', short_id: 61, title: 'Made', project: null },
  },
  'a note': {
    open: (answer) =>
      live(baselineScript(taskList([]), { 'core.capabilities': NOTE_CAPABILITIES, 'note.list': noteList([]), 'note.add': answer }), '#/notes'),
    field: () => screen.getByLabelText('Capture'),
    send: async (it) => void (await it.user.type(screen.getByLabelText('Capture'), '{Enter}')),
    name: 'a note',
    spelled: (text) => text,
    lands: noteRow({ short_id: 3 }),
  },
  'a memory document': {
    open: async (answer) => {
      const script = { 'core.capabilities': MEMORY_CAPABILITIES, 'memory.list': NO_DOCS, 'memory.add': answer };
      const it = await live(baselineScript(taskList([]), script), '#/memory');
      await it.user.click(screen.getByRole('button', { name: 'Add document' }));
      return it;
    },
    field: () => screen.getByLabelText('Body'),
    fill: async (it) => void (await it.user.type(screen.getByLabelText('Title'), 'Runbook')),
    send: press('Add document'),
    name: 'a memory document',
    spelled: (text) => `Body: ${text}`,
    lands: { id: 'd9' },
  },
  'an annotation in Memory': {
    open: async (answer) => {
      const script = {
        'core.capabilities': MEMORY_CAPABILITIES,
        'memory.list': NO_DOCS,
        'task.get': TASK,
        'link.list': { count: 0, total: 0, next_offset: null, links: [] },
        'annotation.add': answer,
      };
      const it = await live(baselineScript(taskList([]), script), '#/memory');
      await act(() => it.store.selectMemoryAnnotation('a1', 5));
      return it;
    },
    field: () => screen.getByLabelText('Add a note'),
    send: press('Add'),
    name: 'an annotation for #5 “Ship it”',
    spelled: (text) => text,
    lands: {},
  },
};

describe.each(Object.entries(CASES))('%s', (_, form) => {
  async function sent() {
    const wire = held();
    const it = await form.open(wire.answer);
    await form.fill?.(it);
    await it.user.type(form.field(), 'sent');
    await form.send(it);
    await waitFor(() => expect(wire.waiting()).toBe(1));
    return { it, wire };
  }

  it('is gone from the form once it landed, with nothing left to ask about', async () => {
    const { wire } = await sent();
    expect(await native.close()).toBe(false);
    expect(listed(/^Still being sent/)).toEqual([form.name]);
    expect(asked().queryByRole('list', { name: 'Not saved' })).toBeNull();
    await wire.release(form.lands);
    expect(await native.close()).toBe(true);
  });

  it('keeps what was typed after it was sent, and says of each what it is', async () => {
    const { it, wire } = await sent();
    await it.user.type(form.field(), ' and more');
    expect(await native.close()).toBe(false);
    expect(listed('Not saved')).toEqual([`${form.name}${form.spelled('sent and more')}`]);
    expect(listed(/^Still being sent/)).toEqual([form.name]);
    await it.user.keyboard('{Escape}');
    await wire.release(form.lands);
    expect(form.field()).toHaveValue('sent and more');
    expect(await native.close()).toBe(false);
    expect(listed('Not saved')).toEqual([`${form.name}${form.spelled('sent and more')}`]);
    expect(asked().queryByRole('list', { name: /^Still being sent/ })).toBeNull();
  });

  it('leaves nothing ready to send again when what was typed since it went out was taken back', async () => {
    const { it, wire } = await sent();
    await it.user.type(form.field(), 'x{Backspace}');
    await wire.release(form.lands);
    expect(screen.queryByDisplayValue('sent')).toBeNull();
    expect(await native.close()).toBe(true);
  });

  it('keeps what was emptied and typed again since it went out: that is the next one, whatever it says (D329)', async () => {
    const { it, wire } = await sent();
    await it.user.clear(form.field());
    await it.user.type(form.field(), 'sent');
    await wire.release(form.lands);
    expect(form.field()).toHaveValue('sent');
    expect(await native.close()).toBe(false);
    expect(listed('Not saved')).toEqual([`${form.name}${form.spelled('sent')}`]);
  });

  it('names what was emptied and typed again while it is still out as not saved: the first write is not it (D329)', async () => {
    const { it } = await sent();
    await it.user.clear(form.field());
    await it.user.type(form.field(), 'sent');
    expect(await native.close()).toBe(false);
    expect(listed('Not saved')).toEqual([`${form.name}${form.spelled('sent')}`]);
    expect(listed(/^Still being sent/)).toEqual([form.name]);
  });

  it('does not ask for what was typed and taken back', async () => {
    const it = await form.open(() => form.lands);
    await it.user.type(form.field(), 'x{Backspace}');
    expect(await native.close()).toBe(true);
  });
});

it.each([['a new task', '#/tasks'], ['a note', '#/notes'], ['a memory document', '#/memory'], ['an annotation in Memory', '#/memory']])('%s that is half typed is still there after a visit to another screen', async (what, hash) => {
  const form = CASES[what]!;
  const it = await form.open(() => form.lands);
  await it.user.type(form.field(), 'half');
  await act(async () => void (window.location.hash = '#/reports'));
  expect(await native.close()).toBe(false);
  expect(listed('Not saved')).toEqual([`${form.name}${form.spelled('half')}`]);
  await it.user.keyboard('{Escape}');
  await act(async () => void (window.location.hash = hash));
  expect(form.field()).toHaveValue('half');
  expect(form.field()).not.toHaveFocus();
});

it('an annotation emptied and typed again in the pane while its first write is out is named as not saved', async () => {
  const wire = held();
  const it = await open(daemon({ 'annotation.add': wire.answer }).script);
  await it.user.type(composer(), 'same words{Enter}');
  await waitFor(() => expect(wire.waiting()).toBe(1));
  await it.user.clear(composer());
  await it.user.type(composer(), 'same words');
  expect(await native.close()).toBe(false);
  expect(listed('Not saved')).toEqual(['an annotation for #2 “Ship the pricing page”same words']);
});

it('a new thing is not saved because one like it was: each of its fields is named', async () => {
  const form = CASES['a memory document']!;
  const wire = held();
  const it = await form.open(wire.answer);
  await it.user.type(screen.getByLabelText('Title'), 'Runbook');
  await it.user.type(form.field(), 'sent');
  await form.send(it);
  await it.user.type(form.field(), ' and more');
  await wire.release(form.lands);
  await it.user.type(screen.getByLabelText('Title'), 'Runbook');
  expect(await native.close()).toBe(false);
  expect(listed('Not saved')).toEqual([`${form.name}Title: Runbook\nBody: sent and more`]);
});

/** A views file whose writes the test answers. */
class HeldStorage extends MemoryViewsStorage {
  readonly writes: { done: () => void; fail: () => void }[] = [];
  override change(change: ViewsChange): Promise<string> {
    return new Promise((resolve, reject) =>
      this.writes.push({ done: () => resolve(super.change(change)), fail: () => reject(new Error('disk full')) }),
    );
  }
}

describe('the name of a graph view', () => {
  const T1 = 'task:u1';
  async function graph(storage = new MemoryViewsStorage()): Promise<Harness> {
    setViewsStorage(storage);
    const script = {
      'core.capabilities': GRAPH_CAPABILITIES,
      'graph.query': graphResult(T1, [graphNode(T1, { label: 'Ship the graph', short_id: 1 })], []),
    };
    return live(baselineScript(taskList([taskRow({ short_id: 1 })]), script), '#/graph?root=1');
  }
  const name = () => screen.getByLabelText('View name');

  it('is typed text until the view is saved', async () => {
    const it = await graph();
    fireEvent.change(name(), { target: { value: 'Around #1' } });
    expect(await native.close()).toBe(false);
    expect(listed('Not saved')).toEqual(['the name of a graph viewAround #1']);
    await it.user.keyboard('{Escape}');
    await it.user.click(screen.getByRole('button', { name: 'Save view' }));
    expect(name()).toHaveValue('Around #1');
    expect(await native.close()).toBe(true);
    fireEvent.change(name(), { target: { value: 'Around #1, wide' } });
    expect(await native.close()).toBe(false);
  });

  it('is still there after a visit to another screen', async () => {
    await graph();
    fireEvent.change(name(), { target: { value: 'Around #1' } });
    await act(async () => void (window.location.hash = '#/reports'));
    await act(async () => void (window.location.hash = '#/graph?root=1'));
    expect(name()).toHaveValue('Around #1');
  });

  it('is typed text until its file is written, and again when that failed, also after a visit to another screen', async () => {
    const storage = new HeldStorage();
    const it = await graph(storage);
    fireEvent.change(name(), { target: { value: 'Around #1' } });
    await it.user.click(screen.getByRole('button', { name: 'Save view' }));
    expect(await native.close()).toBe(false);
    expect(listed(/^Still being sent/)).toEqual(['the name of a graph view']);
    await it.user.keyboard('{Escape}');
    await act(async () => storage.writes[0]!.fail());
    expect(screen.queryByRole('option', { name: 'Around #1' })).toBeNull();
    await act(async () => void (window.location.hash = '#/reports'));
    await act(async () => void (window.location.hash = '#/graph?root=1'));
    expect(name()).toHaveValue('Around #1');
    expect(await native.close()).toBe(false);
    expect(listed('Not saved')).toEqual(['the name of a graph viewAround #1']);
  });
});
