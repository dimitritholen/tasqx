import { act, screen, waitFor, within } from '@testing-library/react';

import { ApiClient } from '../api/client';
import { ApiError, maybeSaved } from '../api/envelope';
import { FakeTransport } from '../test/fakeTransport';
import { baselineScript, live } from '../test/harness';
import type { Harness } from '../test/harness';
import { nativeWindow, noNativeWindow, question } from '../test/closing';
import { button, composer, daemon, held, note, open, pane } from '../test/pane';
import { EDIT_CAPABILITIES, fails, MEMORY_CAPABILITIES, taskDetail, taskList } from '../test/scripted';

/** Only a write the client sent and heard nothing back from may be saved; a read or a refusal never says so (D329, D336). */

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: vi.fn() }));

let native: ReturnType<typeof nativeWindow>;
beforeEach(() => void (native = nativeWindow()));
afterEach(noNativeWindow);

const asked = () => within(question()!);
const list = (name: string | RegExp) => asked().queryByRole('list', { name });
const listed = (name: string | RegExp) => within(list(name)!).getAllByRole('listitem').map((item) => item.textContent);
const ON = '#2 “Ship the pricing page”';

it('a line the transport failed to hand over may have reached the daemon', async () => {
  const transport = new FakeTransport();
  const client = new ApiClient(transport);
  await client.connect();
  client.capabilities = { ...EDIT_CAPABILITIES };
  transport.send = () => Promise.reject(new TypeError('Failed to fetch'));
  const told: string[] = [];
  client.onLost((_, method) => told.push(method));
  const error = await client.request('task.done', { ref: 'uuid-2' }).catch((err: unknown) => err as ApiError);
  expect(maybeSaved(error as ApiError)).toBe(true);
  expect(told).toEqual(['task.done']);
});

it('the browser transport says a fetch that failed is the transport', async () => {
  const { DevHttpTransport } = await import('../api/devTransport');
  const transport = new DevHttpTransport();
  (transport as unknown as { session: string }).session = 's1';
  vi.stubGlobal('fetch', () => Promise.reject(new TypeError('Failed to fetch')));
  try {
    await expect(transport.send('{}')).rejects.toMatchObject({ code: 'transport_unavailable' });
  } finally {
    vi.unstubAllGlobals();
  }
});

it('a comparison read that failed is no write that may be saved', async () => {
  let reads = 0;
  const { script } = daemon({
    'core.capabilities': { ...EDIT_CAPABILITIES, params: { ...EDIT_CAPABILITIES.params, 'task.modify': ['ref', 'set'] } },
  });
  const read = script['task.get'] as (params: Record<string, unknown>) => unknown;
  script['task.get'] = (params: Record<string, unknown>) => (++reads > 1 && String(params['ref']).startsWith('uuid') ? fails('transport_unavailable', 'socket closed') : read(params));
  const it = await open(script);
  await it.user.click(button('Edit'));
  await it.user.type(within(pane()).getByLabelText('Title'), ' now');
  await it.user.click(button('Save'));
  await waitFor(() => expect(it.transport.calls.filter((call) => call.method === 'task.get').length).toBeGreaterThan(1));
  expect(it.transport.calls.some((call) => call.method === 'task.modify')).toBe(false);
  expect(it.store.getState().unanswered).toEqual({});
  expect(await native.close()).toBe(false);
  expect(list(/^Got no answer/)).toBeNull();
  expect(listed('Not saved')).toEqual([`changes to ${ON}Title: Ship the pricing page now`]);
});

it('a comparison read before a write is not the write: the edit is not saved while it is out', async () => {
  const wire = held();
  const { script } = daemon({
    'core.capabilities': { ...EDIT_CAPABILITIES, params: { ...EDIT_CAPABILITIES.params, 'task.modify': ['ref', 'set'] } },
  });
  const read = script['task.get'] as (params: Record<string, unknown>) => unknown;
  let saving = false;
  script['task.get'] = (params: Record<string, unknown>) => (saving ? wire.answer() : read(params));
  const it = await open(script);
  await it.user.click(button('Edit'));
  await it.user.type(within(pane()).getByLabelText('Title'), ' now');
  saving = true;
  await it.user.click(button('Save'));
  await waitFor(() => expect(wire.waiting()).toBe(1));
  expect(await native.close()).toBe(false);
  expect(list(/^Still being sent/)).toBeNull();
  expect(listed('Not saved')).toEqual([`changes to ${ON}Title: Ship the pricing page now`]);
});

it('a write that was refused is not being sent while the read after it is out', async () => {
  const wire = held();
  let refused = false;
  const { script } = daemon({ 'annotation.add': () => ((refused = true), fails('bad_request', 'no')) });
  const read = script['task.get'] as (params: Record<string, unknown>) => unknown;
  script['task.get'] = (params: Record<string, unknown>) => (refused ? wire.answer() : read(params));
  const it = await open(script);
  await it.user.type(composer(), 'B{Enter}');
  await waitFor(() => expect(wire.waiting()).toBe(1));
  expect(await native.close()).toBe(false);
  expect(list(/^Still being sent/)).toBeNull();
  expect(listed('Not saved')).toEqual([`an annotation for ${ON}B`]);
});

it('an edit of an annotation keeps its whitespace, and so does the question', async () => {
  const { script, server } = daemon();
  server.task = { ...server.task, annotations: [note('n1', 'first finding')], annotations_total: 1 };
  const it = await open(script);
  await it.user.click(button(/^Edit annotation/));
  const field = within(pane()).getByLabelText('Annotation');
  await it.user.type(field, '    first finding', { initialSelectionStart: 0, initialSelectionEnd: 13 });
  expect(field).toHaveValue('    first finding');
  expect(await native.close()).toBe(false);
  expect(listed('Not saved')).toEqual([`an edit of an annotation, “first finding” for ${ON}    first finding`]);
});

describe('in Memory', () => {
  const TASK = taskDetail({ short_id: 5, title: 'Ship it', annotations_total: 1, annotations: [{ id: 'a1', body: 'seen', created: '2026-09-01T09:00:00.000Z' }] });
  let found = true;
  async function memory(): Promise<Harness> {
    found = true;
    const script = {
      'core.capabilities': MEMORY_CAPABILITIES,
      'memory.list': { count: 0, total: 0, next_offset: null, docs: [] },
      'link.list': { count: 0, total: 0, next_offset: null, links: [] },
      'task.get': () => (found ? TASK : fails('not_found', 'no such task')),
      'annotation.add': fails('transport_unavailable', 'socket closed'),
    };
    const it = await live(baselineScript(taskList([]), script), '#/memory');
    await act(() => it.store.selectMemoryAnnotation('a1', 5));
    return it;
  }

  it('the button that ends an unanswered write stays when its task cannot be shown', async () => {
    const it = await memory();
    await it.user.type(screen.getByLabelText('Add a note'), 'lost');
    await it.user.click(screen.getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(it.store.getState().unanswered).not.toEqual({}));
    found = false;
    await act(() => it.store.selectMemoryAnnotation('a1', 5));
    expect(screen.getByText('Could not load this result')).toBeInTheDocument();
    await it.user.click(screen.getByRole('button', { name: /^I have checked/ }));
    expect(it.store.getState().unanswered).toEqual({});
  });
});
