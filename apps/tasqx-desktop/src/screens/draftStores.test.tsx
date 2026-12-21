import { act, screen, waitFor, within } from '@testing-library/react';

import type { Capabilities } from '../api/envelope';
import { baselineScript, harness, live, mount } from '../test/harness';
import type { Harness } from '../test/harness';
import { nativeWindow, noNativeWindow, question } from '../test/closing';
import { button, composer, daemon, open, pane } from '../test/pane';
import { fails, MEMORY_CAPABILITIES, NOTE_CAPABILITIES, noteList, taskDetail, taskList } from '../test/scripted';
import type { Script } from '../test/scripted';

/** A draft belongs to the store it was typed for (D336): another store neither shows it nor takes it. */

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: vi.fn() }));

let native: ReturnType<typeof nativeWindow>;
beforeEach(() => void (native = nativeWindow()));
afterEach(noNativeWindow);

type Which = Pick<Capabilities, 'store' | 'store_id'>;
const A: Which = { store: '/tmp/a/tasks.db', store_id: 'id-a' };
const B: Which = { store: '/tmp/b/tasks.db', store_id: 'id-b' };
const NAMELESS: Which = { store: null, store_id: null };
const listed = (name: string) => within(within(question()!).getByRole('list', { name })).getAllByRole('listitem').map((item) => item.textContent);
const aside = (name: string) => screen.getByRole('group', { name: `Unsent text: ${name}` });

async function on(store: Which, it: Harness, capabilities: Capabilities): Promise<void> {
  it.transport.script['core.capabilities'] = { ...capabilities, ...store };
  await act(async () => void (await it.controller.start()));
  await waitFor(() => expect(it.controller.getState().status).toBe('live'));
}

describe('a note typed for one store', () => {
  async function typed(first = A, then = B): Promise<Harness> {
    const script: Script = { 'core.capabilities': { ...NOTE_CAPABILITIES, ...first }, 'note.list': noteList([]), 'note.add': {} };
    const it = await live(baselineScript(taskList([]), script), '#/notes');
    await it.user.type(screen.getByLabelText('Capture'), 'for A');
    await on(then, it, NOTE_CAPABILITIES);
    return it;
  }

  it('is neither shown nor sent on another, and comes back with its own', async () => {
    const it = await typed();
    expect(screen.getByLabelText('Capture')).toHaveValue('');
    await it.user.type(screen.getByLabelText('Capture'), '{Enter}');
    expect(it.transport.calls.some((call) => call.method === 'note.add')).toBe(false);
    await on(A, it, NOTE_CAPABILITIES);
    expect(screen.getByLabelText('Capture')).toHaveValue('for A');
    expect(screen.queryByRole('group', { name: /^Unsent text/ })).toBeNull();
  });

  it('is in the list of text typed elsewhere on every screen, to copy or let go, and the close question names it', async () => {
    const it = await typed();
    const name = `a note, typed for ${A.store}`;
    expect(within(aside(name)).getByText('for A')).toBeInTheDocument();
    await act(async () => void (window.location.hash = '#/reports'));
    expect(aside(name)).toBeInTheDocument();
    expect(await native.close()).toBe(false);
    expect(listed('Not saved')).toEqual([`${name}for A`]);
    await it.user.keyboard('{Escape}');
    await it.user.click(within(aside(name)).getByRole('button', { name: `Discard ${name}` }));
    expect(await native.close()).toBe(true);
    await on(A, it, NOTE_CAPABILITIES);
    await act(async () => void (window.location.hash = '#/notes'));
    expect(screen.getByLabelText('Capture')).toHaveValue('');
  });

  it('is not given to a second store that does not say which it is, nor to the first', async () => {
    await typed(NAMELESS, NAMELESS);
    expect(screen.getByLabelText('Capture')).toHaveValue('');
    expect(aside('a note, typed for a store with no file')).toBeInTheDocument();
  });
});

it('a note typed before any store answered is not given to the one that does', async () => {
  const script: Script = { 'core.capabilities': { ...NOTE_CAPABILITIES, ...A }, 'note.list': noteList([]), 'note.add': {} };
  const it = harness(script, '#/notes');
  mount(it);
  await it.user.type(screen.getByLabelText('Capture'), 'early');
  await act(async () => void (await it.controller.start()));
  expect(screen.getByLabelText('Capture')).toHaveValue('');
  expect(within(aside('a note, typed before any store answered')).getByText('early')).toBeInTheDocument();
});

it('a new task typed for one store is not in the form on another', async () => {
  const { script } = daemon({ 'task.add': { short_id: 61 } });
  const capabilities = script['core.capabilities'] as Capabilities;
  script['core.capabilities'] = { ...capabilities, ...A };
  const it = await open(script, '#/tasks');
  await it.user.click(screen.getByRole('button', { name: 'New task' }));
  const title = () => within(screen.getByRole('form', { name: 'New task' })).getByLabelText('Title');
  await it.user.type(title(), 'for A');
  await on(B, it, capabilities);
  // The screen is built again for B (D336), so the form is opened anew there.
  await it.user.click(screen.getByRole('button', { name: 'New task' }));
  expect(title()).toHaveValue('');
});

describe('text for a task that another store holds too, under the same uuid', () => {
  async function typed(): Promise<Harness> {
    const { script } = daemon({ 'annotation.add': {}, 'task.modify': {} });
    const capabilities = script['core.capabilities'] as Capabilities;
    script['core.capabilities'] = { ...capabilities, ...A };
    const it = await open(script);
    await it.user.type(composer(), 'for A');
    await it.user.click(button('Edit'));
    await it.user.type(within(pane()).getByLabelText('Title'), ' in A');
    await on(B, it, capabilities);
    return it;
  }

  it('is not in its pane on the other store, and is not sent there', async () => {
    const it = await typed();
    await waitFor(() => expect(composer()).toHaveValue(''));
    await it.user.type(composer(), '{Enter}');
    expect(it.transport.calls.some((call) => call.method === 'annotation.add')).toBe(false);
    expect(within(pane()).queryByLabelText('Title')).toBeNull();
    expect(aside(`an annotation for #2 “Ship the pricing page”, typed for ${A.store}`)).toBeInTheDocument();
  });
});

const TASK = taskDetail({ short_id: 5, title: 'Ship it', annotations_total: 1, annotations: [{ id: 'a1', body: 'seen', created: '2026-09-01T09:00:00.000Z' }] });

describe('an annotation typed in Memory for a task that is gone', () => {
  let found = true;
  async function typed(): Promise<Harness> {
    found = true;
    const script = {
      'core.capabilities': MEMORY_CAPABILITIES,
      'memory.list': { count: 0, total: 0, next_offset: null, docs: [] },
      'link.list': { count: 0, total: 0, next_offset: null, links: [] },
      'task.get': () => (found ? TASK : fails('not_found', 'no such task')),
      'annotation.add': fails('not_found', 'no such task'),
      'annotation.remove': fails('not_found', 'no such task'),
    };
    const it = await live(baselineScript(taskList([]), script), '#/memory');
    await act(() => it.store.selectMemoryAnnotation('a1', 5));
    await it.user.type(screen.getByLabelText('Add a note'), 'my words');
    return it;
  }
  const gone = () => screen.getByRole('group', { name: 'Unsent text: an annotation for #5 “Ship it”' });

  it('is no longer offered to send once an event says the task went', async () => {
    const it = await typed();
    found = false;
    await act(async () => it.transport.pushEvent({ op: 'undo', entity: 'task', entity_id: 'uuid-5', short_id: 5, _rev: 9 }));
    await waitFor(() => expect(gone()).toBeInTheDocument());
    expect(screen.queryByLabelText('Add a note')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Remove' })).toBeNull();
    expect(within(gone()).getByText('my words')).toBeInTheDocument();
    expect(await native.close()).toBe(false);
  });

  it('nor once its write was refused because the task is gone', async () => {
    const it = await typed();
    await it.user.click(screen.getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(gone()).toBeInTheDocument());
    expect(screen.queryByRole('button', { name: 'Add' })).toBeNull();
  });

  it('keeps it to copy or let go when the result is chosen again and cannot be read', async () => {
    const it = await typed();
    found = false;
    await act(async () => it.transport.pushEvent({ op: 'undo', entity: 'task', entity_id: 'uuid-5', short_id: 5, _rev: 9 }));
    await waitFor(() => expect(gone()).toBeInTheDocument());
    await act(() => it.store.selectMemoryAnnotation('a1', 5));
    expect(within(gone()).getByText('my words')).toBeInTheDocument();
    expect(screen.queryByLabelText('Add a note')).toBeNull();
  });

  it('nor once a removal was refused because the task is gone', async () => {
    const it = await typed();
    found = false;
    await it.user.click(screen.getByRole('button', { name: 'Remove' }));
    await it.user.click(screen.getByRole('button', { name: 'Confirm' }));
    await waitFor(() => expect(gone()).toBeInTheDocument());
    expect(screen.queryByLabelText('Add a note')).toBeNull();
  });
});
