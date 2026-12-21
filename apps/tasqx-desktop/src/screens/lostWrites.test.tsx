import { act, screen, waitFor, within } from '@testing-library/react';

import { baselineScript, live } from '../test/harness';
import type { Harness } from '../test/harness';
import { nativeWindow, noNativeWindow, question } from '../test/closing';
import { button, daemon, open } from '../test/pane';
import { fails, MEMORY_CAPABILITIES, memoryDoc, NOTE_CAPABILITIES, noteList, noteRow, taskDetail, taskList } from '../test/scripted';

/** A write that got no answer holds the window whatever made it, and can be let go of on any screen (D329, D336). */

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: vi.fn() }));

let native: ReturnType<typeof nativeWindow>;
beforeEach(() => void (native = nativeWindow()));
afterEach(noNativeWindow);

const LOST = fails('transport_unavailable', 'socket closed');
const NOTE = noteRow({ short_id: 4, body: 'Buy a keyboard' });

const listed = () =>
  within(within(question()!).getByRole('list', { name: /^Got no answer/ })).getAllByRole('listitem').map((item) => item.textContent);

async function onNote(script = {}): Promise<Harness> {
  const all = { 'core.capabilities': NOTE_CAPABILITIES, 'note.list': noteList([NOTE]), 'note.get': NOTE, ...script };
  const it = await live(baselineScript(taskList([]), all), '#/notes');
  await act(async () => it.store.selectNote(NOTE));
  return it;
}

async function onMemory(script = {}): Promise<Harness> {
  const all = {
    'core.capabilities': MEMORY_CAPABILITIES,
    'memory.list': { count: 0, total: 0, next_offset: null, docs: [] },
    'memory.get': memoryDoc({ id: 'd1', title: 'Runbook' }),
    'link.list': { count: 0, total: 0, next_offset: null, links: [] },
    'task.get': taskDetail({ short_id: 5, title: 'Ship it', annotations_total: 1, annotations: [{ id: 'a1', body: 'seen', created: NOTE.created }] }),
    ...script,
  };
  return live(baselineScript(taskList([]), all), '#/memory');
}

const click = async (it: Harness, name: string) => it.user.click(button(name));

const CASES: [string, () => Promise<Harness>, (it: Harness) => Promise<void>, string][] = [
  ['archiving a note', () => onNote({ 'note.update': LOST }), (it) => click(it, 'Archive'), 'a change to note #4'],
  ['promoting a note', () => onNote({ 'note.promote': LOST }), (it) => click(it, 'Promote to task'), 'a change to note #4'],
  ['removing a note', () => onNote({ 'note.remove': LOST }), async (it) => {
    await click(it, 'Remove note');
    await click(it, 'Confirm');
  }, 'a change to note #4'],
  ['capturing a note', () => onNote({ 'note.add': LOST }), async (it) => {
    await it.user.type(screen.getByLabelText('Capture'), 'an idea{Enter}');
    await it.user.clear(screen.getByLabelText('Capture'));
  }, 'a note'],
  ['adding a memory document', () => onMemory({ 'memory.add': LOST }), async (it) => {
    await it.user.click(screen.getByRole('button', { name: 'Add document' }));
    await it.user.type(screen.getByLabelText('Title'), 'T');
    await it.user.type(screen.getByLabelText('Body'), 'B');
    await it.user.click(screen.getByRole('button', { name: 'Add document' }));
    await it.user.click(screen.getByRole('button', { name: 'Cancel' }));
  }, 'a memory document'],
  ['adding a task', () => open(daemon({ 'task.add': LOST }).script, '#/tasks'), async (it) => {
    await it.user.click(screen.getByRole('button', { name: 'New task' }));
    await it.user.type(within(screen.getByRole('form', { name: 'New task' })).getByLabelText('Title'), 'T');
    await it.user.click(screen.getByRole('button', { name: 'Create' }));
    await it.user.click(screen.getByRole('button', { name: 'Cancel' }));
  }, 'a new task'],
];

it.each(CASES)('%s holds the window until the reader has checked, on another screen too', async (_, start, act_, name) => {
  const it = await start();
  await act_(it);
  expect(await native.close()).toBe(false);
  expect(listed()).toEqual([name]);
  await it.user.keyboard('{Escape}');
  await act(async () => void (window.location.hash = '#/reports'));
  expect(await native.close()).toBe(false);
  await it.user.keyboard('{Escape}');
  const notice = screen.getByText((text) => /^What you sent to \S+ got no answer: /.test(text) && text.endsWith(`: ${name}. It may already be saved, so check before you try again.`));
  await it.user.click(within(notice.parentElement!).getByRole('button', { name: /^I have checked/ }));
  expect(await native.close()).toBe(true);
});

it('an annotation removed in Memory is known by its task, and let go of beside it', async () => {
  const it = await onMemory({ 'annotation.remove': LOST });
  await act(() => it.store.selectMemoryAnnotation('a1', 5));
  await click(it, 'Remove');
  await click(it, 'Confirm');
  expect(await native.close()).toBe(false);
  expect(listed()).toEqual(['a change to #5 “Ship it”']);
  await it.user.keyboard('{Escape}');
  expect(screen.getAllByRole('button', { name: /^I have checked/ })).toHaveLength(1);
  await click(it, 'I have checked what was sent to /tmp/scripted/tasks.db');
  expect(await native.close()).toBe(true);
});

it('a write of the pane is one fact, not two, and can be let go of with the pane closed', async () => {
  const it = await open(daemon({ 'task.done': LOST }).script);
  await it.user.click(button('Done'));
  expect(screen.getAllByRole('button', { name: /^I have checked/ })).toHaveLength(1);
  await it.user.click(button(/^Close pane/));
  await waitFor(() => expect(screen.queryByRole('complementary', { name: 'Inspector' })).toBeNull());
  expect(await native.close()).toBe(false);
  expect(listed()).toEqual(['a change to #2 “Ship the pricing page”']);
  await it.user.keyboard('{Escape}');
  await it.user.click(screen.getByRole('button', { name: /^I have checked/ }));
  expect(await native.close()).toBe(true);
});

it('a write past its deadline counts, and a refused one does not', async () => {
  const it = await onNote({ 'note.update': () => new Promise(() => undefined), 'note.remove': fails('conflict', 'moved on') });
  await act(() => it.store.removeNote(NOTE).catch(() => undefined));
  expect(await native.close()).toBe(true);
  vi.useFakeTimers();
  try {
    act(() => void it.store.setNoteStatus(NOTE, 'archived').catch(() => undefined));
    await act(() => vi.advanceTimersByTimeAsync(30_001));
  } finally {
    vi.useRealTimers();
  }
  expect(await native.close()).toBe(false);
  expect(listed()).toEqual(['a change to note #4']);
});
