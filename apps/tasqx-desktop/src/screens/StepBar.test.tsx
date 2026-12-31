import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, vi } from 'vitest';

import { baselineScript, live } from '../test/harness';
import type { Harness } from '../test/harness';
import { EDIT_CAPABILITIES, fails, ScriptedStep, taskDetail, taskList, taskRow } from '../test/scripted';
import type { Script } from '../test/scripted';

/** What the bar under every screen says of a change, an undo and a redo, and the keys for them (D395). */

const CAPABILITIES = {
  ...EDIT_CAPABILITIES,
  methods: [...EDIT_CAPABILITIES.methods, 'event.revert', 'event.redo', 'event.steps'],
  params: { ...EDIT_CAPABILITIES.params, 'event.revert': ['ref', 'expected_rev', 'step'], 'event.redo': [], 'event.steps': ['limit'] },
};
const TASK = { short_id: 7, id: 'task-7', title: 'Fix the login', _rev: 1 };
const DONE = { id: 'e', entity: 'task', entity_id: 'task-7', op: 'done', payload: {}, ts: '', actor: 'user' };
const UNDONE = { step: 4, changes: [{ short_id: 7, title: 'Fix the login', reverted: { op: 'done' }, restored: {} }] };

async function tasks(script: Script = {}, hash = '#/tasks?sel=7'): Promise<Harness> {
  let rev = 1;
  return live(
    baselineScript(taskList([taskRow(TASK)]), {
      'core.capabilities': CAPABILITIES,
      'task.get': () => taskDetail({ ...TASK, _rev: rev }),
      'task.done': () => (++rev, new ScriptedStep(4, { short_id: 7, title: 'Fix the login' })),
      'event.steps': { next: 4, steps: [{ step: 4, state: 'undoable', why: null, tasks: [TASK], events: [DONE] }] },
      'event.revert': UNDONE,
      ...script,
    }),
    hash,
    { pane: 'open' },
  );
}

const bar = () => document.querySelector<HTMLElement>('.step-bar')!;
const said = () => within(bar()).getByRole('status').textContent;
const undoes = (it: Harness) => it.transport.calls.filter(({ method }) => method === 'event.revert').map(({ params }) => params);
const settled = (text: string | RegExp) => waitFor(() => expect(said()).toMatch(text));

/** Press Done in the pane. */
async function finish(it: Harness): Promise<void> {
  await it.user.click(await screen.findByRole('button', { name: /^Done/ }));
  await settled('Done #7 “Fix the login”');
}

afterEach(() => vi.useRealTimers());

it('says what was done and takes back exactly that step', async () => {
  const it = await tasks();
  expect(said()).toBe('');
  await finish(it);
  await it.user.click(within(bar()).getByRole('button', { name: 'Undo' }));
  await settled('Undone: Done #7 “Fix the login”');
  expect(undoes(it)).toEqual([{ step: 4 }]);
  expect(within(bar()).queryByRole('button', { name: 'Undo' })).toBeNull();
});

it('leaves the focus where it is, and keeps it in the bar for who undoes with the keyboard', async () => {
  const it = await tasks();
  screen.getByRole('button', { name: /^Done/ }).focus();
  await it.user.keyboard('{Enter}');
  await settled('Done #7');
  expect(bar().contains(document.activeElement)).toBe(false);
  within(bar()).getByRole('button', { name: 'Undo' }).focus();
  await it.user.keyboard('{Enter}');
  await settled('Undone');
  expect(within(bar()).getByRole('button', { name: 'Dismiss this message' })).toHaveFocus();
});

it('a press that began on the Undo of one message does not end on that of the next', async () => {
  const it = await tasks({ 'task.start': new ScriptedStep(5, { short_id: 7, title: 'Fix the login' }) });
  await finish(it);
  const undo = () => within(bar()).getByRole('button', { name: 'Undo' });
  const pressed = undo();
  await it.user.pointer({ keys: '[MouseLeft>]', target: pressed });
  act(() => it.store.task.steps.wrote('task.start', {}, { result: { short_id: 7 }, step: 5 }));
  expect(undo()).not.toBe(pressed);
  await it.user.pointer({ keys: '[/MouseLeft]', target: undo() });
  expect(undoes(it)).toEqual([]);
});

it('keeps the focus in the bar when the next message comes while Undo has it', async () => {
  const it = await tasks();
  await finish(it);
  within(bar()).getByRole('button', { name: 'Undo' }).focus();
  act(() => it.store.task.steps.wrote('task.start', {}, { result: { short_id: 7 }, step: 5 }));
  expect(within(bar()).getByRole('button', { name: 'Dismiss this message' })).toHaveFocus();
});

it('says what was done when the task cannot be read again after it', async () => {
  const it = await tasks();
  it.transport.script['task.get'] = fails('internal', 'the store is busy');
  await finish(it);
  await it.user.click(within(bar()).getByRole('button', { name: 'Undo' }));
  await waitFor(() => expect(undoes(it)).toEqual([{ step: 4 }]));
});

it('Ctrl+Z undoes, Ctrl+Y and Ctrl+Shift+Z redo, on another screen too, and a held key counts once', async () => {
  const redone = { step: 6, op: 'done', tasks: [TASK], events: [DONE] };
  const it = await tasks({ 'event.redo': redone }, '#/projects');
  await it.user.keyboard('{Control>}zz{/Control}');
  await waitFor(() => expect(undoes(it)).toEqual([{}, {}]));
  fireEvent.keyDown(document.body, { key: 'z', ctrlKey: true, repeat: true });
  await it.user.keyboard('{Control>}y{Shift>}Z{/Shift}{/Control}');
  await settled('Redone: Done #7');
  await waitFor(() => expect(it.transport.countOf('event.redo')).toBe(2));
  expect(undoes(it)).toHaveLength(2);
});

it('leaves the keys to a text field, and does nothing while a dialog, a question or a menu is open', async () => {
  const it = await tasks();
  const press = () => it.user.keyboard('{Control>}zy{/Control}');
  await it.user.click(screen.getByRole('button', { name: 'New task' }));
  await press();
  await it.user.keyboard('{Escape}');
  await it.user.click(screen.getByRole('button', { name: 'Search' }));
  await press();
  await it.user.keyboard('{Escape}');
  for (const [className, role] of [['pane-ask', 'group'], ['remove-confirm', 'group'], ['', 'menu']]) {
    const open = document.createElement('div');
    open.className = className!;
    open.setAttribute('role', role!);
    document.body.append(open);
    (document.activeElement as HTMLElement).blur();
    await press();
    open.remove();
  }
  expect(undoes(it)).toEqual([]);
  expect(it.transport.countOf('event.redo')).toBe(0);
});

it('a refusal says why and stays until it is closed; anything else goes after a while, but not from under the pointer', async () => {
  const it = await tasks({ 'event.revert': fails('conflict', 'step 5 changed it later') });
  await finish(it);
  vi.useFakeTimers();
  const wait = (ms: number) => act(async () => vi.advanceTimersByTimeAsync(ms));
  fireEvent.pointerEnter(bar());
  await wait(60_000);
  expect(said()).toMatch('Done #7');
  fireEvent.pointerLeave(bar());
  await wait(20_000);
  expect(said()).toBe('');
  fireEvent.keyDown(document.body, { key: 'z', ctrlKey: true });
  await wait(60_000);
  expect(said()).toBe('This cannot be undone: Done #7 “Fix the login”. Nothing was changed. Ctrl+Z cannot go further back than this.');
  fireEvent.click(within(bar()).getByRole('button', { name: 'Dismiss this message' }));
  expect(said()).toBe('');
});
