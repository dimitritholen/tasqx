import { act, screen, waitFor, within } from '@testing-library/react';

import type { Capabilities } from '../api/envelope';
import { emptyViews, MemoryViewsStorage, serializeViews, setViewsStorage } from '../state/graphViews';
import type { ViewsChange } from '../state/graphViews';
import { baselineScript, live } from '../test/harness';
import type { Harness } from '../test/harness';
import { listed, nativeWindow, noNativeWindow, question } from '../test/closing';
import { fails, GRAPH_CAPABILITIES, graphNode, graphResult, MEMORY_CAPABILITIES, NOTE_CAPABILITIES, noteList, noteRow, taskDetail, taskList } from '../test/scripted';
import type { Script } from '../test/scripted';

/** What a store owns is its store's alone: a copy of its file is another store, and so is everything it was sent or typed for (D336). */

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: vi.fn() }));

let native: ReturnType<typeof nativeWindow>;
beforeEach(() => void (native = nativeWindow()));
afterEach(noNativeWindow);

type Which = Pick<Capabilities, 'store' | 'store_id'>;
const A: Which = { store: '/tmp/a/tasks.db', store_id: 'id-a' };
const B: Which = { store: '/tmp/b/tasks.db', store_id: 'id-b' };
/** A's file copied elsewhere: the id came with it. */
const COPY: Which = { store: '/tmp/copy/tasks.db', store_id: 'id-a' };
const aside = (name: string) => screen.getByRole('group', { name: `Unsent text: ${name}` });

async function on(store: Which, it: Harness, capabilities: Capabilities): Promise<void> {
  it.transport.script['core.capabilities'] = { ...capabilities, ...store };
  await act(async () => void (await it.controller.start()));
  await waitFor(() => expect(it.controller.getState().status).toBe('live'));
}

async function notes(extra: Script = {}): Promise<Harness> {
  const script: Script = { 'core.capabilities': { ...NOTE_CAPABILITIES, ...A }, 'note.list': noteList([]), 'note.add': {}, ...extra };
  return live(baselineScript(taskList([]), script), '#/notes');
}

it('a note typed for a store is not given to a copy of its file, which has the same id', async () => {
  const it = await notes();
  await it.user.type(screen.getByLabelText('Capture'), 'for A');
  await on(COPY, it, NOTE_CAPABILITIES);
  expect(screen.getByLabelText('Capture')).toHaveValue('');
  await it.user.type(screen.getByLabelText('Capture'), '{Enter}');
  expect(it.transport.calls.some((call) => call.method === 'note.add')).toBe(false);
  expect(aside(`a note, typed for a/tasks.db`)).toHaveTextContent('for A');
  await on(A, it, NOTE_CAPABILITIES);
  expect(screen.getByLabelText('Capture')).toHaveValue('for A');
});

describe('the name of another store (task #254)', () => {
  /** Ends as A does. */
  const LIKE_A: Which = { store: '/tmp/old/a/tasks.db', store_id: 'id-c' };

  it('is its folder and file over the screen, with the whole path to the pointer and the focus', async () => {
    const it = await notes();
    await it.user.type(screen.getByLabelText('Capture'), 'for A');
    await on(B, it, NOTE_CAPABILITIES);
    const notice = aside('a note, typed for a/tasks.db');
    const name = within(notice).getByText('a/tasks.db');
    expect(name).toHaveAccessibleDescription(A.store!);
    expect(name).toHaveAttribute('tabindex', '0');
    expect(within(notice).getByRole('button', { name: 'Copy a note, typed for a/tasks.db' })).toBeInTheDocument();
  });

  it('is the same in the close question', async () => {
    const it = await notes();
    await it.user.type(screen.getByLabelText('Capture'), 'for A');
    await on(B, it, NOTE_CAPABILITIES);
    await native.close();
    const name = within(question()!).getByText('a/tasks.db');
    expect(name).toHaveAccessibleDescription(A.store!);
    await it.user.tab({ shift: true });
    expect(name).toHaveFocus();
  });

  it('is longer in the close question when two stores there would have the same one', async () => {
    const it = await notes();
    await it.user.type(screen.getByLabelText('Capture'), 'for A');
    await on(LIKE_A, it, NOTE_CAPABILITIES);
    await it.user.type(screen.getByLabelText('Capture'), 'for C');
    await on(B, it, NOTE_CAPABILITIES);
    await native.close();
    expect(listed('Not saved')).toEqual(['a note, typed for tmp/a/tasks.dbfor A', 'a note, typed for old/a/tasks.dbfor C']);
  });
});

describe('a graph view name whose file write failed', () => {
  const NAME = 'Unwritten name from A';
  async function refused(): Promise<Harness> {
    let writes = 0;
    setViewsStorage({
      read: async () => null,
      change: async () => {
        if (++writes === 1) throw new Error('test disk refused the write');
        return serializeViews(emptyViews());
      },
      quarantine: async () => '',
    });
    const T = 'task:u1';
    const script: Script = { 'core.capabilities': { ...GRAPH_CAPABILITIES, ...A }, 'graph.query': graphResult(T, [graphNode(T, { label: 'Graph root', short_id: 1 })], []) };
    const it = await live(baselineScript(taskList([]), script), '#/graph?root=1');
    await it.user.type(screen.getByLabelText('View name'), NAME);
    await it.user.click(screen.getByRole('button', { name: 'Save view' }));
    expect(await screen.findByText(/could not be written: test disk/)).toBeInTheDocument();
    return it;
  }

  it('stays with its store when another is opened on the same screen', async () => {
    const it = await refused();
    await on(B, it, GRAPH_CAPABILITIES);
    expect(screen.getByLabelText('View name')).toHaveValue('');
    expect(screen.getByRole('button', { name: 'Save view' })).toBeDisabled();
    expect(aside(`the name of a graph view, typed for a/tasks.db`)).toHaveTextContent(NAME);
    await on(A, it, GRAPH_CAPABILITIES);
    expect(screen.getByLabelText('View name')).toHaveValue(NAME);
  });
});

describe('a write that got no answer', () => {
  async function lost(): Promise<Harness> {
    const it = await notes({ 'note.add': fails('transport_unavailable', 'socket closed') });
    await it.user.type(screen.getByLabelText('Capture'), 'lost{Enter}');
    await screen.findByRole('button', { name: /^I have checked/ });
    return it;
  }
  const notice = () => screen.getByRole('alert');
  /** With another store open, by its folder and file; the whole path waits for the pointer or the focus. */
  const says = () => expect(notice()).toHaveTextContent(/^What you sent to a\/tasks\.db/);

  it('names no path while its own store is open', async () => {
    await lost();
    expect(notice()).toHaveTextContent('What you sent got no answer: a note.');
    expect(notice()).not.toHaveTextContent('tasks.db');
    expect(screen.getByRole('button', { name: 'I have checked a note' })).toBeInTheDocument();
  });

  it('names another store by its folder and file, with the whole path to the pointer and the focus', async () => {
    const it = await lost();
    await on(B, it, NOTE_CAPABILITIES);
    const name = within(notice()).getByText('a/tasks.db');
    expect(name).toHaveAccessibleDescription(A.store!);
    expect(name).toHaveAttribute('tabindex', '0');
  });

  it('cannot be marked checked while another store is open, and is still asked about there', async () => {
    const it = await lost();
    await on(B, it, NOTE_CAPABILITIES);
    says();
    expect(screen.queryByRole('button', { name: /^I have checked/ })).toBeNull();
    expect(await native.close()).toBe(false);
    expect(listed('Got no answer, so it may already be saved')).toEqual([`a note, sent to a/tasks.db`]);
    await it.user.keyboard('{Escape}');
    await on(A, it, NOTE_CAPABILITIES);
    await it.user.click(screen.getByRole('button', { name: /^I have checked/ }));
    expect(screen.queryByText(/got no answer/)).toBeNull();
  });

  it('is of the store it went to when that is only known once another is open', async () => {
    const it = await notes({ 'note.add': () => new Promise(() => undefined) });
    await it.user.type(screen.getByLabelText('Capture'), 'held{Enter}');
    await waitFor(() => expect(it.transport.calls.some((call) => call.method === 'note.add')).toBe(true));
    await on(B, it, NOTE_CAPABILITIES);
    await screen.findByRole('alert');
    says();
    expect(screen.queryByRole('button', { name: /^I have checked/ })).toBeNull();
  });

  it('cannot be marked checked while its store is not connected', async () => {
    const it = await lost();
    await act(() => it.controller.stop());
    expect(notice()).toHaveTextContent('What you sent got no answer: a note.');
    expect(screen.queryByRole('button', { name: /^I have checked/ })).toBeNull();
    await on(A, it, NOTE_CAPABILITIES);
    expect(screen.getByRole('button', { name: /^I have checked/ })).toBeInTheDocument();
  });
});

describe('an inspector open on one store', () => {
  it('in Memory is closed once another store is open: its task is not that store’s', async () => {
    const task = taskDetail({ short_id: 5, title: 'Ship it on A', annotations_total: 1, annotations: [{ id: 'a1', body: 'seen', created: '2026-09-01T09:00:00.000Z' }] });
    const script: Script = {
      'core.capabilities': { ...MEMORY_CAPABILITIES, ...A },
      'memory.list': { count: 0, total: 0, next_offset: null, docs: [] },
      'link.list': { count: 0, total: 0, next_offset: null, links: [] },
      'task.get': task,
      'annotation.add': {},
    };
    const it = await live(baselineScript(taskList([]), script), '#/memory');
    await act(() => it.store.selectMemoryAnnotation('a1', 5));
    expect(screen.getByLabelText('Add a note')).toBeInTheDocument();
    await on(B, it, MEMORY_CAPABILITIES);
    expect(screen.queryByLabelText('Add a note')).toBeNull();
    expect(screen.queryByText('Ship it on A')).toBeNull();
  });

  it('for a note is closed once another store is open', async () => {
    const note = noteRow({ short_id: 3, body: 'A note of A' });
    const it = await notes({ 'note.list': noteList([note]) });
    act(() => it.store.selectNote(note));
    expect(screen.getByRole('button', { name: 'Remove note' })).toBeInTheDocument();
    await on(B, it, NOTE_CAPABILITIES);
    expect(screen.queryByRole('button', { name: 'Remove note' })).toBeNull();
  });
});

/** A views file whose writes the test answers. */
class HeldStorage extends MemoryViewsStorage {
  readonly writes: (() => void)[] = [];
  override change(change: ViewsChange): Promise<string> {
    return new Promise((resolve) => this.writes.push(() => resolve(super.change(change))));
  }
}

it('a graph view saved on one store that lands once another is open leaves the name typed there', async () => {
  const storage = new HeldStorage();
  setViewsStorage(storage);
  const T = 'task:u1';
  const script: Script = { 'core.capabilities': { ...GRAPH_CAPABILITIES, ...A }, 'graph.query': graphResult(T, [graphNode(T, { label: 'Graph root', short_id: 1 })], []) };
  const it = await live(baselineScript(taskList([]), script), '#/graph?root=1');
  const field = () => screen.getByLabelText('View name');
  await it.user.type(field(), 'Same name');
  await it.user.click(screen.getByRole('button', { name: 'Save view' }));
  await waitFor(() => expect(storage.writes).toHaveLength(1));
  await on(B, it, GRAPH_CAPABILITIES);
  await it.user.type(field(), 'Same name');
  expect(await native.close()).toBe(false);
  expect(listed('Still being sent, so it may or may not be saved')).toEqual([`the name of a graph view, typed for a/tasks.db`]);
  await it.user.keyboard('{Escape}');
  await act(async () => storage.writes[0]!());
  expect(field()).toHaveValue('Same name');
  expect(await native.close()).toBe(false);
  expect(listed('Not saved')).toEqual(['the name of a graph viewSame name']);
});

it('two graph views saved while the first is still being written are both in the file', async () => {
  const storage = new HeldStorage();
  setViewsStorage(storage);
  const T = 'task:u1';
  const script: Script = { 'core.capabilities': { ...GRAPH_CAPABILITIES, ...A }, 'graph.query': graphResult(T, [graphNode(T, { label: 'Graph root', short_id: 1 })], []) };
  const it = await live(baselineScript(taskList([]), script), '#/graph?root=1');
  const field = () => screen.getByLabelText('View name');
  await it.user.type(field(), 'First');
  await it.user.click(screen.getByRole('button', { name: 'Save view' }));
  await on(B, it, GRAPH_CAPABILITIES);
  await it.user.type(field(), 'Second');
  await it.user.click(screen.getByRole('button', { name: 'Save view' }));
  await act(async () => storage.writes[0]!());
  await waitFor(() => expect(storage.writes).toHaveLength(2));
  await act(async () => storage.writes[1]!());
  const names = (JSON.parse(storage.text!) as { views: { name: string }[] }).views.map((view) => view.name);
  expect(names).toEqual(['First', 'Second']);
});
